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
//! * Playback runs in machine time (M2e.3, [`timed_timeline`]): each event of the reader takes
//!   the time the cycle-time estimate gives it (`engine::cycle_time::estimate_events`, the model
//!   behind the Verify tab's cycle time), spread over its segments (an arc's chords, the pieces
//!   of a rotary move) by their length; a dwell is a rest where the tool is. Where there is no
//!   estimate (G95, rotary motion, G28), a move takes its length over the programmed feed and a
//!   rapid its length over the machine's `rapid_estimate` ([`Timing::Feed`] says why).

use crate::Cancel;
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
use pathcraft_oracle::heightmap::CellRect;
use pathcraft_oracle::heightmap::Heightmap;
use std::sync::Arc;

/// The rapid speed of the feed timing when the machine states none above 0, mm/min.
pub const FALLBACK_RAPID_MM_MIN: f64 = 5000.0;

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
    /// The files in order, as the oracle judged them (one sequence on one stock); shared with
    /// playback's player (`engine::play`).
    pub files: Arc<[ProgramFile]>,
    /// The oracle's inputs for the setup.
    pub input: Arc<VerifyInput>,
    /// Whether the oracle passed the program.
    pub pass: bool,
    /// The oracle's final stock model; `None` when it could not model the stock. Shared with
    /// the judged run the session keeps for reuse (`engine::reuse`).
    pub final_stock: Option<Arc<Heightmap>>,
    /// The job's machine as the cycle-time estimate needs it, for playback in machine time.
    pub limits: crate::cycle_time::Limits,
    /// Playback's resumable stock (`sim.advance`), made on its first call; it goes with the
    /// simulation when `job.run` replaces it.
    pub play: Option<Box<crate::play::Play>>,
    /// The move class of each line of each file, from the post's line map ([`line_moves`]);
    /// empty when there is none (the timeline then tells only rapids from feeds).
    pub line_moves: Arc<[Vec<u8>]>,
    /// A laser setup's stock (M2l.10): the uncut stock box on the oracle's grid
    /// ([`blank_stock`]). The oracle's laser checks keep no stock model (a laser removes
    /// nothing it models), so playback shows the path over the stock as it was; `None` on any
    /// other setup and where the stock has no height field.
    pub blank: Option<Arc<Blank>>,
}

/// A laser setup's uncut stock ([`blank_stock`]): heights on the oracle's grid, `-inf` where
/// there is no material, between the stock box's `bottom` and `top`.
#[derive(Debug, Clone, PartialEq)]
pub struct Blank {
    pub grid: pathcraft_oracle::heightmap::Grid,
    pub heights: Vec<f32>,
    pub bottom: f64,
    pub top: f64,
}

impl Blank {
    /// Its heights as a field playback reduces ([`reduce_heights`]).
    pub fn field(&self) -> Heights<'_> {
        Heights {
            grid: self.grid,
            src: &self.heights,
            bottom: self.bottom,
            top: self.top,
        }
    }
}

/// A line's entry in [`line_moves`] when no item with motion wrote it (the preamble, a tool
/// change, the program's end), and a segment's in [`Timeline::moves`] for a jump.
pub const NO_MOVE: u8 = u8::MAX;

/// The move class (`preview::MoveClass::id`) of each line of each of `files`, by the item of
/// `program` that wrote it (`lines`, the post's map, M2l.8): `moves[file][line - 1]`, or
/// [`NO_MOVE`] where no item with motion wrote the line. Entries past a file's lines are left
/// out.
pub fn line_moves(
    program: &pathcraft_ir::Program,
    lines: &[pathcraft_post::ItemLines],
    files: &[ProgramFile],
) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = files
        .iter()
        .map(|f| vec![NO_MOVE; f.text.split(|&b| b == b'\n').count()])
        .collect();
    for l in lines {
        let class = program
            .blocks
            .get(l.block)
            .and_then(|b| b.items.get(l.item))
            .and_then(crate::preview::MoveClass::of_item);
        let (Some(class), Some(file)) = (class, out.get_mut(l.file)) else {
            continue;
        };
        let Some(first) = l.first.checked_sub(1) else {
            continue;
        };
        let last = first.saturating_add(l.count).min(file.len());
        if let Some(run) = file.get_mut(first..last) {
            run.fill(class.id());
        }
    }
    out
}

/// The uncut stock of `input` on the grid the oracle's heightmap would take for it (its
/// `from_stock` with the owner's cell cap and coarsening, no tool margin: a laser has no
/// cutter), lowered to the surface of the 3D parts the setup burns onto (`onto`) where they
/// cover a cell: what a laser setup's program burns on is the part's top, not the stock box's
/// (`heightmap::part_heights`, the oracle's upper envelope). `None` where the oracle cannot
/// model the stock as a height field.
pub fn blank_stock(input: &VerifyInput, onto: &[Arc<pathcraft_mesh::Mesh>]) -> Option<Blank> {
    use pathcraft_oracle::heightmap::StockModel;
    let tol = pathcraft_oracle::Tolerances::owner().ok()?;
    let hm = Heightmap::from_stock(
        &input.stock,
        &input.resolution,
        0.0,
        tol.cell_cap,
        &tol.cell_coarsening_mm,
    )
    .ok()?;
    let StockShape::Box { min, max } = input.stock else {
        return None;
    };
    let mut heights = hm.heights().to_vec();
    if !onto.is_empty() {
        // The highest surface of the parts over each cell.
        let mut surface = vec![f32::NEG_INFINITY; heights.len()];
        for mesh in onto {
            let part = pathcraft_oracle::heightmap::part_heights(mesh, &hm.grid);
            for (s, p) in surface.iter_mut().zip(part) {
                *s = s.max(p);
            }
        }
        for (h, s) in heights.iter_mut().zip(surface) {
            if h.is_finite() && s.is_finite() {
                *h = h.min(s);
            }
        }
    }
    Some(Blank {
        grid: hm.grid,
        heights,
        bottom: min.z,
        top: max.z,
    })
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
    /// On a chain whose only rotary joint turns the part (`Chain::single_part_rotary`, M6.17):
    /// that joint's value at each point, degrees, as the program commands it (a piece of a
    /// subdivided move by `kin::ik` nearest the piece before it); empty on any other chain.
    pub angles: Vec<f64>,
    pub classes: Vec<u8>,
    /// One per segment: the move class (`preview::MoveClass::id`) of the line that drew it,
    /// from [`Simulation::line_moves`]: a rapid is always a rapid, a feed takes its line's
    /// class (a cut where the line has none), a jump is [`NO_MOVE`].
    pub moves: Vec<u8>,
    pub steps: Vec<Step>,
    /// `(first step, T number)`: the tool from that step on.
    pub tools: Vec<(usize, u32)>,
    /// Files the reader rejected (their moves are not simulated; the oracle reports them).
    pub diagnostics: Vec<Diagnostic>,
    /// With [`timed_timeline`]: the seconds each segment's motion takes (0 for a jump), one per
    /// segment; empty otherwise.
    pub seconds: Vec<f64>,
    /// With [`timed_timeline`]: `(segments, seconds)`, the tool resting after that many
    /// segments (a dwell), in program order.
    pub waits: Vec<(usize, f64)>,
    /// With [`timed_timeline`]: where the times come from.
    pub timing: Option<Timing>,
    /// The chord tolerance the arcs were cut at, mm: a chord lies within it of its arc.
    pub tol: f64,
    /// Every arc, in program order, as playback sizes the oracle's region by it
    /// ([`crate::play`]).
    pub arcs: Vec<TimelineArc>,
}

/// An arc of the [`Timeline`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineArc {
    /// The segments once the arc has run.
    pub end: usize,
    /// The chords the oracle's simulation cuts it into (at `arc_chord_cell_fraction` of the
    /// input's cell); 0 for an arc the oracle refuses.
    pub chords: usize,
    /// For a G17 arc: the centre `x`, `y` and the largest radius of its circle, which the
    /// oracle's thread region takes whole for a thread mill's arc (`MillPath::Helix`); `None`
    /// in another plane.
    pub circle: Option<[f64; 3]>,
}

/// Where playback's times come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Timing {
    /// The cycle-time estimate (`engine::cycle_time`), as the Verify tab shows it.
    Estimate,
    /// No estimate (`reason`): a move takes its length over the programmed feed (G93: `1/F`
    /// minutes; G95: `F` per revolution at the last spindle speed), a rapid its length at
    /// `rapid_mm_min`, a dwell its seconds.
    Feed { rapid_mm_min: f64, reason: String },
}

impl Timeline {
    /// The program's time: every segment's and every rest's, s.
    pub fn total_seconds(&self) -> f64 {
        self.seconds.iter().sum::<f64>() + self.waits.iter().map(|w| w.1).sum::<f64>()
    }
}

/// How the builder times events.
enum Clock {
    /// `times[f][i]`: the estimate's seconds of event `i` of file `f`.
    Estimate(Vec<Vec<f64>>),
    /// Length over feed; `rapid` mm/s, `rpm` the last spindle speed (G95).
    Feed { rapid: f64, rpm: f64 },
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
    /// The chain's single part-side rotary joint, whose value each point records.
    rot: Option<usize>,
    max: usize,
    t: Timeline,
    clock: Option<Clock>,
    /// The oracle's chord tolerance for arcs, mm ([`TimelineArc::chords`]).
    fine_eps: f64,
}

impl Builder<'_> {
    fn push(&mut self, to: Pose, class: u8, angle: f64) -> Result<(), CommandError> {
        if self.t.classes.len() >= self.max {
            return Err(too_many(self.max));
        }
        self.t.points.push(to);
        self.t.classes.push(class);
        if self.rot.is_some() {
            self.t.angles.push(angle);
        }
        Ok(())
    }

    /// Starts a segment chain at `from` (the rotary joint at `angle`): a jump when it is not
    /// where the last one ended.
    fn start_at(&mut self, from: Pose, angle: f64) -> Result<(), CommandError> {
        let same = |b: &Builder| b.rot.is_none() || b.t.angles.last() == Some(&angle);
        match self.t.points.last() {
            None => {
                self.t.points.push(from);
                if self.rot.is_some() {
                    self.t.angles.push(angle);
                }
                Ok(())
            }
            Some(last) if *last == from && same(self) => Ok(()),
            Some(_) => self.push(from, seg::JUMP, angle),
        }
    }

    /// The rotary joint's value among the joint values `v` (degrees); 0 without one.
    fn angle_of(&self, v: &[f64]) -> f64 {
        self.rot.and_then(|r| v.get(r).copied()).unwrap_or(0.0)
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
        let (a0, b0) = (self.angle_of(&a), self.angle_of(&b));
        if let Some(first) = pieces.first() {
            self.start_at(first.from, a0)?;
        }
        let n = pieces.len();
        // Within a move that turns the joint, a piece's end is the solution nearest the piece
        // before it (`kin::ik`; the oracle's pieces turn at most a quarter turn); the move's end
        // is the program's own value.
        let mut prev: Vec<f64> = a.clone();
        for (k, p) in pieces.into_iter().enumerate() {
            let angle = if k + 1 == n || a0 == b0 {
                b0
            } else {
                let v = self.solve(p.to, &prev, file, line)?;
                let angle = self.angle_of(&v);
                prev = v;
                angle
            };
            self.push(p.to, class, angle)?;
        }
        Ok(())
    }

    /// The joint values (degrees for a rotary joint) that put the tool at `pose`, nearest
    /// `prev` (`kin::ik`).
    fn solve(
        &self,
        pose: Pose,
        prev: &[f64],
        file: &str,
        line: usize,
    ) -> Result<Vec<f64>, CommandError> {
        let chain = &self.input.kinematics;
        let rad: Vec<f64> = chain
            .joints()
            .iter()
            .zip(prev)
            .map(|(j, &v)| if j.is_rotary() { v.to_radians() } else { v })
            .collect();
        let v = pathcraft_kin::ik(chain, pose, &pathcraft_kin::Joints(rad), &[]).map_err(|e| {
            CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{file} line {line}: a piece of a rotary move: {e:?}"),
            )
        })?;
        Ok(chain
            .joints()
            .iter()
            .zip(v.0)
            .map(|(j, v)| if j.is_rotary() { v.to_degrees() } else { v })
            .collect())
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
                let fine = path.chord_count(self.fine_eps).unwrap_or(0);
                let chain = &self.input.kinematics;
                let angle = self.angle_of(
                    &fk::values(chain, from).map_err(|e| kinematics_error(file, line, e))?,
                );
                self.start_at(self.pose(from, file, line)?, angle)?;
                for theta in path.chord_angles(k).into_iter().skip(1) {
                    let j = gcode::Joints {
                        xyz: path.point(theta),
                        ..*from
                    };
                    let p = self.pose(&j, file, line)?;
                    self.push(p, seg::FEED | ARC_FLAG, angle)?;
                }
                let circle = path
                    .z_helix()
                    .map(|(h, drift)| [h.cx, h.cy, h.e + 0.5 * drift]);
                self.t.arcs.push(TimelineArc {
                    end: self.t.classes.len(),
                    chords: fine,
                    circle,
                });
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

impl Builder<'_> {
    /// The move classes of the segments from `from` on, drawn by a line whose class is `tag`
    /// ([`Timeline::moves`]).
    fn tag_moves(&mut self, from: usize, tag: u8) {
        use crate::preview::MoveClass;
        let feed = match tag {
            NO_MOVE => MoveClass::Cut.id(),
            t if t == MoveClass::Rapid.id() => MoveClass::Cut.id(),
            t => t,
        };
        let new = self.t.classes.get(from..).unwrap_or_default();
        let tags: Vec<u8> = new
            .iter()
            .map(|&c| match c & !ARC_FLAG {
                seg::RAPID => MoveClass::Rapid.id(),
                seg::FEED => feed,
                _ => NO_MOVE,
            })
            .collect();
        self.t.moves.truncate(from);
        self.t.moves.extend(tags);
    }

    /// The time of event `ev` (index `i` of file `fi`) whose segments are `from..` (a jump among
    /// them takes none): the estimate's or length over feed, spread over the segments by their
    /// length; a time without a segment to spread it on is a rest where the tool is.
    fn time(&mut self, fi: usize, i: usize, ev: &gcode::Event, from: usize) {
        let Some(clock) = self.clock.as_mut() else {
            return;
        };
        let to = self.t.classes.len();
        let points = &self.t.points;
        let lengths: Vec<f64> = (from..to)
            .map(
                |s| match (self.t.classes.get(s), points.get(s), points.get(s + 1)) {
                    (Some(&c), Some(a), Some(b)) if c != seg::JUMP => (b.p - a.p).length(),
                    _ => 0.0,
                },
            )
            .collect();
        let moving: Vec<bool> = (from..to)
            .map(|s| self.t.classes.get(s).is_some_and(|&c| c != seg::JUMP))
            .collect();
        let length: f64 = lengths.iter().sum();
        let seconds = match clock {
            Clock::Estimate(times) => times.get(fi).and_then(|t| t.get(i)).copied().unwrap_or(0.0),
            Clock::Feed { rapid, rpm } => feed_seconds(&ev.kind, length, *rapid, rpm),
        };
        self.t.seconds.resize(to, 0.0);
        let seconds = if seconds.is_finite() && seconds > 0.0 {
            seconds
        } else {
            return;
        };
        let count = moving.iter().filter(|&&m| m).count();
        let Some(slots) = self.t.seconds.get_mut(from..to) else {
            return;
        };
        if count == 0 {
            match self.t.waits.last_mut() {
                Some((at, s)) if *at == to => *s += seconds,
                _ => self.t.waits.push((to, seconds)),
            }
        } else if length > 0.0 {
            for (slot, l) in slots.iter_mut().zip(&lengths) {
                *slot = seconds * l / length;
            }
        } else {
            for (slot, m) in slots.iter_mut().zip(&moving) {
                if *m {
                    *slot = seconds / count as f64;
                }
            }
        }
    }
}

/// Length over the programmed feed (module docs), s; updates the spindle speed G95 runs at.
fn feed_seconds(kind: &EventKind, length: f64, rapid: f64, rpm: &mut f64) -> f64 {
    let over = |speed: f64| {
        if speed.is_finite() && speed > 0.0 {
            length / speed
        } else {
            length / rapid
        }
    };
    match kind {
        EventKind::Rapid { .. } => length / rapid,
        EventKind::Linear { f, feed_mode, .. } | EventKind::Arc { f, feed_mode, .. } => {
            match feed_mode {
                gcode::FeedMode::PerMinute => over(f / 60.0),
                gcode::FeedMode::InverseTime if f.is_finite() && *f > 0.0 => 60.0 / f,
                gcode::FeedMode::InverseTime => over(0.0),
                gcode::FeedMode::PerRevolution => over(f * *rpm / 60.0),
            }
        }
        EventKind::Dwell { seconds } => *seconds,
        EventKind::Spindle { rpm: r, .. } => {
            *rpm = *r;
            0.0
        }
        _ => 0.0,
    }
}

/// How `sim` is timed: the estimate's times of the programs read, or length over feed with the
/// reason there is no estimate.
fn clock(sim: &Simulation, programs: &[Option<gcode::Program>]) -> (Clock, Timing) {
    let files: Vec<(&str, &[gcode::Event])> = sim
        .files
        .iter()
        .zip(programs)
        .map(|(f, p)| {
            (
                f.name.as_str(),
                p.as_ref().map_or(&[][..], |p| &p.events[..]),
            )
        })
        .collect();
    match crate::cycle_time::estimate_events(&files, &sim.limits) {
        Ok((_, times)) => (Clock::Estimate(times), Timing::Estimate),
        Err(e) => {
            let rapid = sim.limits.rapid;
            let rapid = if rapid.is_finite() && rapid > 0.0 {
                rapid
            } else {
                FALLBACK_RAPID_MM_MIN
            };
            let place = match (&e.file, e.line) {
                (Some(f), Some(l)) => format!(" ({f} line {l})"),
                (Some(f), None) => format!(" ({f})"),
                _ => String::new(),
            };
            (
                Clock::Feed {
                    rapid: rapid / 60.0,
                    rpm: 0.0,
                },
                Timing::Feed {
                    rapid_mm_min: rapid,
                    reason: format!("{}{place}: {}", e.code, e.message),
                },
            )
        }
    }
}

/// The timeline of `sim`: arcs as chords within `tol` mm, at most `max_segments` segments (more
/// is an error, never a shorter path).
pub fn timeline(sim: &Simulation, tol: f64, max_segments: usize) -> Result<Timeline, CommandError> {
    build(sim, tol, max_segments, false)
}

/// [`timeline`] with the time of each segment and rest (module docs).
pub fn timed_timeline(
    sim: &Simulation,
    tol: f64,
    max_segments: usize,
) -> Result<Timeline, CommandError> {
    build(sim, tol, max_segments, true)
}

fn build(
    sim: &Simulation,
    tol: f64,
    max_segments: usize,
    timed: bool,
) -> Result<Timeline, CommandError> {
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
        rot: input.kinematics.single_part_rotary(),
        max: max_segments,
        t: Timeline {
            tol,
            ..Timeline::default()
        },
        clock: None,
        fine_eps: pathcraft_oracle::Tolerances::owner().map_or(0.05, |t| t.arc_chord_cell_fraction)
            * input.resolution.cell,
    };
    let mut programs = Vec::with_capacity(sim.files.len());
    for file in sim.files.iter() {
        programs.push(match gcode::read(&file.text, &profile, &machine, &limits) {
            Ok(p) => Some(p),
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
                None
            }
        });
    }
    if timed {
        let (clock, timing) = clock(sim, &programs);
        b.clock = Some(clock);
        b.t.timing = Some(timing);
    }
    for (fi, (file, program)) in sim.files.iter().zip(&programs).enumerate() {
        let first_step = b.t.steps.len();
        match file.tool {
            Some(t) => b.t.tools.push((first_step, t)),
            None => {
                if let (1, Some(&t)) = (input.tools.len(), input.tools.keys().next()) {
                    b.t.tools.push((first_step, t));
                }
            }
        }
        let Some(program) = program else {
            continue;
        };
        for (i, ev) in program.events.iter().enumerate() {
            let from = b.t.classes.len();
            let moved = b.event(ev, tol, &file.name)?;
            b.time(fi, i, ev, from);
            let tag = sim
                .line_moves
                .get(fi)
                .and_then(|m| m.get(ev.line.wrapping_sub(1)))
                .copied()
                .unwrap_or(NO_MOVE);
            b.tag_moves(from, tag);
            if moved {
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
    if timed {
        let n = b.t.classes.len();
        b.t.seconds.resize(n, 0.0);
    }
    if b.t.points.is_empty() {
        let start_err =
            |e| CommandError::new(code::UNSUPPORTED_AXIS_MODE, format!("the start pose: {e}"));
        b.t.points
            .push(fk::pose_of(&input.kinematics, &machine.start).map_err(start_err)?);
        if b.rot.is_some() {
            let v = fk::values(&input.kinematics, &machine.start).map_err(start_err)?;
            let angle = b.angle_of(&v);
            b.t.angles.push(angle);
        }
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
/// error comes back as `invalid_params` at `/at_many`. Once `cancel` is set the oracle stops at
/// its next checkpoint and this returns `cancelled`, never a stock.
pub fn stocks_after(
    sim: &Simulation,
    steps: &[Step],
    at: &[usize],
    cancel: &Cancel,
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
        pathcraft_oracle::stock_snapshots_cancellable(&sim.files, &sim.input, &points, cancel)
            .map_err(|e| {
                if e.code == code::CANCELLED {
                    return crate::cancelled();
                }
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
                return sim.final_stock.as_deref().cloned();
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

/// The thread region's stock (M5.48, D92) after the first `k` steps, for each `k` of `at`, as
/// [`stocks_after`] gives the heightmap: the oracle's `region_snapshots` at the same points,
/// in one pass; after the last step, at the last step's line (the lines after it move
/// nothing). `Ok(None)` where the run has no region. Where none can have one
/// ([`crate::sim_region::may_have_region`]) no pass is made. A failure of the region alone
/// (the oracle's snapshot budget, a cap) is each entry's `Err` with the reason: the stocks
/// still come. Only a cancel fails the call.
pub fn regions_after(
    sim: &Simulation,
    steps: &[Step],
    at: &[usize],
    cancel: &Cancel,
) -> Result<Vec<Result<Option<pathcraft_oracle::RegionStock>, String>>, CommandError> {
    if !crate::sim_region::may_have_region(&sim.input) || steps.is_empty() {
        return Ok(vec![Ok(None); at.len()]);
    }
    let point = |k: usize| snapshot_at(steps, k.min(steps.len()));
    let mut points: Vec<SnapshotAt> = at.iter().map(|&k| point(k)).collect();
    points.sort_unstable();
    points.dedup();
    let regions = match pathcraft_oracle::region_snapshots(&sim.files, &sim.input, &points, cancel)
    {
        Ok(r) => r,
        Err(e) if e.code == code::CANCELLED => return Err(crate::cancelled()),
        Err(e) => {
            let why = format!(
                "the oracle's thread-region snapshots: {} ({})",
                e.message, e.code
            );
            return Ok(vec![Err(why); at.len()]);
        }
    };
    Ok(at
        .iter()
        .map(|&k| {
            Ok(points
                .binary_search(&point(k))
                .ok()
                .and_then(|i| regions.get(i).cloned().flatten()))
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
    Ok(reduce_heights(&Heights::of(hm, shape)?, stride))
}

/// A field of heights on an oracle grid, row-major (`j · nx + i`), `-inf` (or any non-finite
/// value) where there is no material, with the stock box's bottom and top: the heightmap's, or
/// the Z rays' tops of a rotary setup's tri-dexel stock (`sim_rotary::tops`).
#[derive(Debug, Clone, Copy)]
pub struct Heights<'a> {
    pub grid: pathcraft_oracle::heightmap::Grid,
    pub src: &'a [f32],
    pub bottom: f64,
    pub top: f64,
}

impl<'a> Heights<'a> {
    /// The heights of `hm`, a stock model of the box `shape`.
    pub fn of(hm: &'a Heightmap, shape: &StockShape) -> Result<Heights<'a>, CommandError> {
        let StockShape::Box { min, max } = *shape else {
            return Err(CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                "a heightmap of cylindrical stock: the oracle judges round stock on its \
                 tri-dexel stock, whose Z rays playback draws (M6.17)",
            ));
        };
        Ok(Heights {
            grid: hm.grid,
            src: hm.heights(),
            bottom: min.z,
            top: max.z,
        })
    }
}

/// [`reduce`] of any field of [`Heights`].
pub fn reduce_heights(h: &Heights, stride: u32) -> StockGrid {
    let g = h.grid;
    let s = stride.clamp(1, MAX_STRIDE) as usize;
    let (nx, ny) = (g.nx.div_ceil(s), g.ny.div_ceil(s));
    let (bottom, top) = (h.bottom, h.top);
    // Every block holds at least one cell, so no height stays infinite.
    let mut heights = vec![f32::INFINITY; nx.saturating_mul(ny)];
    let src = h.src;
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
    StockGrid {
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
    }
}

/// A rectangle of a reduced grid: columns `i..i + nx`, rows `j..j + ny`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridRect {
    pub i: usize,
    pub j: usize,
    pub nx: usize,
    pub ny: usize,
}

/// The cells of the grid reduced by `stride` that cover the oracle cells of `rect`, clamped to
/// the reduced grid (`nx × ny` of them); `None` for the whole grid.
pub fn reduced_rect(hm: &Heightmap, stride: u32, rect: Option<CellRect>) -> GridRect {
    reduced_rect_of(hm.grid, stride, rect)
}

/// [`reduced_rect`] on grid `g`.
pub fn reduced_rect_of(
    g: pathcraft_oracle::heightmap::Grid,
    stride: u32,
    rect: Option<CellRect>,
) -> GridRect {
    let s = stride.clamp(1, MAX_STRIDE) as usize;
    let (nx, ny) = (g.nx.div_ceil(s), g.ny.div_ceil(s));
    match rect {
        None => GridRect { i: 0, j: 0, nx, ny },
        Some(r) => {
            let (i0, i1) = ((r.i0 / s).min(nx), r.i1.div_ceil(s).min(nx));
            let (j0, j1) = ((r.j0 / s).min(ny), r.j1.div_ceil(s).min(ny));
            GridRect {
                i: i0,
                j: j0,
                nx: i1.saturating_sub(i0),
                ny: j1.saturating_sub(j0),
            }
        }
    }
}

/// The heights of the reported cells of `rect` (on the grid reduced by `stride`), row-major:
/// each the lowest of the oracle cells it covers, clamped to `[bottom, top]` of the stock box,
/// as [`reduce`] gives them (the same values, bit for bit).
pub fn reduce_rect(
    hm: &Heightmap,
    shape: &StockShape,
    stride: u32,
    rect: GridRect,
) -> Result<Vec<f32>, CommandError> {
    Ok(reduce_rect_of(&Heights::of(hm, shape)?, stride, rect))
}

/// [`reduce_rect`] of any field of [`Heights`].
pub fn reduce_rect_of(h: &Heights, stride: u32, rect: GridRect) -> Vec<f32> {
    let g = h.grid;
    let s = stride.clamp(1, MAX_STRIDE) as usize;
    let (bottom, top) = (h.bottom, h.top);
    let clamp = |h: f32| f64::from(h).clamp(bottom, top) as f32;
    let src = h.src;
    let mut out = Vec::with_capacity(rect.nx.saturating_mul(rect.ny));
    for jr in rect.j..rect.j.saturating_add(rect.ny) {
        let rows = jr.saturating_mul(s)..jr.saturating_add(1).saturating_mul(s).min(g.ny);
        for ir in rect.i..rect.i.saturating_add(rect.nx) {
            let cols = ir.saturating_mul(s)..ir.saturating_add(1).saturating_mul(s).min(g.nx);
            let mut low = f32::INFINITY;
            for j in rows.clone() {
                let start = j.saturating_mul(g.nx);
                let row = src
                    .get(start.saturating_add(cols.start)..start.saturating_add(cols.end))
                    .unwrap_or(&[]);
                if row.len() < cols.len() {
                    // A cell the map lacks has no material.
                    low = f32::NEG_INFINITY;
                }
                for &h in row {
                    let h = if h.is_finite() { h } else { f32::NEG_INFINITY };
                    if h < low {
                        low = h;
                    }
                }
            }
            out.push(clamp(low));
        }
    }
    out
}
