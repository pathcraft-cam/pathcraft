//! Simulation playback (architecture §9, `sim.stock`; M2.6): the programs the oracle judged for
//! a setup as a timeline of motion lines, the tool path as the oracle read it, and the oracle's
//! stock model after any step of the timeline.
//!
//! Source: the oracle's own reading and simulation, through its public API only; the engine
//! simulates nothing itself (architecture §9.1: playback shows what the oracle checked).
//! * The stock after the first `k` steps is the oracle's final stock of the program cut off
//!   after the line of step `k` (`verify_sequence_with_stock` on that prefix, the earlier files
//!   whole). The oracle reads a program line by line and sweeps its moves in order on one stock
//!   model, so what it holds after line `L` does not depend on any later line (docs/oracle.md
//!   §2 step 3, "Order"). The grid does not depend on the program either: it comes from the
//!   stock, the resolution and the largest tool of the input.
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
fn reader_machine(input: &VerifyInput) -> gcode::Machine {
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

/// The first `lines` lines of `text`, ending as the reader ends a line (`\n`, `\r` or `\r\n`).
pub fn first_lines(text: &[u8], lines: usize) -> &[u8] {
    let mut pos = 0usize;
    for _ in 0..lines {
        let Some(rest) = text.get(pos..).filter(|r| !r.is_empty()) else {
            break;
        };
        let end = rest
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .unwrap_or(rest.len());
        let mut next = end.saturating_add(1);
        if rest.get(end) == Some(&b'\r') && rest.get(next) == Some(&b'\n') {
            next = next.saturating_add(1);
        }
        pos = pos.saturating_add(next).min(text.len());
    }
    text.get(..pos).unwrap_or(text)
}

/// The oracle's stock after the first `k` steps (`k ≤ steps.len()`): its final stock for `k`
/// equal to the step count, else its final stock of the prefix. `None` when the oracle could
/// not model the stock.
pub fn stock_after(sim: &Simulation, steps: &[Step], k: usize) -> Option<Heightmap> {
    if k >= steps.len() {
        return sim.final_stock.clone();
    }
    let mut files: Vec<ProgramFile> = Vec::new();
    if let Some(step) = k.checked_sub(1).and_then(|i| steps.get(i)) {
        files.extend(sim.files.iter().take(step.file).cloned());
        if let Some(f) = sim.files.get(step.file) {
            files.push(ProgramFile {
                name: f.name.clone(),
                text: first_lines(&f.text, step.line).to_vec(),
                tool: f.tool,
            });
        }
    }
    pathcraft_oracle::verify_sequence_with_stock(&files, &sim.input).1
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
    for j in 0..g.ny {
        let row = j / s * nx;
        for i in 0..g.nx {
            let h = src.get(j * g.nx + i).copied().unwrap_or(f32::NEG_INFINITY);
            // No material (outside the stock, or cut through) reads as the bottom.
            let v = if h.is_finite() {
                f64::from(h).clamp(bottom, top) as f32
            } else {
                bottom as f32
            };
            if let Some(c) = heights.get_mut(row + i / s) {
                *c = c.min(v);
            }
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
