//! Simulation playback (architecture §9, `sim.stock`; M2.6): the programs the oracle judged for
//! a setup as a timeline of motion lines, the tool path as the oracle read it, and the oracle's
//! stock model after any step of the timeline.
//!
//! Source: the oracle's own reading and simulation, through its public API only; the engine
//! simulates nothing itself (architecture §9.1: playback shows what the oracle checked).
//! * The stock after the first `k` steps is the oracle's final stock of the program cut off
//!   after the line of step `k` (`verify_sequence_with_stock` on that prefix, the earlier files
//!   whole), which the oracle's `stock_snapshots` returns bit for bit for many steps in one pass
//!   (docs/oracle.md §2 step 3). The oracle reads a program line by line and sweeps its moves in
//!   order on one stock model, so what it holds after line `L` does not depend on any later
//!   line ("Order"). The grid does not depend on the program either: it comes from the stock,
//!   the resolution and the largest tool of the input.
//! * The path is the program as the oracle reads it: `pathcraft-gcode` with the dialect's
//!   profile in strict mode, the oracle's forward kinematics (`oracle::fk`, which also splits
//!   moves that turn a rotary joint) and its arc paths (`oracle::arc`, chords of equal angle).
//! * A reduced grid takes the lowest height of each `stride × stride` block of cells (min
//!   pooling), so a cut narrower than a reduced cell still shows.

use crate::CommandError;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use pathcraft_gcode as gcode;
use pathcraft_gcode::EventKind;
use pathcraft_geom::Pose;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::arc::ArcPath;
use pathcraft_oracle::fk;
use pathcraft_oracle::heightmap::Heightmap;

/// Segment kinds in `classes_u8` (low four bits); [`ARC_FLAG`] marks chords of an arc.
pub mod seg {
    /// G0.
    pub const RAPID: u8 = 0;
    /// G1, G2, G3 and the feeds of canned cycles.
    pub const FEED: u8 = 1;
    /// Not a move: the start of the next file, where the reader puts the tool back at the
    /// program start. Not drawn.
    pub const JUMP: u8 = 2;
}

/// Set in a segment's class byte when the segment is a chord of an arc or helix.
pub const ARC_FLAG: u8 = crate::preview::ARC_FLAG;

/// The most cells of the oracle's grid (its own cap, `oracle/tolerances.json`).
pub const MAX_CELLS: usize = 64_000_000;
/// The largest stride.
pub const MAX_STRIDE: u32 = 256;

/// The programs of one setup as the oracle judged them, kept in the session by `job.run` for
/// playback. It never leaves the engine as G-code: `sim.stock` returns positions and heights.
#[derive(Debug, Clone)]
pub struct Simulation {
    pub setup: String,
    /// The files in order, as the oracle judged them (one sequence on one stock).
    pub files: Vec<ProgramFile>,
    /// The oracle's inputs for the setup.
    pub input: VerifyInput,
    /// Whether the oracle passed the program.
    pub pass: bool,
    /// The oracle's final stock model; `None` when it could not model the stock.
    pub final_stock: Option<Heightmap>,
}

/// One step of the timeline: a line of a file with at least one move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Index into the files.
    pub file: usize,
    /// 1-based line.
    pub line: usize,
    /// The number of path segments once this step has run.
    pub end: usize,
}

/// The program as the oracle reads it: one chain of poses with a class per segment, the steps,
/// and the tool loaded at each step.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    pub points: Vec<Pose>,
    pub classes: Vec<u8>,
    pub steps: Vec<Step>,
    /// `(first step, T number)`: the tool from that step on.
    pub tools: Vec<(usize, u32)>,
    /// Files the reader rejected (their moves are not simulated; the oracle reports them).
    pub diagnostics: Vec<Diagnostic>,
}

/// The rotary axes the chain has start at 0, as the oracle's reader assumes (oracle.md §1).
pub(crate) fn reader_machine(input: &VerifyInput) -> gcode::Machine {
    let has = |l: &str| {
        input
            .kinematics
            .joints()
            .iter()
            .any(|j| j.name.trim().eq_ignore_ascii_case(l))
    };
    let rot = |l: &str| has(l).then_some(0.0);
    gcode::Machine {
        start: gcode::Joints {
            xyz: input.start,
            a: rot("A"),
            b: rot("B"),
            c: rot("C"),
        },
        wcs_origin: input.limits.wcs_origin,
    }
}

fn too_many(max: usize) -> CommandError {
    CommandError::new(
        code::INVALID_PARAMS,
        format!(
            "the program needs more than {max} path segments at this tolerance; raise `max_segments` or `tolerance`"
        ),
    )
    .at(Location::Param {
        pointer: "/max_segments".into(),
    })
}

fn kinematics_error(file: &str, line: usize, e: fk::FkError) -> CommandError {
    CommandError::new(
        code::UNSUPPORTED_AXIS_MODE,
        format!("{file} line {line}: {e}"),
    )
    .at(Location::File {
        path: file.to_owned(),
        pointer: None,
        line: Some(line),
        column: None,
    })
}

struct Builder<'a> {
    input: &'a VerifyInput,
    max: usize,
    t: Timeline,
}

impl Builder<'_> {
    fn push(&mut self, to: Pose, class: u8) -> Result<(), CommandError> {
        if self.t.classes.len() >= self.max {
            return Err(too_many(self.max));
        }
        self.t.points.push(to);
        self.t.classes.push(class);
        Ok(())
    }

    /// Starts a segment chain at `from`: a jump when it is not where the last one ended.
    fn start_at(&mut self, from: Pose) -> Result<(), CommandError> {
        match self.t.points.last() {
            None => {
                self.t.points.push(from);
                Ok(())
            }
            Some(last) if *last == from => Ok(()),
            Some(_) => self.push(from, seg::JUMP),
        }
    }

    fn pose(&self, j: &gcode::Joints, file: &str, line: usize) -> Result<Pose, CommandError> {
        fk::pose_of(&self.input.kinematics, j).map_err(|e| kinematics_error(file, line, e))
    }

    /// A straight move in joint space; split where a rotary joint turns.
    fn straight(
        &mut self,
        from: &gcode::Joints,
        to: &gcode::Joints,
        class: u8,
        tol: f64,
        file: &str,
        line: usize,
    ) -> Result<(), CommandError> {
        let chain = &self.input.kinematics;
        let err = |e| kinematics_error(file, line, e);
        let a = fk::values(chain, from).map_err(err)?;
        let b = fk::values(chain, to).map_err(err)?;
        let pieces = fk::subdivide(chain, &a, &b, tol).map_err(err)?;
        if let Some(first) = pieces.first() {
            self.start_at(first.from)?;
        }
        for p in pieces {
            self.push(p.to, class)?;
        }
        Ok(())
    }

    fn event(&mut self, ev: &gcode::Event, tol: f64, file: &str) -> Result<bool, CommandError> {
        let line = ev.line;
        match &ev.kind {
            EventKind::Rapid { from, to } => {
                self.straight(from, to, seg::RAPID, tol, file, line)?;
            }
            EventKind::Linear { from, to, .. } => {
                self.straight(from, to, seg::FEED, tol, file, line)?;
            }
            EventKind::Arc {
                from,
                to,
                center,
                normal,
                ccw,
                turns,
                ..
            } => {
                let path = ArcPath::new(from.xyz, to.xyz, *center, *normal, *ccw, *turns).map_err(
                    |e| {
                        CommandError::new(
                            code::INVALID_TOOLPATH,
                            format!("{file} line {line}: {e}"),
                        )
                    },
                )?;
                let k = path.chord_count(tol).map_err(|_| too_many(self.max))?;
                if k > self.max.saturating_sub(self.t.classes.len()) {
                    return Err(too_many(self.max));
                }
                self.start_at(self.pose(from, file, line)?)?;
                for theta in path.chord_angles(k).into_iter().skip(1) {
                    let j = gcode::Joints {
                        xyz: path.point(theta),
                        ..*from
                    };
                    let p = self.pose(&j, file, line)?;
                    self.push(p, seg::FEED | ARC_FLAG)?;
                }
            }
            EventKind::ToolChange { t } => {
                let at = self.t.steps.len();
                self.t.tools.push((at, *t));
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// The timeline of `sim`: arcs as chords within `tol` mm, at most `max_segments` segments (more
/// is an error, never a shorter path).
pub fn timeline(sim: &Simulation, tol: f64, max_segments: usize) -> Result<Timeline, CommandError> {
    let input = &sim.input;
    let profile = gcode::Profile {
        strict: true,
        ..input.dialect.clone()
    };
    let limits = gcode::Limits {
        max_warnings: 100_000,
        ..gcode::Limits::default()
    };
    let machine = reader_machine(input);
    let mut b = Builder {
        input,
        max: max_segments,
        t: Timeline::default(),
    };
    for (fi, file) in sim.files.iter().enumerate() {
        let first_step = b.t.steps.len();
        match file.tool {
            Some(t) => b.t.tools.push((first_step, t)),
            None => {
                if let (1, Some(&t)) = (input.tools.len(), input.tools.keys().next()) {
                    b.t.tools.push((first_step, t));
                }
            }
        }
        let program = match gcode::read(&file.text, &profile, &machine, &limits) {
            Ok(p) => p,
            Err(d) => {
                b.t.diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    "parse_error",
                    format!(
                        "{}: {} ({}); the oracle simulated none of its moves",
                        file.name, d.message, d.code
                    ),
                    Some(Location::File {
                        path: file.name.clone(),
                        pointer: None,
                        line: Some(d.line),
                        column: Some(d.column),
                    }),
                ));
                continue;
            }
        };
        for ev in &program.events {
            if b.event(ev, tol, &file.name)? {
                let end = b.t.classes.len();
                match b.t.steps.last_mut() {
                    Some(s) if s.file == fi && s.line == ev.line => s.end = end,
                    _ => b.t.steps.push(Step {
                        file: fi,
                        line: ev.line,
                        end,
                    }),
                }
            }
        }
    }
    if b.t.points.is_empty() {
        b.t.points
            .push(fk::pose_of(&input.kinematics, &machine.start).map_err(|e| {
                CommandError::new(code::UNSUPPORTED_AXIS_MODE, format!("the start pose: {e}"))
            })?);
    }
    Ok(b.t)
}

/// The point of the program the stock after the first `k` steps stands for (`k` below the step
/// count): after the line of step `k` in its file, the earlier files whole; before the first
/// line of the first file for `k = 0`. The oracle cuts the program there with its own line rule
/// (`pathcraft_oracle::first_lines`: `\n`, `\r` or `\r\n`, as its reader numbers lines).
pub fn snapshot_at(steps: &[Step], k: usize) -> SnapshotAt {
    match k.checked_sub(1).and_then(|i| steps.get(i)) {
        Some(s) => SnapshotAt {
            file: s.file,
            line: s.line,
        },
        None => SnapshotAt { file: 0, line: 0 },
    }
}

/// The oracle's stock after the first `k` steps, for each `k` of `at` (each at most the step
/// count), in one pass over the program: its final stock for `k` equal to the step count, else
/// `stock_snapshots` at [`snapshot_at`], which is bit for bit its final stock of the program cut
/// off there (`verify_sequence_with_stock` on `prefix_files`). `None` where the oracle could not
/// model the stock. The caller keeps the count within `MAX_SNAPSHOT_CELLS`; past it the oracle's
/// error comes back as `invalid_params` at `/at_many`.
pub fn stocks_after(
    sim: &Simulation,
    steps: &[Step],
    at: &[usize],
) -> Result<Vec<Option<Heightmap>>, CommandError> {
    let mut points: Vec<SnapshotAt> = at
        .iter()
        .filter(|&&k| k < steps.len())
        .map(|&k| snapshot_at(steps, k))
        .collect();
    points.sort_unstable();
    points.dedup();
    let snapshots = if points.is_empty() {
        Vec::new()
    } else {
        pathcraft_oracle::stock_snapshots(&sim.files, &sim.input, &points).map_err(|e| {
            CommandError::new(
                code::INVALID_PARAMS,
                format!("the oracle's stock snapshots: {} ({})", e.message, e.code),
            )
            .at(Location::Param {
                pointer: "/at_many".into(),
            })
        })?
    };
    // Each snapshot moves to its last use and is cloned for earlier repeats (a stock is
    // 8 bytes per oracle cell).
    let index: Vec<Option<usize>> = at
        .iter()
        .map(|&k| {
            (k < steps.len())
                .then(|| points.binary_search(&snapshot_at(steps, k)).ok())
                .flatten()
        })
        .collect();
    let mut uses = vec![0usize; snapshots.len()];
    for i in index.iter().flatten() {
        if let Some(u) = uses.get_mut(*i) {
            *u += 1;
        }
    }
    let mut snapshots = snapshots;
    Ok(at
        .iter()
        .zip(index)
        .map(|(&k, i)| {
            if k >= steps.len() {
                return sim.final_stock.clone();
            }
            let i = i?;
            let left = uses.get_mut(i)?;
            *left = left.saturating_sub(1);
            let slot = snapshots.get_mut(i)?;
            if *left == 0 {
                slot.take()
            } else {
                slot.clone()
            }
        })
        .collect())
}

/// A stock model on a (possibly) reduced grid, every height finite.
#[derive(Debug, Clone, PartialEq)]
pub struct StockGrid {
    pub nx: usize,
    pub ny: usize,
    pub stride: u32,
    /// Spacing of the reported cells (oracle cell × stride), mm.
    pub cell: f64,
    /// The oracle's cell, mm.
    pub oracle_cell: f64,
    /// Centre of reported cell (0, 0) in the WCS, mm.
    pub origin: [f64; 2],
    /// Stock bottom and initial top, mm.
    pub bottom: f64,
    pub top: f64,
    /// Row-major (`j * nx + i`), each in `[bottom, top]`; `bottom` where no material is left
    /// (cut through, or outside the stock).
    pub heights: Vec<f32>,
    /// Cells with material (above the bottom).
    pub material_cells: usize,
}

/// The stride for `max_cells`: `stride`, or the smallest that fits. A grid that does not fit is
/// an error naming the stride that would.
pub fn pick_stride(
    nx: usize,
    ny: usize,
    stride: Option<u32>,
    max_cells: usize,
) -> Result<u32, CommandError> {
    let cells = |s: u32| -> usize {
        let s = s.max(1) as usize;
        nx.div_ceil(s).saturating_mul(ny.div_ceil(s))
    };
    let fits = |s: u32| cells(s) <= max_cells;
    match stride {
        Some(s) if fits(s) => Ok(s),
        Some(s) => {
            let need = (s..=MAX_STRIDE).find(|&t| fits(t));
            Err(CommandError::new(
                code::INVALID_PARAMS,
                format!(
                    "the stock grid is {nx} × {ny} cells; stride {s} leaves {} cells, more than max_cells {max_cells}{}",
                    cells(s),
                    need.map_or(String::new(), |t| format!("; stride {t} fits"))
                ),
            )
            .at(Location::Param {
                pointer: "/stride".into(),
            }))
        }
        None => (1..=MAX_STRIDE).find(|&t| fits(t)).ok_or_else(|| {
            CommandError::new(
                code::INVALID_PARAMS,
                format!(
                    "the stock grid is {nx} × {ny} cells; even stride {MAX_STRIDE} leaves more than max_cells {max_cells}"
                ),
            )
            .at(Location::Param {
                pointer: "/max_cells".into(),
            })
        }),
    }
}

/// The stock model reduced by `stride`: each reported cell is the lowest of the cells it covers,
/// clamped to `[bottom, top]` of the stock box.
pub fn reduce(hm: &Heightmap, shape: &StockShape, stride: u32) -> Result<StockGrid, CommandError> {
    let StockShape::Box { min, max } = *shape else {
        return Err(CommandError::new(
            code::UNSUPPORTED_AXIS_MODE,
            "cylindrical stock has no height field (tri-dexel: roadmap M6)",
        ));
    };
    let g = hm.grid;
    let s = stride.clamp(1, MAX_STRIDE) as usize;
    let (nx, ny) = (g.nx.div_ceil(s), g.ny.div_ceil(s));
    let (bottom, top) = (min.z, max.z);
    // Every block holds at least one cell, so no height stays infinite.
    let mut heights = vec![f32::INFINITY; nx.saturating_mul(ny)];
    let src = hm.heights();
    // Clamping is monotone, so the lowest of the clamped heights is the clamped lowest height;
    // no material (outside the stock, or cut through, or a cell the map lacks) reads as -inf,
    // which clamps to the bottom.
    let clamp = |h: f32| f64::from(h).clamp(bottom, top) as f32;
    for j in 0..g.ny {
        let row = j / s * nx;
        let Some(dst) = heights.get_mut(row..row.saturating_add(nx)) else {
            continue;
        };
        let start = j.saturating_mul(g.nx);
        let src_row = src.get(start..start.saturating_add(g.nx)).unwrap_or(&[]);
        if src_row.len() < g.nx {
            for c in dst.iter_mut() {
                *c = c.min(clamp(f32::NEG_INFINITY));
            }
        }
        for (c, block) in dst.iter_mut().zip(src_row.chunks(s)) {
            let mut low = f32::INFINITY;
            for &h in block {
                let h = if h.is_finite() { h } else { f32::NEG_INFINITY };
                if h < low {
                    low = h;
                }
            }
            *c = c.min(clamp(low));
        }
    }
    let material_cells = heights.iter().filter(|&&h| f64::from(h) > bottom).count();
    let half = (s as f64 - 1.0) / 2.0 * g.cell;
    Ok(StockGrid {
        nx,
        ny,
        stride: s as u32,
        cell: g.cell * s as f64,
        oracle_cell: g.cell,
        origin: [g.cx(0) + half, g.cy(0) + half],
        bottom,
        top,
        heights,
        material_cells,
    })
}
