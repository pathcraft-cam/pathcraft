//! Cycle-time estimate (M4.10): how long the posted program runs on the job's machine, beside
//! the oracle's report and never in it (the report is the oracle's, architecture §8). It judges
//! nothing and changes nothing: `job.run` and `gcode.verify` return it as `cycle_time`.
//!
//! Source:
//! * Y. Altintas, *Manufacturing Automation*, 2nd ed., Cambridge University Press 2012, ch. 6
//!   (design of CNC systems), trajectory generation: the acceleration-limited (trapezoidal)
//!   velocity profile of a move of length `L` from the start feed `f_s` to the end feed `f_e`
//!   with the commanded feed `f` and acceleration `A` = deceleration `D` (accelerate, cruise,
//!   decelerate), and for a move too short to reach `f` the triangular profile with the reduced
//!   peak `sqrt((2·A·D·L + D·f_s² + A·f_e²) / (A + D))`.
//! * H. Zhao, L. Zhu, H. Ding, "A real-time look-ahead interpolation methodology with
//!   curvature-continuous B-spline transition scheme for CNC machining of short line segments",
//!   *International Journal of Machine Tools and Manufacture* (2013): a corner between two moves
//!   is passed on a transition curve within an approximation error, so the feed at the corner is
//!   limited by the transition's largest curvature and the acceleration limit (`v² · κ ≤ a`);
//!   transitions must not overlap; a bidirectional scan (backward, then forward) makes every feed
//!   reachable and every stop possible. PathCraft's simplification is the transition curve: a
//!   circular arc tangent to both moves (constant curvature, closed form), see "Corners".
//!
//! The model, and why:
//! * **Moves** are the canonical motions of the posted program as the oracle's reader gives them
//!   (`pathcraft-gcode` with the machine's controller profile), in joint space. Per-axis limits
//!   apply per joint, so per G-code letter: a move along the unit direction `u` cruises at most at
//!   `min_i max_feed_i / |u_i|` and accelerates at most at `min_i max_accel_i / |u_i|` (no axis
//!   exceeds its own limit when the move runs at that speed or acceleration).
//! * **Feeds** (G1, G2, G3) cruise at the programmed `F` (feed override 100 %), capped by those
//!   axis limits, as a controller does. G93 inverse time gives `F · L` mm/min. G95 feed per
//!   revolution is `unsupported`.
//! * **Rapids** (G0) are straight, coordinated moves at the highest speed the axes allow along
//!   them, as GRBL and LinuxCNC document rapids, capped by the machine's `feeds.rapid_estimate`.
//!   The axis limits are the physical bound; `rapid_estimate` is the machine author's statement
//!   of the rapid speed actually reached (a reduced rapid override, a slower machine), so it can
//!   only lower the speed, never raise it above what an axis allows.
//! * **Profiles**: each move is trapezoidal or triangular (Altintas) between its entry and exit
//!   speeds, with one acceleration for speeding up and slowing down. Jerk (S-curves), servo lag
//!   and a controller's finite look-ahead buffer are not modelled: the planner sees every move
//!   up to the next stop.
//! * **Stops**: the speed is 0 at the start and end of every file, where rapid and feed moves
//!   meet, at every M-code (spindle, coolant, tool change, pause, end), at every dwell, and
//!   after every move in G61.1 (exact stop). A backward pass caps each move's exit speed so the
//!   remaining moves can still stop in time, and a forward pass caps it by what the move's
//!   entry speed can reach (Zhao et al.'s bidirectional scan).
//! * **Corners** (Zhao et al.'s transition, as a circular arc): for unit directions `u1`, `u2`
//!   at a junction, `s = |u2 − u1| / 2` and `c = |u1 + u2| / 2` are the sine and cosine of half
//!   the turn angle. An arc tangent to both moves that passes within `δ` of the corner has the
//!   radius `r = δ·c·(1 + c) / s²` (plane geometry, written without the cancellation of
//!   `1 − c`), and its tangent points lie `r·s/c` from the corner, at most half of either move so
//!   that neighbouring transitions do not overlap: `r ≤ (min(L1, L2) / 2)·c / s`. The junction
//!   speed is `sqrt(a_n · r)` with `a_n` the axis-limited acceleration along the corner's normal
//!   `(u2 − u1) / |u2 − u1|`, and never above either move's cruise speed. A turn back on itself
//!   (`c = 0`) stops; collinear moves (`s = 0`) do not slow down. `δ` is the G64 `P` tolerance
//!   when the program gives one, else [`DEFAULT_CORNER_TOLERANCE_MM`] (G64 without `P`, or a
//!   controller without path-control words such as GRBL). In G61 (exact path, which PathCraft's
//!   LinuxCNC preamble sets) the path may not be rounded, so every corner turning more than
//!   [`TANGENT_TURN_RAD`] stops. The cap by the moves' lengths makes a chain of short moves
//!   along a circle of radius `R` reach the same `sqrt(a·R)` as the arc itself.
//! * **Arcs and helices** (G2, G3): the length of the helix, `sqrt((R·Δθ)² + h²)`; the cruise
//!   speed capped by each axis along the tangent's largest component over the sweep, and by the
//!   centripetal limit `v² / ρ ≤ a` with `ρ = (R² + p²) / R` the helix's radius of curvature
//!   (`p` the rise per radian) and `a` the axis-limited acceleration along its largest radial
//!   component; tangential acceleration is limited along the tangent the same way. Junctions
//!   use the arc's end tangents.
//! * **Rotary rapids** (M6.14): M6 turns a rotary joint only in rapids (D67), an index rotation
//!   being a G0 with the rotary word alone (architecture §12.1). Such a G0 is a straight line in
//!   joint space, all joints starting and ending together, as LinuxCNC and grblHAL document
//!   their rapids (gcode.md §2 item 15): with `d_i` each joint's travel (mm, or degrees for a
//!   rotary joint) and `s` the share of the move done, no joint exceeds its own limit when
//!   `ds/dt ≤ min_i max_feed_i / |d_i|` and `d²s/dt² ≤ min_i max_accel_i / |d_i|`, which is the
//!   same coordination as the linear moves' (Altintas ch. 6: the axis that needs longest sets
//!   the move's time) in units of the move. `rapid_estimate` caps the linear part as for any
//!   rapid. The move is a profile of length 1 in `s` that starts and ends at rest: the tip's
//!   path in the workpiece frame turns about the axis, so there is no tangent to blend with
//!   the moves beside it.
//! * **Rotary feeds** (M7.16): a feed move that turns a rotary joint is a straight line in
//!   joint space too, written in inverse time (`G93`, D67): it takes `1/F` minutes, so the
//!   share of the move done runs at `ds/dt = F/60` per second, capped by each joint's own limit
//!   as a rotary rapid's is (`min_i max_feed_i / |d_i|`, and `min_i max_accel_i / |d_i|` for
//!   `d²s/dt²`). A run of such moves is planned together like a run of linear ones, in joint
//!   space: with `L = |d|` the move's length there (a degree counted as a millimetre, the
//!   model's assumption), its cruise speed is `L·ds/dt` and its direction `d / L`, and the
//!   corner between two of them is passed as "Corners" says with those directions, lengths and
//!   the joints' accelerations, so that a path chorded into many short joint-linear moves is
//!   not timed as a stop at every chord. Where such a move meets one that turns no joint, the
//!   speed is 0. A feed move that turns a rotary joint in units per minute (`G94`) is
//!   `unsupported_axis_mode`: controllers read its `F` differently (gcode.md §2 item 15), and
//!   PathCraft's posts write none.
//! * **Dwells** (G4) add their seconds. **Tool changes** (each M6, and each file after the first
//!   of a split job, where the operator changes the tool) and **pauses** (M0, M1, M60) wait for
//!   a person or a changer, so they are counted, not timed: the total is cutting, rapids and
//!   dwells.
//! * **Attribution**: with the lines each operation wrote (`job.run`'s `ops`) the time of each
//!   move and dwell goes to its operation, the rest (preamble, tool-change and end lines) to
//!   `other_s`.
//! * Each file starts where the oracle's reader starts it (the program start on the clearance
//!   surface), since the position after a manual tool change is the operator's.
//! * **Playback** (`sim.stock`, M2e.3) runs by the same model: [`estimate_events`] gives each
//!   event of the reader its share (a move's profile time, a dwell's seconds), which add up to
//!   the total before its rounding.
//!
//! Feed moves with rotary motion outside inverse time, and arcs with it, are
//! `unsupported_axis_mode` (rule 7), a rotary move on a
//! machine that gives no limits for its joint `invalid_job`, and G28/G30, whose target only the
//! controller knows, `unsupported`: never a silent skip. Every number comes from `sqrt`,
//! `geom::m` and the four operations, in program order (architecture §10).

use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::pipeline::OpLines;
use pathcraft_gcode as gcode;
use pathcraft_gcode::Event;
use pathcraft_gcode::EventKind;
use pathcraft_gcode::FeedMode;
use pathcraft_gcode::Joints;
use pathcraft_gcode::Mode;
use pathcraft_gcode::PathControl;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Axis;
use pathcraft_job::Machine;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::VerifyInput;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// How far a controller that blends corners is assumed to round one, mm, when the program gives
/// no G64 `P` tolerance. An assumption of the model, reported with every estimate; M4.13
/// compares the estimate with times measured on real machines.
pub const DEFAULT_CORNER_TOLERANCE_MM: f64 = 0.01;

/// In G61 (exact path) a turn up to this angle counts as tangent, rad: the direction noise of
/// coordinates rounded to 0.001 mm over moves of a millimetre or more.
pub const TANGENT_TURN_RAD: f64 = 1e-3;

/// Moves shorter than this (mm) take no time and have no direction.
const MIN_LENGTH: f64 = 1e-9;

/// One axis's limits: mm/min and mm/s².
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisRate {
    pub max_feed: f64,
    pub max_accel: f64,
}

/// What the estimate needs from the machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// X, Y and Z; `None` when the machine does not give the axis.
    pub axes: [Option<AxisRate>; 3],
    /// A, B and C: deg/min and deg/s²; `None` when the machine has no such rotary axis.
    pub rotary: [Option<AxisRate>; 3],
    /// The rapid cap, mm/min (`feeds.rapid_estimate`).
    pub rapid: f64,
    /// [`DEFAULT_CORNER_TOLERANCE_MM`] unless a test says otherwise.
    pub corner_tolerance: f64,
}

impl Limits {
    /// The machine's linear axes X, Y, Z and its rapid estimate.
    pub fn of_machine(machine: &Machine) -> Limits {
        let rate = |letter: &str| {
            machine.axes.iter().find_map(|a| match a {
                Axis::Linear {
                    name,
                    max_feed,
                    max_accel,
                    ..
                } if name == letter => Some(AxisRate {
                    max_feed: *max_feed,
                    max_accel: *max_accel,
                }),
                _ => None,
            })
        };
        let turn = |letter: &str| {
            machine.axes.iter().find_map(|a| match a {
                Axis::Rotary {
                    name,
                    max_feed,
                    max_accel,
                    ..
                } if name == letter => Some(AxisRate {
                    max_feed: *max_feed,
                    max_accel: *max_accel,
                }),
                _ => None,
            })
        };
        Limits {
            axes: [rate("X"), rate("Y"), rate("Z")],
            rotary: [turn("A"), turn("B"), turn("C")],
            rapid: machine.feeds.rapid_estimate,
            corner_tolerance: DEFAULT_CORNER_TOLERANCE_MM,
        }
    }
}

/// The estimate, seconds rounded to 0.001.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct CycleTime {
    /// Cutting, rapids and dwells; tool changes and pauses are counted, not timed.
    pub total_s: f64,
    /// Feed moves (G1, G2, G3).
    pub cutting_s: f64,
    /// Rapid moves (G0).
    pub rapid_s: f64,
    /// Dwells (G4), the spindle's spin-up included.
    pub dwell_s: f64,
    /// Tool changes: each M6, and each file after the first of a split job. Not timed.
    pub tool_changes: u32,
    /// Program pauses (M0, M1, M60), which wait for the operator. Not timed.
    pub pauses: u32,
    /// The time of each operation in program order, when the program's lines are attributed
    /// (`job.run`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<OpTime>,
    /// The time of lines no operation wrote (preamble, tool changes, end), with `ops`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_s: Option<f64>,
    /// The assumptions the estimate rests on.
    pub model: CycleModel,
}

/// One operation's share of the estimate.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct OpTime {
    pub op: String,
    pub seconds: f64,
}

/// The estimate's assumptions (module docs of `engine::cycle_time`).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct CycleModel {
    /// Rapids run at the axes' limits along the move, at most this, mm/min
    /// (`feeds.rapid_estimate`).
    pub rapid_cap_mm_min: f64,
    /// How far a blending controller rounds a corner when the program gives no G64 `P`, mm.
    pub corner_tolerance_mm: f64,
}

/// Why there is no estimate: a code of the explanation table, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct EstimateError {
    pub code: &'static str,
    pub message: String,
    /// The file's name, when a line of it is the cause.
    pub file: Option<String>,
    /// 1-based.
    pub line: Option<usize>,
}

impl EstimateError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        EstimateError {
            code,
            message: message.into(),
            file: None,
            line: None,
        }
    }

    fn location(&self) -> Option<Location> {
        self.file.as_ref().map(|path| Location::File {
            path: path.clone(),
            pointer: None,
            line: self.line,
            column: None,
        })
    }

    /// A warning beside a result that has no estimate.
    pub fn diagnostic(&self) -> Diagnostic {
        Diagnostic::new(
            Severity::Warning,
            self.code,
            format!("no cycle-time estimate: {}", self.message),
            self.location(),
        )
    }
}

/// The estimate of programs already read (each file's name and the reader's events, in order)
/// with the time of each event: `times[f][i]` is the seconds of event `i` of file `f` (a move's
/// profile time, a dwell's seconds, 0 for the rest), which add up to the estimate's total before
/// its rounding. Playback runs by them (`engine::sim`).
pub fn estimate_events(
    files: &[(&str, &[Event])],
    limits: &Limits,
) -> Result<(CycleTime, Vec<Vec<f64>>), EstimateError> {
    let mut e = Estimator::new(limits, &[])?;
    e.record = true;
    let mut times = Vec::with_capacity(files.len());
    for (i, (name, events)) in files.iter().enumerate() {
        e.file(i, name, events)?;
        times.push(std::mem::take(&mut e.times));
    }
    Ok((e.finish(), times))
}

/// Reads each file as the oracle does (the input's controller profile, its start and rotary
/// axes) and estimates them as one sequence; `spans` attributes lines to operations.
pub fn estimate_files(
    files: &[ProgramFile],
    input: &VerifyInput,
    limits: &Limits,
    spans: &[OpLines],
) -> Result<CycleTime, EstimateError> {
    let machine = crate::sim::reader_machine(input);
    let mut e = Estimator::new(limits, spans)?;
    for (i, f) in files.iter().enumerate() {
        let program = gcode::read(&f.text, &input.dialect, &machine, &gcode::Limits::default())
            .map_err(|d| EstimateError {
                code: d.code,
                message: d.message,
                file: Some(f.name.clone()),
                line: (d.line > 0).then_some(d.line),
            })?;
        e.file(i, &f.name, &program.events)?;
    }
    Ok(e.finish())
}

/// The per-axis limits, checked: finite and above 0.
#[derive(Debug, Clone, Copy)]
struct Rates {
    /// mm/s.
    feed: [f64; 3],
    /// mm/s².
    accel: [f64; 3],
    /// mm/s.
    rapid: f64,
    /// A, B and C: deg/s and deg/s², checked like the linear ones; `None` without the axis.
    rotary: [Option<(f64, f64)>; 3],
    corner_tolerance: f64,
}

impl Rates {
    fn of(l: &Limits) -> Result<Rates, EstimateError> {
        let mut feed = [0.0; 3];
        let mut accel = [0.0; 3];
        let positive = |v: f64| v.is_finite() && v > 0.0;
        for (i, ((axis, f), a)) in l
            .axes
            .iter()
            .zip(feed.iter_mut())
            .zip(accel.iter_mut())
            .enumerate()
        {
            let letter = ["X", "Y", "Z"].get(i).copied().unwrap_or("?");
            let Some(r) = axis else {
                return Err(EstimateError::new(
                    code::INVALID_JOB,
                    format!("the machine gives no limits for axis {letter}"),
                ));
            };
            if !positive(r.max_feed) || !positive(r.max_accel) {
                return Err(EstimateError::new(
                    code::INVALID_JOB,
                    format!(
                        "axis {letter}: max_feed {} and max_accel {} must be finite and above 0",
                        r.max_feed, r.max_accel
                    ),
                ));
            }
            *f = r.max_feed / 60.0;
            *a = r.max_accel;
        }
        if !positive(l.rapid) {
            return Err(EstimateError::new(
                code::INVALID_JOB,
                format!(
                    "feeds.rapid_estimate {} must be finite and above 0",
                    l.rapid
                ),
            ));
        }
        if !(l.corner_tolerance.is_finite() && l.corner_tolerance >= 0.0) {
            return Err(EstimateError::new(
                code::INVALID_PARAMS,
                format!(
                    "corner tolerance {} must be finite and not negative",
                    l.corner_tolerance
                ),
            ));
        }
        let mut rotary = [None; 3];
        for (slot, (axis, letter)) in rotary.iter_mut().zip(l.rotary.iter().zip(["A", "B", "C"])) {
            if let Some(r) = axis {
                if !positive(r.max_feed) || !positive(r.max_accel) {
                    return Err(EstimateError::new(
                        code::INVALID_JOB,
                        format!(
                            "axis {letter}: max_feed {} and max_accel {} must be finite and above 0",
                            r.max_feed, r.max_accel
                        ),
                    ));
                }
                *slot = Some((r.max_feed / 60.0, r.max_accel));
            }
        }
        Ok(Rates {
            feed,
            accel,
            rapid: l.rapid / 60.0,
            rotary,
            corner_tolerance: l.corner_tolerance,
        })
    }

    /// Every joint's speed and acceleration limit in the order X, Y, Z, A, B, C (mm or degrees,
    /// per second and per second squared); `None` for a rotary axis the machine lacks.
    fn joints(&self) -> ([Option<f64>; 6], [Option<f64>; 6]) {
        let mut feeds = [None; 6];
        let mut accels = [None; 6];
        for i in 0..3 {
            if let (Some(f), Some(a)) = (feeds.get_mut(i), accels.get_mut(i)) {
                *f = self.feed.get(i).copied();
                *a = self.accel.get(i).copied();
            }
            if let (Some(f), Some(a), Some(Some((rf, ra)))) = (
                feeds.get_mut(i + 3),
                accels.get_mut(i + 3),
                self.rotary.get(i),
            ) {
                *f = Some(*rf);
                *a = Some(*ra);
            }
        }
        (feeds, accels)
    }

    /// The most along unit direction `u` such that no axis exceeds its own `lim`, where `w[i]`
    /// is the largest share `|u_i|` of the direction on axis `i`.
    fn along(lim: &[f64; 3], w: [f64; 3]) -> f64 {
        lim.iter()
            .zip(w)
            .filter(|(_, w)| *w > 1e-12)
            .map(|(l, w)| l / w)
            .fold(f64::INFINITY, f64::min)
    }
}

fn abs3(v: Vec3) -> [f64; 3] {
    [v.x.abs(), v.y.abs(), v.z.abs()]
}

fn comp(v: Vec3, i: usize) -> f64 {
    match i {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// How the controller passes corners (G61, G61.1, G64).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Corners {
    /// Rounded within this tolerance, mm.
    Blend(f64),
    /// G61: never rounded.
    ExactPath,
    /// G61.1: a stop after every move.
    ExactStop,
}

/// One move, ready for the passes.
#[derive(Debug, Clone, Copy)]
struct Move {
    len: f64,
    /// Cruise speed, mm/s.
    vmax: f64,
    /// Acceleration and deceleration along the move, mm/s².
    acc: f64,
    /// Unit tangents at the start and the end.
    t0: Vec3,
    t1: Vec3,
    rapid: bool,
    /// A feed move that turns a rotary joint ("Rotary feeds"): its unit direction in joint
    /// space (X, Y, Z, A, B, C), where `len`, `vmax` and `acc` are measured too.
    joint: Option<[f64; 6]>,
    file: usize,
    line: usize,
    /// Its index in the file's events.
    event: usize,
    /// The speed cap at the move's end: its junction with the next move, 0 at a stop.
    cap: f64,
}

/// Where an event is: its file, its line and its index among the file's events.
#[derive(Debug, Clone, Copy)]
struct Place {
    file: usize,
    line: usize,
    event: usize,
}

/// Time of a move of length `len` from `v0` to `v1` with cruise `vmax` and acceleration `acc`
/// (Altintas, trapezoidal or triangular). `v0`, `v1` ≤ `vmax` and reachable within `len`.
fn profile_time(len: f64, vmax: f64, acc: f64, v0: f64, v1: f64) -> f64 {
    let (v0, v1) = (v0.clamp(0.0, vmax), v1.clamp(0.0, vmax));
    let peak2 = (2.0 * acc * len + v0 * v0 + v1 * v1) / 2.0;
    if peak2 <= vmax * vmax {
        let vp = peak2.sqrt();
        ((2.0 * vp - v0 - v1) / acc).max(0.0)
    } else {
        let ramps = (2.0 * vmax * vmax - v0 * v0 - v1 * v1) / (2.0 * acc);
        (2.0 * vmax - v0 - v1) / acc + (len - ramps).max(0.0) / vmax
    }
}

/// The largest `|A·cos φ + B·sin φ + C|` for φ in `[0, sweep]`.
fn max_abs_harmonic(a: f64, b: f64, c: f64, sweep: f64) -> f64 {
    let amp = (a * a + b * b).sqrt();
    if amp <= 1e-15 {
        return c.abs();
    }
    if sweep >= 2.0 * PI {
        return amp + c.abs();
    }
    let at = |phi: f64| a * m::cos(phi) + b * m::sin(phi) + c;
    let mut best = at(0.0).abs().max(at(sweep).abs());
    // A·cos φ + B·sin φ = amp·cos(φ − φ0): its peak at φ0 + 2kπ, its trough at φ0 + π + 2kπ.
    let phi0 = m::atan2(b, a);
    if phi0.rem_euclid(2.0 * PI) <= sweep {
        best = best.max((amp + c).abs());
    }
    if (phi0 + PI).rem_euclid(2.0 * PI) <= sweep {
        best = best.max((c - amp).abs());
    }
    best
}

/// The estimator: moves are collected up to the next stop, then planned and timed.
struct Estimator {
    rates: Rates,
    model: CycleModel,
    buf: Vec<Move>,
    corners: Corners,
    cutting: f64,
    rapid: f64,
    dwell: f64,
    tool_changes: u32,
    pauses: u32,
    /// `(file, first, last, op index)`, sorted.
    spans: Vec<(usize, usize, usize, usize)>,
    ops: Vec<(String, f64)>,
    other: f64,
    attributed: bool,
    /// Whether to keep each event's time ([`estimate_events`]).
    record: bool,
    /// With `record`, the time of each event of the file being read.
    times: Vec<f64>,
}

impl Estimator {
    fn new(limits: &Limits, spans: &[OpLines]) -> Result<Self, EstimateError> {
        let rates = Rates::of(limits)?;
        let mut ops: Vec<(String, f64)> = Vec::new();
        let mut index: BTreeMap<&str, usize> = BTreeMap::new();
        let mut sorted = Vec::with_capacity(spans.len());
        for s in spans {
            let i = match index.get(s.op.as_str()) {
                Some(i) => *i,
                None => {
                    ops.push((s.op.clone(), 0.0));
                    let i = ops.len() - 1;
                    index.insert(s.op.as_str(), i);
                    i
                }
            };
            sorted.push((s.file, s.first, s.last, i));
        }
        sorted.sort_unstable();
        Ok(Estimator {
            rates,
            model: CycleModel {
                rapid_cap_mm_min: limits.rapid,
                corner_tolerance_mm: limits.corner_tolerance,
            },
            buf: Vec::new(),
            corners: Corners::Blend(rates.corner_tolerance),
            cutting: 0.0,
            rapid: 0.0,
            dwell: 0.0,
            tool_changes: 0,
            pauses: 0,
            spans: sorted,
            ops,
            other: 0.0,
            attributed: !spans.is_empty(),
            record: false,
            times: Vec::new(),
        })
    }

    /// Adds `seconds` to the operation that wrote `line` of `file`, or to `other`.
    fn attribute(&mut self, file: usize, line: usize, seconds: f64) {
        let k = self
            .spans
            .partition_point(|&(f, _, last, _)| (f, last) < (file, line));
        let op = self
            .spans
            .get(k)
            .filter(|&&(f, first, _, _)| f == file && first <= line)
            .map(|s| s.3);
        match op.and_then(|i| self.ops.get_mut(i)) {
            Some(o) => o.1 += seconds,
            None => self.other += seconds,
        }
    }

    fn file(&mut self, index: usize, name: &str, events: &[Event]) -> Result<(), EstimateError> {
        if index > 0 {
            self.tool_changes = self.tool_changes.saturating_add(1);
        }
        self.corners = Corners::Blend(self.rates.corner_tolerance);
        if self.record {
            self.times = vec![0.0; events.len()];
        }
        let at = |line: usize, code: &'static str, message: String| EstimateError {
            code,
            message,
            file: Some(name.to_owned()),
            line: Some(line),
        };
        for (event, ev) in events.iter().enumerate() {
            let line = ev.line;
            let place = Place {
                file: index,
                line,
                event,
            };
            match &ev.kind {
                EventKind::Rapid { from, to } => {
                    let turns = rotary_travel(from, to);
                    if turns.iter().all(|d| *d == 0.0) {
                        self.straight(from.xyz, to.xyz, None, place);
                    } else {
                        self.rotary_rapid(to.xyz - from.xyz, turns, place)
                            .map_err(|(c, m)| at(line, c, m))?;
                    }
                }
                EventKind::Linear {
                    from,
                    to,
                    f,
                    feed_mode,
                } => {
                    let turns = rotary_travel(from, to);
                    if turns.iter().all(|d| *d == 0.0) {
                        let len = (to.xyz - from.xyz).length();
                        let v = feed_speed(*f, *feed_mode, len).map_err(|(c, m)| at(line, c, m))?;
                        self.straight(from.xyz, to.xyz, Some(v), place);
                    } else {
                        self.rotary_feed(to.xyz - from.xyz, turns, *f, *feed_mode, place)
                            .map_err(|(c, m)| at(line, c, m))?;
                    }
                }
                EventKind::Arc {
                    from,
                    to,
                    center,
                    normal,
                    ccw,
                    turns,
                    f,
                    feed_mode,
                } => {
                    no_rotary(from, to).map_err(|m| at(line, code::UNSUPPORTED_AXIS_MODE, m))?;
                    let arc = ArcGeom::new(from.xyz, to.xyz, *center, normal.get(), *ccw, *turns)
                        .ok_or_else(|| {
                        at(
                            line,
                            gcode::code::E_ARC_RADIUS,
                            "an arc whose radius is 0".to_owned(),
                        )
                    })?;
                    let v = feed_speed(*f, *feed_mode, arc.len).map_err(|(c, m)| at(line, c, m))?;
                    self.arc(&arc, v, place);
                }
                EventKind::Dwell { seconds } => {
                    self.flush();
                    if !seconds.is_finite() || *seconds < 0.0 {
                        return Err(at(
                            line,
                            gcode::code::E_VALUE,
                            format!("dwell of {seconds} s"),
                        ));
                    }
                    self.dwell += seconds;
                    self.attribute(index, line, *seconds);
                    if let Some(t) = self.times.get_mut(event) {
                        *t += seconds;
                    }
                }
                EventKind::Spindle { .. } | EventKind::Coolant { .. } | EventKind::End(_) => {
                    self.flush();
                }
                EventKind::ToolChange { .. } => {
                    self.flush();
                    self.tool_changes = self.tool_changes.saturating_add(1);
                }
                EventKind::Stop(_) => {
                    self.flush();
                    self.pauses = self.pauses.saturating_add(1);
                }
                EventKind::Mode(Mode::PathControl(pc)) => {
                    self.corners = match pc {
                        PathControl::ExactPath => Corners::ExactPath,
                        PathControl::ExactStop => Corners::ExactStop,
                        PathControl::Blend { p: Some(p) } if p.is_finite() && *p >= 0.0 => {
                            Corners::Blend(*p)
                        }
                        PathControl::Blend { p: Some(p) } => {
                            return Err(at(
                                line,
                                gcode::code::E_VALUE,
                                format!("G64 P{p} is no path tolerance"),
                            ));
                        }
                        PathControl::Blend { p: None } => {
                            Corners::Blend(self.rates.corner_tolerance)
                        }
                    };
                }
                EventKind::ReferenceMove { slot } => {
                    return Err(at(
                        line,
                        code::UNSUPPORTED,
                        format!(
                            "G{slot} moves to a position only the controller knows, so its time \
                             is unknown"
                        ),
                    ));
                }
                EventKind::Mode(_) | EventKind::Message(_) | EventKind::StoreReference { .. } => {}
            }
        }
        self.flush();
        Ok(())
    }

    /// A straight move; `feed` is the programmed speed in mm/s, `None` for a rapid.
    fn straight(&mut self, from: Vec3, to: Vec3, feed: Option<f64>, at: Place) {
        let d = to - from;
        let len = d.length();
        if len < MIN_LENGTH {
            return;
        }
        let u = d * (1.0 / len);
        let w = abs3(u);
        let axes = Rates::along(&self.rates.feed, w);
        let vmax = axes.min(feed.unwrap_or(self.rates.rapid));
        let acc = Rates::along(&self.rates.accel, w);
        self.push(Move {
            len,
            vmax,
            acc,
            t0: u,
            t1: u,
            rapid: feed.is_none(),
            joint: None,
            file: at.file,
            line: at.line,
            event: at.event,
            cap: 0.0,
        });
    }

    /// A rapid that turns a rotary joint ("Rotary rapids"): `d` the linear travel, `turns` the
    /// travel of A, B and C in degrees. It starts and ends at rest.
    fn rotary_rapid(
        &mut self,
        d: Vec3,
        turns: [f64; 3],
        at: Place,
    ) -> Result<(), (&'static str, String)> {
        self.flush();
        // ds/dt and d²s/dt² for the share s of the move done.
        let mut speed = f64::INFINITY;
        let mut accel = f64::INFINITY;
        for (i, travel) in abs3(d).into_iter().enumerate() {
            if travel > MIN_LENGTH {
                let (f, a) = (
                    self.rates.feed.get(i).copied().unwrap_or(0.0),
                    self.rates.accel.get(i).copied().unwrap_or(0.0),
                );
                speed = speed.min(f / travel);
                accel = accel.min(a / travel);
            }
        }
        let linear = d.length();
        if linear > MIN_LENGTH {
            speed = speed.min(self.rates.rapid / linear);
        }
        for ((travel, limits), letter) in turns.iter().zip(self.rates.rotary).zip(["A", "B", "C"]) {
            let travel = travel.abs();
            if travel == 0.0 {
                continue;
            }
            let Some((f, a)) = limits else {
                return Err((
                    code::INVALID_JOB,
                    format!(
                        "the rapid turns axis {letter}, and the machine gives no limits for it"
                    ),
                ));
            };
            speed = speed.min(f / travel);
            accel = accel.min(a / travel);
        }
        if !(speed.is_finite() && accel.is_finite() && speed > 0.0 && accel > 0.0) {
            return Err((
                code::INVALID_JOB,
                format!("a rotary rapid with no finite time (rate {speed}/s, {accel}/s²)"),
            ));
        }
        let t = profile_time(1.0, speed, accel, 0.0, 0.0);
        self.rapid += t;
        self.attribute(at.file, at.line, t);
        if let Some(slot) = self.times.get_mut(at.event) {
            *slot += t;
        }
        Ok(())
    }

    /// A feed move that turns a rotary joint ("Rotary feeds"): `d` the linear travel, `turns`
    /// the travel of A, B and C in degrees, `f` its F word.
    fn rotary_feed(
        &mut self,
        d: Vec3,
        turns: [f64; 3],
        f: f64,
        mode: FeedMode,
        at: Place,
    ) -> Result<(), (&'static str, String)> {
        if !(f.is_finite() && f > 0.0) {
            return Err((gcode::code::E_FEED, format!("feed {f}")));
        }
        // ds/dt as programmed, for the share s of the move done.
        let programmed = match mode {
            FeedMode::InverseTime => f / 60.0,
            FeedMode::PerMinute => {
                return Err((
                    code::UNSUPPORTED_AXIS_MODE,
                    "the feed move turns a rotary axis at a feed in units per minute (G94), \
                     which controllers read differently; only such moves in inverse time (G93) \
                     are estimated"
                        .to_owned(),
                ));
            }
            FeedMode::PerRevolution => {
                return Err((
                    code::UNSUPPORTED,
                    "G95 feed per revolution is not estimated".to_owned(),
                ));
            }
        };
        let travel = [d.x, d.y, d.z, turns[0], turns[1], turns[2]];
        let len = travel.iter().map(|t| t * t).sum::<f64>().sqrt();
        if !len.is_finite() {
            return Err((
                gcode::code::E_VALUE,
                "a move of no finite length".to_owned(),
            ));
        }
        if len < MIN_LENGTH {
            return Ok(());
        }
        let (feeds, accels) = self.rates.joints();
        let mut speed = programmed;
        let mut accel = f64::INFINITY;
        for (i, t) in travel.iter().enumerate() {
            let t = t.abs();
            if t == 0.0 {
                continue;
            }
            let (Some(f), Some(a)) = (
                feeds.get(i).copied().flatten(),
                accels.get(i).copied().flatten(),
            ) else {
                let letter = ["X", "Y", "Z", "A", "B", "C"]
                    .get(i)
                    .copied()
                    .unwrap_or("?");
                return Err((
                    code::INVALID_JOB,
                    format!(
                        "the feed move turns axis {letter}, and the machine gives no limits for it"
                    ),
                ));
            };
            speed = speed.min(f / t);
            accel = accel.min(a / t);
        }
        if !(speed.is_finite() && accel.is_finite() && speed > 0.0 && accel > 0.0) {
            return Err((
                code::INVALID_JOB,
                format!("a rotary feed move with no finite time (rate {speed}/s, {accel}/s²)"),
            ));
        }
        let mut dir = [0.0; 6];
        for (u, t) in dir.iter_mut().zip(travel) {
            *u = t / len;
        }
        self.push(Move {
            len,
            vmax: len * speed,
            acc: len * accel,
            t0: Vec3::ZERO,
            t1: Vec3::ZERO,
            rapid: false,
            joint: Some(dir),
            file: at.file,
            line: at.line,
            event: at.event,
            cap: 0.0,
        });
        Ok(())
    }

    fn arc(&mut self, arc: &ArcGeom, feed: f64, at: Place) {
        if arc.len < MIN_LENGTH {
            return;
        }
        // Each axis's largest share of the tangent, and of the radial direction, over the sweep.
        let mut wt = [0.0; 3];
        let mut wr = [0.0; 3];
        let speed = arc.len / arc.sweep;
        for (i, (t, r)) in wt.iter_mut().zip(wr.iter_mut()).enumerate() {
            let (e1, e2, n) = (comp(arc.e1, i), comp(arc.e2, i), comp(arc.n, i));
            let s = arc.sign;
            *t = max_abs_harmonic(arc.r * s * e2, -arc.r * e1, arc.rise * n, arc.sweep) / speed;
            *r = max_abs_harmonic(e1, s * e2, 0.0, arc.sweep);
        }
        let centripetal = (Rates::along(&self.rates.accel, wr) * arc.curvature_radius).sqrt();
        let vmax = Rates::along(&self.rates.feed, wt)
            .min(feed)
            .min(centripetal);
        let acc = Rates::along(&self.rates.accel, wt);
        self.push(Move {
            len: arc.len,
            vmax,
            acc,
            t0: arc.tangent(0.0),
            t1: arc.tangent(arc.sweep),
            rapid: false,
            joint: None,
            file: at.file,
            line: at.line,
            event: at.event,
            cap: 0.0,
        });
    }

    fn push(&mut self, mv: Move) {
        let corners = self.corners;
        let accel = self.rates.accel;
        let (_, joint_accel) = self.rates.joints();
        match self.buf.last_mut() {
            // A stop where rapid and feed meet, and where a move that turns a joint meets one
            // that turns none: the two are measured in different spaces.
            Some(last) if last.rapid != mv.rapid || last.joint.is_some() != mv.joint.is_some() => {
                self.flush();
            }
            Some(last) => {
                let j = match (last.joint, mv.joint) {
                    (Some(a), Some(b)) => {
                        joint_corner_speed(a, b, last.len.min(mv.len), corners, &joint_accel)
                    }
                    _ => corner_speed(last, &mv, corners, &accel),
                };
                last.cap = j.min(last.vmax).min(mv.vmax);
            }
            None => {}
        }
        self.buf.push(mv);
        if corners == Corners::ExactStop {
            self.flush();
        }
    }

    /// Plans the moves up to a stop (backward, then forward) and adds their times.
    fn flush(&mut self) {
        let mut buf = std::mem::take(&mut self.buf);
        // Backward: each move's exit is at most what lets the rest stop; the last one stops.
        let mut limit = 0.0_f64;
        for mv in buf.iter_mut().rev() {
            mv.cap = mv.cap.min(limit);
            limit = (mv.cap * mv.cap + 2.0 * mv.acc * mv.len).sqrt();
        }
        // Forward: each exit is at most what the entry can reach.
        let mut v0 = 0.0_f64;
        for mv in &buf {
            let exit = mv.cap.min((v0 * v0 + 2.0 * mv.acc * mv.len).sqrt());
            let t = profile_time(mv.len, mv.vmax, mv.acc, v0, exit);
            if mv.rapid {
                self.rapid += t;
            } else {
                self.cutting += t;
            }
            self.attribute(mv.file, mv.line, t);
            if let Some(slot) = self.times.get_mut(mv.event) {
                *slot += t;
            }
            v0 = exit;
        }
        buf.clear();
        self.buf = buf;
    }

    fn finish(mut self) -> CycleTime {
        self.flush();
        let r = |x: f64| (x * 1000.0).round() / 1000.0;
        CycleTime {
            total_s: r(self.cutting + self.rapid + self.dwell),
            cutting_s: r(self.cutting),
            rapid_s: r(self.rapid),
            dwell_s: r(self.dwell),
            tool_changes: self.tool_changes,
            pauses: self.pauses,
            ops: self
                .ops
                .iter()
                .map(|(op, s)| OpTime {
                    op: op.clone(),
                    seconds: r(*s),
                })
                .collect(),
            other_s: self.attributed.then(|| r(self.other)),
            model: self.model,
        }
    }
}

/// The programmed speed of a feed move, mm/s.
fn feed_speed(f: f64, mode: FeedMode, len: f64) -> Result<f64, (&'static str, String)> {
    if !(f.is_finite() && f > 0.0) {
        return Err((gcode::code::E_FEED, format!("feed {f}")));
    }
    match mode {
        FeedMode::PerMinute => Ok(f / 60.0),
        // The move takes 1/f minutes.
        FeedMode::InverseTime => Ok(f * len / 60.0),
        FeedMode::PerRevolution => Err((
            code::UNSUPPORTED,
            "G95 feed per revolution is not estimated".to_owned(),
        )),
    }
}

/// The travel of A, B and C (degrees); 0 for an axis that does not move or does not exist.
fn rotary_travel(from: &Joints, to: &Joints) -> [f64; 3] {
    let d = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => b - a,
        _ => 0.0,
    };
    [d(from.a, to.a), d(from.b, to.b), d(from.c, to.c)]
}

/// An arc may not turn a rotary joint: a G2/G3 block never carries a rotary word (architecture
/// §12.1), so none is estimated (rule 7).
fn no_rotary(from: &Joints, to: &Joints) -> Result<(), String> {
    for (letter, d) in ["A", "B", "C"].into_iter().zip(rotary_travel(from, to)) {
        if d != 0.0 {
            return Err(format!(
                "the arc turns rotary axis {letter}, which the cycle-time estimate does not \
                 support (PathCraft writes no rotary word in a G2/G3 block)"
            ));
        }
    }
    Ok(())
}

/// The junction speed between `prev` and `next` (module docs, "Corners"), mm/s.
fn corner_speed(prev: &Move, next: &Move, corners: Corners, accel: &[f64; 3]) -> f64 {
    let d = next.t0 - prev.t1;
    let s = d.length() / 2.0;
    let c = (prev.t1 + next.t0).length() / 2.0;
    if s <= 1e-12 {
        return f64::INFINITY;
    }
    match corners {
        Corners::ExactStop => 0.0,
        // sin(φ/2) ≈ φ/2 for the small tangent tolerance.
        Corners::ExactPath if s <= TANGENT_TURN_RAD / 2.0 => f64::INFINITY,
        Corners::ExactPath => 0.0,
        Corners::Blend(_) if c <= 1e-12 => 0.0,
        Corners::Blend(delta) => {
            let r_tol = delta * c * (1.0 + c) / (s * s);
            let r_fit = 0.5 * prev.len.min(next.len) * c / s;
            let normal = d * (1.0 / (2.0 * s));
            let a_n = Rates::along(accel, abs3(normal));
            (a_n * r_tol.min(r_fit)).sqrt()
        }
    }
}

/// The junction speed between two feed moves that turn a rotary joint, with the unit directions
/// `a` and `b` in joint space and `shorter` the shorter one's length there (module docs, "Rotary
/// feeds"): [`corner_speed`]'s rule with the joints' accelerations along the corner's normal.
fn joint_corner_speed(
    a: [f64; 6],
    b: [f64; 6],
    shorter: f64,
    corners: Corners,
    accel: &[Option<f64>; 6],
) -> f64 {
    let norm = |f: &dyn Fn(f64, f64) -> f64| {
        a.iter()
            .zip(b)
            .map(|(x, y)| f(*x, y) * f(*x, y))
            .sum::<f64>()
            .sqrt()
    };
    let s = norm(&|x, y| y - x) / 2.0;
    let c = norm(&|x, y| x + y) / 2.0;
    if s <= 1e-12 {
        return f64::INFINITY;
    }
    match corners {
        Corners::ExactStop => 0.0,
        Corners::ExactPath if s <= TANGENT_TURN_RAD / 2.0 => f64::INFINITY,
        Corners::ExactPath => 0.0,
        Corners::Blend(_) if c <= 1e-12 => 0.0,
        Corners::Blend(delta) => {
            let r_tol = delta * c * (1.0 + c) / (s * s);
            let r_fit = 0.5 * shorter * c / s;
            // The most along the normal such that no joint exceeds its own acceleration.
            let a_n = a
                .iter()
                .zip(b)
                .zip(accel)
                .filter_map(|((x, y), lim)| {
                    let n = ((y - x) / (2.0 * s)).abs();
                    (n > 1e-12).then(|| lim.map_or(0.0, |l| l / n))
                })
                .fold(f64::INFINITY, f64::min);
            (a_n * r_tol.min(r_fit)).sqrt()
        }
    }
}

/// A circular or helical arc as the reader gives it: `pos(φ) = center + r·(cos φ·e1 + sign·sin φ
/// ·e2) + rise·φ·n` for φ in `[0, sweep]`.
#[derive(Debug, Clone, Copy)]
struct ArcGeom {
    e1: Vec3,
    e2: Vec3,
    n: Vec3,
    sign: f64,
    r: f64,
    sweep: f64,
    /// Rise along `n` per radian.
    rise: f64,
    len: f64,
    curvature_radius: f64,
}

impl ArcGeom {
    /// `None` for a radius of 0. The sweep follows the reader: in (0, 2π] from `from` to `to`
    /// in the plane (a full turn when they coincide there), plus `turns` full turns.
    fn new(from: Vec3, to: Vec3, center: Vec3, n: Vec3, ccw: bool, turns: u32) -> Option<ArcGeom> {
        let r0 = from - center;
        let r0 = r0 - n * r0.dot(n);
        let r = r0.length();
        if r.is_nan() || r <= 1e-9 {
            return None;
        }
        let e1 = r0 * (1.0 / r);
        let e2 = n.cross(e1);
        let sign = if ccw { 1.0 } else { -1.0 };
        let d = to - center;
        let (x, y) = (d.dot(e1), sign * d.dot(e2));
        let in_plane = {
            let q = to - from;
            (q - n * q.dot(n)).length()
        };
        let mut sweep = if in_plane <= 1e-9 {
            2.0 * PI
        } else {
            m::atan2(y, x)
        };
        if sweep <= 0.0 {
            sweep += 2.0 * PI;
        }
        sweep += 2.0 * PI * f64::from(turns);
        let h = (to - from).dot(n);
        let rise = h / sweep;
        let len = ((r * sweep) * (r * sweep) + h * h).sqrt();
        Some(ArcGeom {
            e1,
            e2,
            n,
            sign,
            r,
            sweep,
            rise,
            len,
            curvature_radius: (r * r + rise * rise) / r,
        })
    }

    /// The unit tangent at φ.
    fn tangent(&self, phi: f64) -> Vec3 {
        let t = self.e1 * (-self.r * m::sin(phi))
            + self.e2 * (self.sign * self.r * m::cos(phi))
            + self.n * self.rise;
        let l = t.length();
        if l > 0.0 { t * (1.0 / l) } else { t }
    }
}

#[cfg(test)]
#[path = "cycle_time_tests.rs"]
mod tests;
