//! Machine-neutral toolpath IR (architecture §4).
//!
//! Coordinates are in the setup's workpiece frame, mm. Every position is a `Pose` (tip plus tool
//! axis); the IR never holds joint values, units, dialect words or line numbers. `validate`
//! checks the invariants of §4 and rejects what this build cannot machine with
//! `unsupported_axis_mode`.
//!
//! **Indexed work** (architecture §12.1). An `Indexed` block changes its tool axis only through
//! `Item::Reorient`, which the post writes as a rotation on the clearance surface and which
//! holds where the turn leaves the tip; between reorientations every move keeps the axis, and
//! arcs lie normal to it. Hints name the
//! machine's rotary joints (`validate_with_joints`). [`Program::moved`] carries a program into
//! another frame (the operation frame of an index position and back).
//!
//! **Simultaneous work** (architecture §4, §12.1). A `Simultaneous` block may turn its tool axis
//! on any move. A line turns it along the great circle from the start axis to `to.axis`, so the
//! two must not be opposite (the circle would be undefined; how near counts as opposite is the
//! machine chain's question, [`validate_on_chain`]). An arc is a rigid turn about the
//! line through `center` along `normal`: the tip keeps its distance from that line and the tool
//! axis turns with it, by the angle the tip turns ([`arc_turned_axis`]); an arc whose normal is
//! along the tool axis turns nothing, as in the other modes. Hints name the machine's rotary
//! joints, once each, with finite angles. Whether the poses are reachable and the hints reach
//! them and turn the joint the way each move turns the tool is a question of the machine's
//! kinematic chain: [`validate_on_chain`] (module `on_chain`), which the strategy output's pose
//! chains share (`pathcraft_strategy::PoseChain::check`). This build validates such blocks; the
//! post refuses them with `unsupported_axis_mode` until it writes them (roadmap M7.10).
//!
//! Source: the rotation of a vector about a unit axis by an angle given through its cosine and
//! sine, Rodrigues' formula, R. M. Murray, Z. Li, S. S. Sastry, "A Mathematical Introduction to
//! Robotic Manipulation" (CRC Press, 1994), §2.2, eq. 2.14.
//!
//! **Laser work.** `Item::Laser` puts a laser in the cutter's place until the next tool change,
//! arms it and disarms it again. A laser's feed moves are `MoveKind::Beam`s with their power,
//! valid only while it is armed, and its rapids never burn. A laser's pose is
//! its focus, with the tool axis pointing back along the beam (`pathcraft_tool::Laser`, module
//! docs), so nothing here knows a focus height. Power is a fraction of the machine's full power
//! from 0 to 1, 0 being the beam off: the IR stays machine-neutral, and a post scales it to its
//! controller's S word. Whether a power suits the laser head and the machine is their check
//! (`Laser::check_power`, `MachineLaser::allows`), not the IR's.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use pathcraft_geom::Iso3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::fmt;

mod on_chain;
pub use on_chain::Path;
pub use on_chain::Turns;
pub use on_chain::validate_on_chain;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// The setup id.
    pub setup: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub source: OpRef,
    pub axis_mode: AxisMode,
    pub items: Vec<Item>,
}

/// The operation (and region) a block comes from, for diagnostics and blame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRef {
    pub op_id: String,
    pub region: Option<u32>,
}

/// How the tool axis may change within a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisMode {
    /// Constant in the block.
    Fixed,
    /// Changes only through `Item::Reorient`.
    Indexed,
    /// May change on any move.
    Simultaneous,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    ToolChange {
        tool: String,
        number: u32,
    },
    Spindle {
        rpm: f64,
        dir: SpindleDir,
    },
    Coolant {
        flood: bool,
        mist: bool,
    },
    Dwell {
        seconds: f64,
    },
    /// Arms the laser `tool` (an id of the job's `lasers`) in `mode`, or disarms it (`Off`).
    /// It takes the place of `ToolChange` and `Spindle` for laser work: until the next tool
    /// change the spindle stays off and feed moves are `MoveKind::Beam`s, valid while armed.
    Laser {
        tool: String,
        mode: LaserMode,
    },
    Move(Move),
    /// Indexed rotation; starts and ends on the clearance surface. `axis` is the tool axis
    /// after the turn and `to` the tip's position after it, both in the workpiece frame (mm):
    /// a rotary joint turning alone carries the tip round its axis, so the next move starts
    /// at `to`.
    Reorient {
        axis: UnitVec3,
        hint: Vec<JointHint>,
        to: Vec3,
    },
    /// High level; the post emits a canned cycle or expands it to G0/G1.
    Cycle(DrillCycle),
    /// Optional stop or manual tool change.
    Pause {
        reason: String,
    },
    /// ASCII-sanitised by the post.
    Comment(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpindleDir {
    Cw,
    Ccw,
    Off,
}

/// How an armed laser turns a move's power into light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaserMode {
    /// The controller scales the power with the actual speed along the path, so the energy per
    /// length holds through acceleration, and the beam is off at rest (GRBL's M4 in laser mode).
    Dynamic,
    /// The power is held whatever the speed, also at rest (M3).
    Constant,
    /// Disarmed: no move burns.
    Off,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    pub kind: MoveKind,
    pub shape: Shape,
    pub to: Pose,
    /// Unwrapped rotary angles the strategy intends; usually empty.
    pub hint: Vec<JointHint>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MoveKind {
    Rapid,
    /// `f` is the tool-tip speed relative to the workpiece, mm/min.
    Feed {
        f: f64,
        class: FeedClass,
    },
    /// A feed move of an armed laser: `f` as for `Feed`, `power` the beam's power along the
    /// move as a fraction of the machine's full power, 0 (the beam off, as on a raster line's
    /// overscan) to 1.
    Beam {
        f: f64,
        power: f64,
    },
}

/// Informational only (preview colours, statistics); never changes the motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedClass {
    Cut,
    Plunge,
    Ramp,
    LeadIn,
    LeadOut,
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Line,
    /// A helix when the end differs from the start along `normal`. `turns` full turns are added
    /// to the arc from start to end.
    Arc {
        center: Vec3,
        normal: UnitVec3,
        ccw: bool,
        turns: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct JointHint {
    pub joint: String,
    pub deg: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrillCycle {
    pub holes: Vec<Vec3>,
    /// Height of the retract plane along the tool axis.
    pub r_plane: f64,
    /// Height of the hole bottom along the tool axis.
    pub depth: f64,
    pub peck: Option<f64>,
    pub dwell: Option<f64>,
    pub retract: CycleRetract,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleRetract {
    ToR,
    ToInitial,
}

pub mod code {
    pub const UNSUPPORTED_AXIS_MODE: &str = "unsupported_axis_mode";
    pub const INVALID_IR: &str = "invalid_ir";
}

/// A broken invariant, located by block and item index.
#[derive(Debug, Clone, PartialEq)]
pub struct IrError {
    pub code: &'static str,
    pub block: usize,
    pub item: usize,
    pub op_id: String,
    pub message: String,
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} in operation {} (block {}, item {}): {}",
            self.code, self.op_id, self.block, self.item, self.message
        )
    }
}

impl std::error::Error for IrError {}

/// Tolerance for `|to − center| = |from − center|` after projection onto the arc plane (§4).
pub const ARC_RADIUS_TOL: f64 = 1e-6;
/// Tolerance for comparing unit vectors component-wise.
pub(crate) const AXIS_TOL: f64 = 1e-12;

/// The angle (radians) a tool axis may differ from where an arc of radius `r` (mm) turns it, in a
/// `Simultaneous` block (D143): an axis that far off moves a point at the arc's radius by at most
/// [`ARC_RADIUS_TOL`], the scale the radius check accepts, while the rounding of an arc's end
/// points grows as their coordinates' ulp over `r`, which no fixed angle covers at every radius.
pub fn arc_axis_tol(r: f64) -> f64 {
    ARC_RADIUS_TOL / r
}

/// The angle (radians, 0 to π) between two directions; accurate near 0 and π.
pub(crate) fn angle_between(a: Vec3, b: Vec3) -> f64 {
    m::atan2(a.cross(b).length(), a.dot(b))
}

/// The angle (radians, 0 to π/2) between the lines along two directions.
pub(crate) fn angle_to_line(a: Vec3, line: Vec3) -> f64 {
    m::atan2(a.cross(line).length(), a.dot(line).abs())
}

/// The tool axis at the end of an arc from `from` to `to` about the line through `center` along
/// `normal`, when the axis turns rigidly with the tip (a `Simultaneous` block, architecture
/// §12.1): `from.axis` turned about `normal` by the angle from the tip's start to its end, seen
/// in the plane normal to `normal`. Whole turns and the direction of travel do not change it.
/// An error when the tip lies on the line at either end (no angle), or a number is not finite.
pub fn arc_turned_axis(
    from: Pose,
    to: Vec3,
    center: Vec3,
    normal: UnitVec3,
) -> Result<UnitVec3, String> {
    let n = normal.get();
    let flat = |v: Vec3| v - n * v.dot(n);
    let (a, b) = (flat(from.p - center), flat(to - center));
    let (ra, rb) = (a.length(), b.length());
    if !(ra.is_finite() && rb.is_finite()) {
        return Err(format!(
            "the arc's radius is not finite ({ra} at the start, {rb} at the end)"
        ));
    }
    if !(ra > ARC_RADIUS_TOL && rb > ARC_RADIUS_TOL) {
        return Err(format!(
            "the tip lies on the arc's axis (radius {ra} at the start, {rb} at the end)"
        ));
    }
    let (a, b) = (a * (1.0 / ra), b * (1.0 / rb));
    // Rodrigues' formula with the turn's cosine and sine taken from the two radii.
    let (cos, sin) = (a.dot(b), n.dot(a.cross(b)));
    let v = from.axis.get();
    UnitVec3::new(v * cos + n.cross(v) * sin + n * (n.dot(v) * (1.0 - cos)))
        .ok_or_else(|| "the turned tool axis is not finite".to_owned())
}

/// Checks the invariants of architecture §4 for a machine without rotary joints: every hint is
/// an error. `start` is the setup's start pose on its clearance surface. Returns every problem
/// found.
///
/// A `Simultaneous` block is judged here as geometry only: its poses' reach, its hints against
/// its moves, and how near two axes of a line may come to opposite are the machine's, and only
/// [`validate_on_chain`] judges such a block in full.
pub fn validate(program: &Program, start: Pose) -> Result<(), Vec<IrError>> {
    validate_with_joints(program, start, &[])
}

/// [`validate`] for a machine whose rotary joints are named `joints`: a hint in an `Indexed` or a
/// `Simultaneous` block must name one of them, once per move, with a finite angle. What the
/// machine's chain says about the hints is [`validate_on_chain`]'s, which alone judges a
/// `Simultaneous` block in full.
pub fn validate_with_joints(
    program: &Program,
    start: Pose,
    joints: &[&str],
) -> Result<(), Vec<IrError>> {
    let mut errs = Vec::new();
    let mut from = start;
    let mut tool = false;
    let mut spindle_on = false;
    // A laser item puts the laser in the cutter's place until the next tool change; armed, its
    // beam moves burn.
    let mut laser_head = false;
    let mut laser_on = false;
    for (b, block) in program.blocks.iter().enumerate() {
        let mut err = |item: usize, code: &'static str, message: String| {
            errs.push(IrError {
                code,
                block: b,
                item,
                op_id: block.source.op_id.clone(),
                message,
            });
        };
        // Fixed blocks hold +Z, Indexed ones turn by Reorient, Simultaneous ones on any move
        // (architecture §4, invariant 2).
        let mode = block.axis_mode;
        for (i, item) in block.items.iter().enumerate() {
            match item {
                Item::ToolChange { tool: id, number } => {
                    if id.is_empty() || *number == 0 {
                        err(
                            i,
                            code::INVALID_IR,
                            "tool change without a tool id or with T0".to_owned(),
                        );
                    }
                    if laser_on {
                        err(
                            i,
                            code::INVALID_IR,
                            "tool change under an armed laser".to_owned(),
                        );
                        laser_on = false;
                    }
                    tool = true;
                    spindle_on = false;
                    laser_head = false;
                }
                Item::Laser { tool: id, mode } => {
                    if id.is_empty() {
                        err(i, code::INVALID_IR, "laser without a tool id".to_owned());
                    }
                    laser_head = true;
                    laser_on = *mode != LaserMode::Off;
                    if spindle_on {
                        err(
                            i,
                            code::INVALID_IR,
                            "a laser item while the spindle runs".to_owned(),
                        );
                    }
                }
                Item::Spindle { rpm, dir } => {
                    spindle_on = *dir != SpindleDir::Off;
                    if spindle_on && laser_head {
                        err(
                            i,
                            code::INVALID_IR,
                            "spindle started with a laser in the cutter's place".to_owned(),
                        );
                    }
                    if spindle_on && !(rpm.is_finite() && *rpm > 0.0) {
                        err(
                            i,
                            code::INVALID_IR,
                            format!("spindle speed {rpm} must be above 0"),
                        );
                    }
                }
                Item::Coolant { .. } | Item::Comment(_) | Item::Pause { .. } => {}
                Item::Dwell { seconds } => {
                    if !(seconds.is_finite() && *seconds >= 0.0) {
                        err(
                            i,
                            code::INVALID_IR,
                            format!("dwell {seconds} s must not be negative"),
                        );
                    }
                }
                Item::Reorient { axis, hint, to } => {
                    if mode != AxisMode::Indexed {
                        err(
                            i,
                            code::UNSUPPORTED_AXIS_MODE,
                            format!(
                                "a reorientation in a {:?} block (only Indexed blocks turn the \
                                 axis this way)",
                                block.axis_mode
                            ),
                        );
                    }
                    if !axis.get().is_finite() {
                        err(
                            i,
                            code::INVALID_IR,
                            format!("reorientation axis {} is not finite", axis.get()),
                        );
                    } else if !to.is_finite() {
                        err(
                            i,
                            code::INVALID_IR,
                            format!("position {to} after the reorientation is not finite"),
                        );
                        from = Pose::new(from.p, *axis);
                    } else {
                        from = Pose::new(*to, *axis);
                    }
                    for e in check_hints(hint, joints) {
                        err(i, code::INVALID_IR, e);
                    }
                }
                Item::Move(m) => {
                    match (m.kind, laser_head) {
                        // A laser moves without a spindle; its rapids never burn.
                        (MoveKind::Rapid, true) => {}
                        (MoveKind::Beam { .. }, _) => {
                            if !laser_on {
                                err(
                                    i,
                                    code::INVALID_IR,
                                    "a beam move before the laser is armed".to_owned(),
                                );
                            }
                        }
                        (MoveKind::Feed { .. }, true) => err(
                            i,
                            code::INVALID_IR,
                            "a laser's feed move has to say its power (a beam move)".to_owned(),
                        ),
                        (MoveKind::Rapid | MoveKind::Feed { .. }, false) => {
                            if !tool || !spindle_on {
                                err(
                                    i,
                                    code::INVALID_IR,
                                    "motion before a tool change and a running spindle".to_owned(),
                                );
                            }
                        }
                    }
                    let problems = match mode {
                        AxisMode::Fixed => check_move(m, from),
                        AxisMode::Indexed => check_indexed_move(m, from, joints),
                        AxisMode::Simultaneous => check_simultaneous_move(m, from, joints),
                    };
                    for e in problems {
                        err(i, e.0, e.1);
                    }
                    from = m.to;
                }
                Item::Cycle(c) => {
                    if laser_head {
                        err(i, code::INVALID_IR, "a drill cycle with a laser".to_owned());
                    } else if !tool || !spindle_on {
                        err(
                            i,
                            code::INVALID_IR,
                            "motion before a tool change and a running spindle".to_owned(),
                        );
                    }
                    for e in check_cycle(c) {
                        err(i, code::INVALID_IR, e);
                    }
                }
            }
        }
    }
    // A program never ends with its laser armed.
    if laser_on && let Some((b, block)) = program.blocks.iter().enumerate().next_back() {
        errs.push(IrError {
            code: code::INVALID_IR,
            block: b,
            item: block.items.len().saturating_sub(1),
            op_id: block.source.op_id.clone(),
            message: "the program ends with the laser armed".to_owned(),
        });
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// A move of a `Fixed` block: the axis +Z, no hints.
fn check_move(m: &Move, from: Pose) -> Vec<(&'static str, String)> {
    let mut e = Vec::new();
    if !m.to.p.is_finite() {
        e.push((code::INVALID_IR, format!("target {} is not finite", m.to.p)));
        return e;
    }
    if !m.to.axis.approx_eq(UnitVec3::Z, AXIS_TOL) {
        e.push((
            code::UNSUPPORTED_AXIS_MODE,
            format!("tool axis {} is not +Z", m.to.axis.get()),
        ));
    }
    if !m.hint.is_empty() {
        e.push((
            code::UNSUPPORTED_AXIS_MODE,
            "joint hints need an Indexed or a Simultaneous block".to_owned(),
        ));
    }
    e.extend(check_motion(m, from));
    e
}

/// A move of an `Indexed` block: the axis of the last reorientation (or the block's start),
/// hints naming known joints.
fn check_indexed_move(m: &Move, from: Pose, joints: &[&str]) -> Vec<(&'static str, String)> {
    let mut e = Vec::new();
    if !m.to.p.is_finite() {
        e.push((code::INVALID_IR, format!("target {} is not finite", m.to.p)));
        return e;
    }
    if !m.to.axis.approx_eq(from.axis, AXIS_TOL) {
        e.push((
            code::INVALID_IR,
            format!(
                "tool axis {} differs from {}: an Indexed block turns the axis only by a \
                 reorientation",
                m.to.axis.get(),
                from.axis.get()
            ),
        ));
    }
    for h in check_hints(&m.hint, joints) {
        e.push((code::INVALID_IR, h));
    }
    e.extend(check_motion(m, from));
    e
}

/// A move of a `Simultaneous` block: the axis may turn (a line along the great circle, an arc
/// with the tip), hints naming known joints.
fn check_simultaneous_move(m: &Move, from: Pose, joints: &[&str]) -> Vec<(&'static str, String)> {
    let mut e = Vec::new();
    if !m.to.p.is_finite() {
        e.push((code::INVALID_IR, format!("target {} is not finite", m.to.p)));
        return e;
    }
    for h in check_hints(&m.hint, joints) {
        e.push((code::INVALID_IR, h));
    }
    e.extend(check_feed(m));
    // A line's two axes have to define its great circle. Without the chain only exactly
    // opposite axes are certain to break it (a dot product of −1, or rounding past it: an exact
    // comparison, no tolerance); how near counts as opposite is `validate_on_chain`'s (D143).
    match m.shape {
        Shape::Line => {
            if m.to.axis.get().dot(from.axis.get()) <= -1.0 {
                e.push((
                    code::INVALID_IR,
                    format!(
                        "tool axis {} is exactly opposite the start axis {}: no great circle \
                         turns one into the other",
                        m.to.axis.get(),
                        from.axis.get()
                    ),
                ));
            }
        }
        Shape::Arc { center, normal, .. } => {
            e.extend(
                turning_arc_problem(from, m.to, center, normal).map(|p| (code::INVALID_IR, p)),
            );
        }
    }
    e
}

/// Why an arc from `from` to `to` about the line through `center` along `normal` is not a
/// rigid turn about that line (a `Simultaneous` block, and a pose chain of the strategy
/// output): a centre that is not finite, a radius that differs between the ends or is zero
/// (invariant 3), a tool axis at the end further than [`arc_axis_tol`] of the arc's radius from
/// the start axis turned with the tip ([`arc_turned_axis`]). `None` when it is one.
pub fn turning_arc_problem(from: Pose, to: Pose, center: Vec3, normal: UnitVec3) -> Option<String> {
    if !center.is_finite() {
        return Some(format!("arc centre {center} is not finite"));
    }
    if let Some((_, p)) = check_arc_radius(from, to.p, center, normal)
        .into_iter()
        .next()
    {
        return Some(p);
    }
    let n = normal.get();
    let r = (from.p - center - n * (from.p - center).dot(n)).length();
    let tol = arc_axis_tol(r);
    match arc_turned_axis(from, to.p, center, normal) {
        Ok(axis) if angle_between(axis.get(), to.axis.get()) <= tol => None,
        Ok(axis) => Some(format!(
            "tool axis {} at the arc's end does not turn with the arc: turning {} with the tip \
             gives {}, {:e} rad away (at most {tol:e} rad on an arc of radius {r} mm)",
            to.axis.get(),
            from.axis.get(),
            axis.get(),
            angle_between(axis.get(), to.axis.get())
        )),
        Err(p) => Some(p),
    }
}

fn check_hints(hints: &[JointHint], joints: &[&str]) -> Vec<String> {
    hints
        .iter()
        .enumerate()
        .filter_map(|(k, h)| {
            if hints.iter().take(k).any(|e| e.joint == h.joint) {
                Some(format!("two hints for joint {}", h.joint))
            } else if !joints.contains(&h.joint.as_str()) {
                Some(format!(
                    "hint for joint {:?}, which is not a rotary joint of the machine",
                    h.joint
                ))
            } else if !h.deg.is_finite() {
                Some(format!(
                    "hint {} for joint {} is not finite",
                    h.deg, h.joint
                ))
            } else {
                None
            }
        })
        .collect()
}

/// Feed, power and arc checks of the `Fixed` and `Indexed` modes: an arc lies in the plane
/// normal to the tool axis.
fn check_motion(m: &Move, from: Pose) -> Vec<(&'static str, String)> {
    let mut e = check_feed(m);
    if let Shape::Arc { center, normal, .. } = m.shape {
        if !center.is_finite() {
            e.push((
                code::INVALID_IR,
                format!("arc centre {center} is not finite"),
            ));
            return e;
        }
        let axis = m.to.axis;
        if !(normal.approx_eq(axis, AXIS_TOL) || normal.approx_eq(-axis, AXIS_TOL)) {
            e.push((
                code::INVALID_IR,
                "arc normal is not along the tool axis".to_owned(),
            ));
            return e; // the radii are measured in the arc plane, which is wrong then
        }
        e.extend(check_arc_radius(from, m.to.p, center, normal));
    }
    e
}

/// `|to − center| = |from − center|` in the plane normal to `normal`, and not zero (invariant 3).
fn check_arc_radius(
    from: Pose,
    to: Vec3,
    center: Vec3,
    normal: UnitVec3,
) -> Vec<(&'static str, String)> {
    let n = normal.get();
    let flat = |v: Vec3| v - n * v.dot(n);
    let r0 = flat(from.p - center).length();
    let r1 = flat(to - center).length();
    if r0 <= ARC_RADIUS_TOL {
        vec![(code::INVALID_IR, "arc of zero radius".to_owned())]
    } else if (r0 - r1).abs() > ARC_RADIUS_TOL {
        vec![(
            code::INVALID_IR,
            format!("arc radius {r0} at the start but {r1} at the end"),
        )]
    } else {
        Vec::new()
    }
}

/// A move's feed and, for a beam move, its power.
fn check_feed(m: &Move) -> Vec<(&'static str, String)> {
    let mut e = Vec::new();
    match m.kind {
        MoveKind::Rapid => {}
        MoveKind::Feed { f, .. } => {
            if !(f.is_finite() && f > 0.0) {
                e.push((code::INVALID_IR, format!("feed {f} must be above 0")));
            }
        }
        MoveKind::Beam { f, power } => {
            if !(f.is_finite() && f > 0.0) {
                e.push((code::INVALID_IR, format!("feed {f} must be above 0")));
            }
            if !(power.is_finite() && (0.0..=1.0).contains(&power)) {
                e.push((
                    code::INVALID_IR,
                    format!("beam power {power} must be a fraction of full power from 0 to 1"),
                ));
            }
        }
    }
    e
}

fn check_cycle(c: &DrillCycle) -> Vec<String> {
    let mut e = Vec::new();
    if c.holes.is_empty() {
        e.push("drill cycle without holes".to_owned());
    }
    if let Some(h) = c.holes.iter().find(|h| !h.is_finite()) {
        e.push(format!("hole {h} is not finite"));
    }
    if !(c.r_plane.is_finite() && c.depth.is_finite() && c.depth < c.r_plane) {
        e.push(format!(
            "hole bottom {} must lie below the R plane {}",
            c.depth, c.r_plane
        ));
    }
    if let Some(p) = c.peck
        && !(p.is_finite() && p > 0.0)
    {
        e.push(format!("peck {p} must be above 0"));
    }
    if let Some(d) = c.dwell
        && !(d.is_finite() && d >= 0.0)
    {
        e.push(format!("dwell {d} must not be negative"));
    }
    e
}

impl Program {
    /// The program carried into another frame by the rigid motion `by`: every position, arc
    /// centre, arc normal and tool axis is mapped, and a drill cycle's heights along the tool
    /// axis shift by the motion's translation along the (mapped) axis; a reorientation's `to` is
    /// a position like any other. `start_axis` is the tool
    /// axis before the first item (the setup's start pose). Hints are joint angles, which no
    /// frame changes. A non-finite motion is an error.
    pub fn moved(&self, by: &Iso3, start_axis: UnitVec3) -> Result<Program, IrError> {
        let bad = |block: usize, item: usize, message: String| IrError {
            code: code::INVALID_IR,
            block,
            item,
            op_id: self
                .blocks
                .get(block)
                .map(|b| b.source.op_id.clone())
                .unwrap_or_default(),
            message,
        };
        let finite = by.trans.is_finite() && by.rot.0.iter().flatten().all(|x| x.is_finite());
        if !finite {
            return Err(bad(0, 0, "the frame motion is not finite".to_owned()));
        }
        let mut axis = start_axis;
        let mut blocks = Vec::with_capacity(self.blocks.len());
        for (b, block) in self.blocks.iter().enumerate() {
            let turn = |item: usize, v: UnitVec3| {
                UnitVec3::new(by.vector(v.get()))
                    .ok_or_else(|| bad(b, item, format!("direction {} maps to zero", v.get())))
            };
            let mut items = Vec::with_capacity(block.items.len());
            for (i, item) in block.items.iter().enumerate() {
                let moved = match item {
                    Item::Move(m) => {
                        axis = m.to.axis;
                        let shape = match m.shape {
                            Shape::Line => Shape::Line,
                            Shape::Arc {
                                center,
                                normal,
                                ccw,
                                turns,
                            } => Shape::Arc {
                                center: by.point(center),
                                normal: turn(i, normal)?,
                                ccw,
                                turns,
                            },
                        };
                        Item::Move(Move {
                            kind: m.kind,
                            shape,
                            to: Pose::new(by.point(m.to.p), turn(i, m.to.axis)?),
                            hint: m.hint.clone(),
                        })
                    }
                    Item::Reorient { axis: a, hint, to } => {
                        axis = *a;
                        Item::Reorient {
                            axis: turn(i, *a)?,
                            hint: hint.clone(),
                            to: by.point(*to),
                        }
                    }
                    Item::Cycle(c) => {
                        let shift = by.trans.dot(turn(i, axis)?.get());
                        Item::Cycle(DrillCycle {
                            holes: c.holes.iter().map(|&h| by.point(h)).collect(),
                            r_plane: c.r_plane + shift,
                            depth: c.depth + shift,
                            ..c.clone()
                        })
                    }
                    other => other.clone(),
                };
                items.push(moved);
            }
            blocks.push(Block {
                source: block.source.clone(),
                axis_mode: block.axis_mode,
                items,
            });
        }
        Ok(Program {
            setup: self.setup.clone(),
            blocks,
        })
    }
}

#[cfg(test)]
mod arc_axis_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::m;

    fn at(x: f64, y: f64, z: f64) -> Pose {
        Pose::new(Vec3::new(x, y, z), UnitVec3::Z)
    }

    fn feed(p: Pose) -> Item {
        Item::Move(Move {
            kind: MoveKind::Feed {
                f: 1000.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Line,
            to: p,
            hint: vec![],
        })
    }

    fn program(items: Vec<Item>, axis_mode: AxisMode) -> Program {
        Program {
            setup: "top".into(),
            blocks: vec![Block {
                source: OpRef {
                    op_id: "op-1".into(),
                    region: None,
                },
                axis_mode,
                items,
            }],
        }
    }

    fn head() -> Vec<Item> {
        vec![
            Item::ToolChange {
                tool: "flat6".into(),
                number: 1,
            },
            Item::Spindle {
                rpm: 18000.0,
                dir: SpindleDir::Cw,
            },
        ]
    }

    fn codes(p: &Program) -> Vec<&'static str> {
        validate(p, at(0.0, 0.0, 30.0))
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.code)
            .collect()
    }

    #[test]
    fn a_simple_program_is_valid() {
        let mut items = head();
        items.push(Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Line,
            to: at(0.0, 0.0, 5.0),
            hint: vec![],
        }));
        items.push(feed(at(0.0, 0.0, 0.0)));
        items.push(feed(at(10.0, 0.0, 0.0)));
        // Half circle about (15, 0) back to the start radius, then a helix down 1 mm.
        items.push(Item::Move(Move {
            kind: MoveKind::Feed {
                f: 800.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Arc {
                center: Vec3::new(15.0, 0.0, 0.0),
                normal: UnitVec3::Z,
                ccw: true,
                turns: 0,
            },
            to: at(20.0, 0.0, 0.0),
            hint: vec![],
        }));
        items.push(Item::Move(Move {
            kind: MoveKind::Feed {
                f: 800.0,
                class: FeedClass::Ramp,
            },
            shape: Shape::Arc {
                center: Vec3::new(15.0, 0.0, -1.0),
                normal: -UnitVec3::Z,
                ccw: false,
                turns: 2,
            },
            to: at(10.0, 0.0, -1.0),
            hint: vec![],
        }));
        assert_eq!(
            validate(&program(items, AxisMode::Fixed), at(0.0, 0.0, 30.0)),
            Ok(())
        );
    }

    #[test]
    fn motion_needs_a_tool_and_a_running_spindle() {
        assert_eq!(
            codes(&program(vec![feed(at(1.0, 0.0, 0.0))], AxisMode::Fixed)),
            vec!["invalid_ir"]
        );
        let mut items = head();
        items.push(Item::Spindle {
            rpm: 0.0,
            dir: SpindleDir::Off,
        });
        items.push(feed(at(1.0, 0.0, 0.0)));
        assert_eq!(codes(&program(items, AxisMode::Fixed)), vec!["invalid_ir"]);
    }

    #[test]
    fn multi_axis_content_outside_indexed_blocks_is_unsupported() {
        assert_eq!(
            codes(&program(head(), AxisMode::Indexed)),
            Vec::<&str>::new()
        );
        assert_eq!(
            codes(&program(head(), AxisMode::Simultaneous)),
            Vec::<&str>::new()
        );
        let mut items = head();
        items.push(Item::Reorient {
            axis: UnitVec3::X,
            hint: vec![],
            to: Vec3::new(0.0, 30.0, 0.0),
        });
        assert_eq!(
            codes(&program(items, AxisMode::Fixed)),
            vec!["unsupported_axis_mode"]
        );
        let mut items = head();
        items.push(feed(Pose::new(Vec3::new(1.0, 0.0, 0.0), UnitVec3::X)));
        assert_eq!(
            codes(&program(items, AxisMode::Fixed)),
            vec!["unsupported_axis_mode"]
        );
        let mut items = head();
        items.push(Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Line,
            to: at(0.0, 0.0, 5.0),
            hint: vec![JointHint {
                joint: "A".into(),
                deg: 90.0,
            }],
        }));
        assert_eq!(
            codes(&program(items, AxisMode::Fixed)),
            vec!["unsupported_axis_mode"]
        );
    }

    /// The start of the simultaneous tests: the tip 20 mm above the X axis, axis +Z.
    fn sim_start() -> Pose {
        at(0.0, 0.0, 20.0)
    }

    /// The pose at angle `deg` about +X (the right-hand rule) of the tip 20 mm above the X axis
    /// at `x`, axis radial: as a part-side A turns the tool round the part.
    fn about_x(x: f64, deg: f64) -> Pose {
        let a = deg * m::PI / 180.0;
        let (c, s) = (m::cos(a), m::sin(a));
        Pose::new(
            Vec3::new(x, -20.0 * s, 20.0 * c),
            UnitVec3::new(Vec3::new(0.0, -s, c)).unwrap(),
        )
    }

    fn sim_codes(items: Vec<Item>) -> Vec<&'static str> {
        let mut all = head();
        all.extend(items);
        validate_with_joints(&program(all, AxisMode::Simultaneous), sim_start(), &["A"])
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.code)
            .collect()
    }

    fn sim_messages(items: Vec<Item>) -> Vec<String> {
        let mut all = head();
        all.extend(items);
        validate_with_joints(&program(all, AxisMode::Simultaneous), sim_start(), &["A"])
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.message)
            .collect()
    }

    fn sim_arc(ccw: bool, turns: u32, to: Pose, hint: Vec<JointHint>) -> Item {
        Item::Move(Move {
            kind: MoveKind::Feed {
                f: 600.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Arc {
                center: Vec3::ZERO,
                normal: UnitVec3::X,
                ccw,
                turns,
            },
            to,
            hint,
        })
    }

    fn sim_line(to: Pose) -> Item {
        Item::Move(Move {
            kind: MoveKind::Feed {
                f: 600.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Line,
            to,
            hint: vec![],
        })
    }

    #[test]
    fn a_simultaneous_block_turns_its_axis_on_any_move() {
        let none = Vec::<&str>::new();
        // A helix about the X axis: 10 mm along it while the tip and the axis turn a quarter
        // turn, the axis radial throughout; the same ends by the long way round, and with a
        // whole turn more, end on the same axis.
        assert_eq!(
            sim_codes(vec![sim_arc(true, 0, about_x(10.0, 90.0), hint(90.0))]),
            none
        );
        assert_eq!(
            sim_codes(vec![sim_arc(false, 0, about_x(10.0, 90.0), vec![])]),
            none
        );
        assert_eq!(
            sim_codes(vec![sim_arc(true, 1, about_x(10.0, 90.0), vec![])]),
            none
        );
        // Half and whole turns (start and end on the same radius).
        assert_eq!(
            sim_codes(vec![sim_arc(true, 0, about_x(0.0, 180.0), vec![])]),
            none
        );
        assert_eq!(
            sim_codes(vec![sim_arc(true, 0, about_x(5.0, 0.0), vec![])]),
            none
        );
        // A line turns the axis along a great circle; an arc in the plane normal to the axis
        // turns nothing, as in a fixed block.
        assert_eq!(sim_codes(vec![sim_line(about_x(3.0, 30.0))]), none);
        assert_eq!(
            sim_codes(vec![Item::Move(Move {
                kind: MoveKind::Feed {
                    f: 600.0,
                    class: FeedClass::Cut,
                },
                shape: Shape::Arc {
                    center: Vec3::new(5.0, 0.0, 0.0),
                    normal: UnitVec3::Z,
                    ccw: true,
                    turns: 0,
                },
                to: at(10.0, 0.0, 20.0),
                hint: vec![],
            })]),
            none
        );
        // A program in another frame keeps its arcs' turns (a rigid motion keeps them).
        let mut items = head();
        items.push(sim_arc(true, 0, about_x(10.0, 90.0), vec![]));
        items.push(sim_line(about_x(12.0, 120.0)));
        let p = program(items, AxisMode::Simultaneous);
        let by = Iso3::rotation_about(UnitVec3::Y, Vec3::new(1.0, 2.0, 3.0), 0.7);
        let moved = p.moved(&by, UnitVec3::Z).unwrap();
        let start = Pose::new(by.point(sim_start().p), turn(&by, sim_start().axis));
        assert_eq!(validate(&moved, start), Ok(()));
        // A reorientation stays the Indexed mode's.
        assert_eq!(
            sim_codes(vec![reorient(UnitVec3::Y, 90.0, Vec3::new(0.0, 20.0, 0.0))]),
            vec!["unsupported_axis_mode"]
        );
    }

    fn turn(by: &Iso3, v: UnitVec3) -> UnitVec3 {
        UnitVec3::new(by.vector(v.get())).unwrap()
    }

    #[test]
    fn an_arc_whose_axis_does_not_turn_with_it_is_invalid() {
        // The tip turns a quarter turn about X but the axis stays +Z.
        let tip = about_x(10.0, 90.0).p;
        let stays = Pose::new(tip, UnitVec3::Z);
        assert_eq!(
            sim_codes(vec![sim_arc(true, 0, stays, vec![])]),
            vec!["invalid_ir"]
        );
        assert!(
            sim_messages(vec![sim_arc(true, 0, stays, vec![])])
                .iter()
                .any(|m| m.contains("does not turn with the arc")),
        );
        // Turned the other way.
        let wrong = Pose::new(tip, about_x(0.0, -90.0).axis);
        assert_eq!(
            sim_codes(vec![sim_arc(true, 0, wrong, vec![])]),
            vec!["invalid_ir"]
        );
        // An end off the start's radius, and a tip on the arc's line.
        let off = Pose::new(Vec3::new(10.0, -21.0, 0.0), about_x(0.0, 90.0).axis);
        assert_eq!(
            sim_codes(vec![sim_arc(true, 0, off, vec![])]),
            vec!["invalid_ir"]
        );
        let mut items = vec![sim_line(Pose::new(Vec3::new(1.0, 0.0, 0.0), UnitVec3::Z))];
        items.push(sim_arc(true, 0, about_x(2.0, 90.0), vec![]));
        assert_eq!(sim_codes(items), vec!["invalid_ir"]);
        assert!(
            arc_turned_axis(
                at(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 5.0),
                Vec3::ZERO,
                UnitVec3::X
            )
            .unwrap_err()
            .contains("on the arc's axis")
        );
        // Radii too large for an f64 have no angle.
        let huge = Pose::new(Vec3::new(0.0, 1e308, 1e308), UnitVec3::Z);
        let e = arc_turned_axis(huge, Vec3::new(0.0, -1e308, 1e308), Vec3::ZERO, UnitVec3::X);
        assert!(e.unwrap_err().contains("not finite"));
    }

    #[test]
    fn bad_simultaneous_moves_are_invalid() {
        // NaN in the target and the centre.
        assert_eq!(
            sim_codes(vec![sim_line(at(f64::NAN, 0.0, 20.0))]),
            vec!["invalid_ir"]
        );
        let mut arc = sim_arc(true, 0, about_x(10.0, 90.0), vec![]);
        if let Item::Move(Move {
            shape: Shape::Arc { center, .. },
            ..
        }) = &mut arc
        {
            *center = Vec3::new(0.0, f64::INFINITY, 0.0);
        }
        assert_eq!(sim_codes(vec![arc]), vec!["invalid_ir"]);
        // A line to the exactly opposite axis has no great circle; how near counts as opposite
        // is the machine chain's (`on_chain`'s tests), so a nearly opposite one is geometry
        // like any other here.
        let flipped = Pose::new(Vec3::new(0.0, 0.0, 30.0), -UnitVec3::Z);
        assert_eq!(sim_codes(vec![sim_line(flipped)]), vec!["invalid_ir"]);
        assert!(sim_messages(vec![sim_line(flipped)])[0].contains("exactly opposite"));
        let nearly = UnitVec3::new(Vec3::new(0.0, 1e-6, -1.0)).unwrap();
        let near = Pose::new(Vec3::new(0.0, 0.0, 30.0), nearly);
        assert_eq!(sim_codes(vec![sim_line(near)]), Vec::<&str>::new());
        // Hints name the machine's rotary joints, with finite angles.
        let hinted = |joint: &str, deg: f64| {
            sim_arc(
                true,
                0,
                about_x(10.0, 90.0),
                vec![JointHint {
                    joint: joint.into(),
                    deg,
                }],
            )
        };
        assert_eq!(sim_codes(vec![hinted("B", 90.0)]), vec!["invalid_ir"]);
        assert_eq!(sim_codes(vec![hinted("A", f64::NAN)]), vec!["invalid_ir"]);
        let mut twice = hinted("A", 90.0);
        if let Item::Move(m) = &mut twice {
            m.hint.push(JointHint {
                joint: "A".into(),
                deg: 450.0,
            });
        }
        assert_eq!(sim_messages(vec![twice]), vec!["two hints for joint A"]);
        // A zero feed.
        let mut slow = sim_line(about_x(3.0, 30.0));
        if let Item::Move(m) = &mut slow {
            m.kind = MoveKind::Feed {
                f: 0.0,
                class: FeedClass::Cut,
            };
        }
        assert_eq!(sim_codes(vec![slow]), vec!["invalid_ir"]);
        // Without joints every hint is an error.
        let mut items = head();
        items.push(hinted("A", 90.0));
        let errs = validate(&program(items, AxisMode::Simultaneous), sim_start()).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(
            errs[0].message.contains("not a rotary joint"),
            "{}",
            errs[0].message
        );
    }

    fn y(x: f64, y: f64, z: f64) -> Pose {
        Pose::new(Vec3::new(x, y, z), UnitVec3::Y)
    }

    fn hint(deg: f64) -> Vec<JointHint> {
        vec![JointHint {
            joint: "A".into(),
            deg,
        }]
    }

    fn reorient(axis: UnitVec3, deg: f64, to: Vec3) -> Item {
        Item::Reorient {
            axis,
            hint: hint(deg),
            to,
        }
    }

    fn arc(center: Vec3, normal: UnitVec3, to: Pose) -> Item {
        Item::Move(Move {
            kind: MoveKind::Feed {
                f: 500.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Arc {
                center,
                normal,
                ccw: true,
                turns: 0,
            },
            to,
            hint: vec![],
        })
    }

    /// Two faces of a part on a 4th axis about X: +Z, then +Y after A = 90 (architecture
    /// §12.1), and back. Each turn carries the tip round X: (10, 0, 30) to (10, 30, 0) and back.
    fn two_faces() -> Vec<Item> {
        let mut items = head();
        items.extend([
            rapid(at(0.0, 0.0, 30.0)),
            feed(at(0.0, 0.0, 10.0)),
            feed(at(10.0, 0.0, 10.0)),
            rapid(at(10.0, 0.0, 30.0)),
            reorient(UnitVec3::Y, 90.0, Vec3::new(10.0, 30.0, 0.0)),
            rapid(y(10.0, 30.0, 0.0)),
            feed(y(10.0, 10.0, 0.0)),
            arc(Vec3::new(15.0, 10.0, 0.0), UnitVec3::Y, y(20.0, 10.0, 0.0)),
            arc(Vec3::new(15.0, 10.0, 0.0), -UnitVec3::Y, y(10.0, 10.0, 0.0)),
            Item::Move(Move {
                kind: MoveKind::Rapid,
                shape: Shape::Line,
                to: y(10.0, 30.0, 0.0),
                hint: hint(90.0),
            }),
            reorient(UnitVec3::Z, 360.0, Vec3::new(10.0, 0.0, 30.0)),
            rapid(at(0.0, 0.0, 30.0)),
        ]);
        items
    }

    fn indexed_codes(items: Vec<Item>) -> Vec<&'static str> {
        validate_with_joints(
            &program(items, AxisMode::Indexed),
            at(0.0, 0.0, 30.0),
            &["A"],
        )
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.code)
        .collect()
    }

    #[test]
    fn an_indexed_block_turns_its_axis_only_by_reorientation() {
        assert_eq!(indexed_codes(two_faces()), Vec::<&str>::new());
        // The axis changing on a move.
        let mut items = two_faces();
        items[13] = rapid(y(0.0, 30.0, 0.0));
        assert_eq!(indexed_codes(items), vec!["invalid_ir"]);
        // An arc whose normal is not along the current axis.
        let mut items = two_faces();
        items[9] = arc(Vec3::new(15.0, 10.0, 0.0), UnitVec3::Z, y(20.0, 10.0, 0.0));
        assert_eq!(indexed_codes(items), vec!["invalid_ir"]);
        // An arc straight after a reorientation starts at its `to`: the half circle from
        // (10, 30, 0) about (15, 30, 0) is continuous, one about (16, 30, 0) is not.
        let mut items = two_faces();
        items[7] = arc(Vec3::new(15.0, 30.0, 0.0), UnitVec3::Y, y(20.0, 30.0, 0.0));
        items[8] = feed(y(20.0, 10.0, 0.0));
        assert_eq!(indexed_codes(items.clone()), Vec::<&str>::new());
        items[7] = arc(Vec3::new(16.0, 30.0, 0.0), UnitVec3::Y, y(22.0, 30.0, 0.0));
        items[8] = feed(y(22.0, 10.0, 0.0));
        assert_eq!(indexed_codes(items), vec!["invalid_ir"]);
        // A position after the turn that is not finite.
        let mut items = two_faces();
        items[6] = reorient(UnitVec3::Y, 90.0, Vec3::new(10.0, f64::NAN, 0.0));
        assert_eq!(indexed_codes(items), vec!["invalid_ir"]);
        // The axis carries across blocks: a second Indexed block starts at +Y.
        let mut p = program(two_faces()[..8].to_vec(), AxisMode::Indexed);
        p.blocks.push(Block {
            source: p.blocks[0].source.clone(),
            axis_mode: AxisMode::Indexed,
            items: vec![feed(y(15.0, 10.0, 0.0))],
        });
        assert_eq!(validate_with_joints(&p, at(0.0, 0.0, 30.0), &["A"]), Ok(()));
        p.blocks[1].items = vec![feed(at(15.0, 10.0, 0.0))];
        assert!(validate_with_joints(&p, at(0.0, 0.0, 30.0), &["A"]).is_err());
    }

    #[test]
    fn hints_name_known_rotary_joints() {
        let messages = |items: Vec<Item>, joints: &[&str]| -> Vec<String> {
            validate_with_joints(
                &program(items, AxisMode::Indexed),
                at(0.0, 0.0, 30.0),
                joints,
            )
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| {
                assert_eq!(e.code, code::INVALID_IR);
                e.message
            })
            .collect()
        };
        // Without the machine's joints every hint is unknown: reorientation and move.
        let m = messages(two_faces(), &[]);
        assert_eq!(m.len(), 3, "{m:?}");
        assert!(m.iter().all(|m| m.contains("not a rotary joint")), "{m:?}");
        assert_eq!(
            codes(&program(two_faces(), AxisMode::Indexed)),
            vec!["invalid_ir"; 3]
        );
        assert_eq!(messages(two_faces(), &["B"]).len(), 3);
        let mut items = two_faces();
        items[6] = reorient(UnitVec3::Y, f64::NAN, Vec3::new(10.0, 30.0, 0.0));
        assert_eq!(
            messages(items, &["A"]),
            vec!["hint NaN for joint A is not finite".to_owned()]
        );
    }

    #[test]
    fn a_program_moves_between_frames() {
        // The operation frame of A = 90 about X through (0, 10, -5), and back.
        let by = Iso3::rotation_about(UnitVec3::X, Vec3::new(0.0, 10.0, -5.0), m::PI / 2.0);
        let mut items = two_faces();
        items.push(Item::Cycle(DrillCycle {
            holes: vec![Vec3::new(1.0, 2.0, 0.0)],
            r_plane: 2.0,
            depth: -5.0,
            peck: None,
            dwell: None,
            retract: CycleRetract::ToR,
        }));
        let p = program(items, AxisMode::Indexed);
        let moved = p.moved(&by, UnitVec3::Z).unwrap();
        // Every pose is mapped: (0, 0, 30) is (0, -10, 35) from the pivot, R_x(90) of that is
        // (0, -35, -10), so (0, -25, -15).
        let Item::Move(first) = &moved.blocks[0].items[2] else {
            panic!("a move");
        };
        assert!((first.to.p - Vec3::new(0.0, -25.0, -15.0)).length() < 1e-12);
        assert!(first.to.axis.approx_eq(-UnitVec3::Y, 1e-12));
        // A reorientation's position after the turn is mapped like any other.
        let Item::Reorient { to, .. } = &moved.blocks[0].items[6] else {
            panic!("a reorientation");
        };
        assert!((*to - by.point(Vec3::new(10.0, 30.0, 0.0))).length() < 1e-12);
        // A cycle's heights along the axis shift by the translation along the mapped axis:
        // the axis +Z maps to -Y, the translation is (0, 10, -5) - (0, 5, 10) = (0, 5, -15), so
        // by -5.
        let Some(Item::Cycle(c)) = moved.blocks[0].items.last() else {
            panic!("a cycle");
        };
        assert!((c.r_plane - (-3.0)).abs() < 1e-12 && (c.depth - (-10.0)).abs() < 1e-12);
        assert!((c.holes[0] - by.point(Vec3::new(1.0, 2.0, 0.0))).length() < 1e-12);
        // The moved program is valid from the moved start, and moving back restores it.
        let start = at(0.0, 0.0, 30.0);
        let moved_start = Pose::new(
            by.point(start.p),
            UnitVec3::new(by.vector(start.axis.get())).unwrap(),
        );
        assert_eq!(validate_with_joints(&moved, moved_start, &["A"]), Ok(()));
        let back = moved.moved(&by.inverse(), -UnitVec3::Y).unwrap();
        assert_eq!(back.blocks.len(), p.blocks.len());
        for (a, b) in back.blocks[0].items.iter().zip(&p.blocks[0].items) {
            match (a, b) {
                (Item::Move(a), Item::Move(b)) => {
                    assert!((a.to.p - b.to.p).length() < 1e-9);
                    assert!(a.to.axis.approx_eq(b.to.axis, 1e-12));
                    assert_eq!(a.hint, b.hint);
                }
                (
                    Item::Reorient {
                        axis: a,
                        hint: ha,
                        to: ta,
                    },
                    Item::Reorient {
                        axis: b,
                        hint: hb,
                        to: tb,
                    },
                ) => {
                    assert!((*ta - *tb).length() < 1e-9);
                    assert!(a.approx_eq(*b, 1e-12));
                    assert_eq!(ha, hb);
                }
                (Item::Cycle(a), Item::Cycle(b)) => {
                    assert!((a.r_plane - b.r_plane).abs() < 1e-9);
                    assert!((a.depth - b.depth).abs() < 1e-9);
                }
                (a, b) => assert_eq!(std::mem::discriminant(a), std::mem::discriminant(b)),
            }
        }
        // The identity changes nothing.
        assert_eq!(p.moved(&Iso3::IDENTITY, UnitVec3::Z).unwrap(), p);
        // A non-finite motion is an error, not a program of NaNs.
        let nan = Iso3::translation(Vec3::new(f64::NAN, 0.0, 0.0));
        assert_eq!(
            p.moved(&nan, UnitVec3::Z).unwrap_err().code,
            code::INVALID_IR
        );
    }

    #[test]
    fn bad_numbers_and_arcs_are_invalid() {
        let bad = |m: Item| {
            let mut items = head();
            items.push(m);
            codes(&program(items, AxisMode::Fixed))
        };
        assert_eq!(bad(feed(at(f64::NAN, 0.0, 0.0))), vec!["invalid_ir"]);
        assert_eq!(
            bad(Item::Move(Move {
                kind: MoveKind::Feed {
                    f: 0.0,
                    class: FeedClass::Cut
                },
                shape: Shape::Line,
                to: at(1.0, 0.0, 0.0),
                hint: vec![]
            })),
            vec!["invalid_ir"]
        );
        let arc = |center: Vec3, normal: UnitVec3, to: Pose| {
            Item::Move(Move {
                kind: MoveKind::Feed {
                    f: 500.0,
                    class: FeedClass::Cut,
                },
                shape: Shape::Arc {
                    center,
                    normal,
                    ccw: true,
                    turns: 0,
                },
                to,
                hint: vec![],
            })
        };
        // Start radius 5 (from (0,0,30) to centre (5,0,0) in the XY plane), end radius 6.
        assert_eq!(
            bad(arc(
                Vec3::new(5.0, 0.0, 0.0),
                UnitVec3::Z,
                at(11.0, 0.0, 0.0)
            )),
            vec!["invalid_ir"]
        );
        assert_eq!(
            bad(arc(
                Vec3::new(5.0, 0.0, 0.0),
                UnitVec3::X,
                at(10.0, 0.0, 0.0)
            )),
            vec!["invalid_ir"]
        );
        assert_eq!(
            bad(arc(
                Vec3::new(0.0, 0.0, 0.0),
                UnitVec3::Z,
                at(0.0, 0.0, 0.0)
            )),
            vec!["invalid_ir"]
        );
        let cycle = |depth: f64, peck: Option<f64>| {
            Item::Cycle(DrillCycle {
                holes: vec![Vec3::new(1.0, 1.0, 0.0)],
                r_plane: 2.0,
                depth,
                peck,
                dwell: None,
                retract: CycleRetract::ToR,
            })
        };
        assert_eq!(bad(cycle(-5.0, Some(1.0))), Vec::<&str>::new());
        assert_eq!(bad(cycle(3.0, None)), vec!["invalid_ir"]);
        assert_eq!(bad(cycle(-5.0, Some(0.0))), vec!["invalid_ir"]);
        assert_eq!(bad(Item::Dwell { seconds: -1.0 }), vec!["invalid_ir"]);
    }

    #[test]
    fn errors_name_block_item_and_operation() {
        let mut items = head();
        items.push(feed(at(f64::INFINITY, 0.0, 0.0)));
        let e = validate(&program(items, AxisMode::Fixed), at(0.0, 0.0, 30.0)).unwrap_err();
        assert_eq!((e[0].block, e[0].item, e[0].op_id.as_str()), (0, 2, "op-1"));
        assert!(
            e[0].to_string()
                .starts_with("invalid_ir in operation op-1 (block 0, item 2)")
        );
    }

    fn laser(mode: LaserMode) -> Item {
        Item::Laser {
            tool: "diode".into(),
            mode,
        }
    }

    fn beam(p: Pose, power: f64) -> Item {
        Item::Move(Move {
            kind: MoveKind::Beam { f: 1500.0, power },
            shape: Shape::Line,
            to: p,
            hint: vec![],
        })
    }

    fn rapid(p: Pose) -> Item {
        Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Line,
            to: p,
            hint: vec![],
        })
    }

    fn messages(items: Vec<Item>) -> Vec<String> {
        validate(&program(items, AxisMode::Fixed), at(0.0, 0.0, 30.0))
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| {
                assert_eq!(e.code, code::INVALID_IR, "{e}");
                e.message
            })
            .collect()
    }

    #[test]
    fn a_laser_program_is_valid_without_tool_change_or_spindle() {
        for mode in [LaserMode::Dynamic, LaserMode::Constant] {
            let items = vec![
                laser(mode),
                rapid(at(0.0, 0.0, 0.0)),
                beam(at(-2.0, 0.0, 0.0), 0.0), // overscan, the beam off
                beam(at(10.0, 0.0, 0.0), 0.6),
                beam(at(10.0, 5.0, 0.0), 1.0),
                Item::Move(Move {
                    kind: MoveKind::Beam {
                        f: 800.0,
                        power: 0.25,
                    },
                    shape: Shape::Arc {
                        center: Vec3::new(10.0, 0.0, 0.0),
                        normal: UnitVec3::Z,
                        ccw: false,
                        turns: 0,
                    },
                    to: at(15.0, 0.0, 0.0),
                    hint: vec![],
                }),
                laser(LaserMode::Off),
                rapid(at(0.0, 0.0, 30.0)),
            ];
            assert_eq!(messages(items), Vec::<String>::new(), "{mode:?}");
        }
    }

    #[test]
    fn beam_moves_need_an_armed_laser_and_a_power_from_0_to_1() {
        // Not armed: after a spindle start, before the laser item, after disarming.
        let mut items = head();
        items.push(beam(at(1.0, 0.0, 0.0), 0.5));
        assert_eq!(messages(items), ["a beam move before the laser is armed"]);
        assert_eq!(
            messages(vec![beam(at(1.0, 0.0, 0.0), 0.5)]),
            ["a beam move before the laser is armed"]
        );
        assert_eq!(
            messages(vec![
                laser(LaserMode::Dynamic),
                laser(LaserMode::Off),
                beam(at(1.0, 0.0, 0.0), 0.5),
            ]),
            ["a beam move before the laser is armed"]
        );
        // A disarmed laser may travel, but not feed: a feed move of a laser says its power.
        assert_eq!(
            messages(vec![laser(LaserMode::Off), rapid(at(1.0, 0.0, 0.0))]),
            Vec::<String>::new()
        );
        assert_eq!(
            messages(vec![laser(LaserMode::Off), feed(at(1.0, 0.0, 0.0))]),
            ["a laser's feed move has to say its power (a beam move)"]
        );
        for power in [-0.01, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let m = messages(vec![
                laser(LaserMode::Dynamic),
                beam(at(1.0, 0.0, 0.0), power),
                laser(LaserMode::Off),
            ]);
            assert_eq!(m.len(), 1, "{power}: {m:?}");
            assert!(m[0].contains("fraction of full power from 0 to 1"), "{m:?}");
        }
        for f in [0.0, -100.0, f64::NAN, f64::INFINITY] {
            let m = messages(vec![
                laser(LaserMode::Dynamic),
                Item::Move(Move {
                    kind: MoveKind::Beam { f, power: 0.5 },
                    shape: Shape::Line,
                    to: at(1.0, 0.0, 0.0),
                    hint: vec![],
                }),
                laser(LaserMode::Off),
            ]);
            assert_eq!(m, [format!("feed {f} must be above 0")]);
        }
    }

    #[test]
    fn a_laser_and_a_spindle_never_mix() {
        // A plain feed move under an armed laser would burn at an unknown power.
        assert_eq!(
            messages(vec![
                laser(LaserMode::Dynamic),
                feed(at(1.0, 0.0, 0.0)),
                laser(LaserMode::Off),
            ]),
            ["a laser's feed move has to say its power (a beam move)"]
        );
        let mut items = head();
        items.push(laser(LaserMode::Dynamic));
        items.push(laser(LaserMode::Off));
        assert_eq!(messages(items), ["a laser item while the spindle runs"; 2]);
        assert_eq!(
            messages(vec![
                laser(LaserMode::Constant),
                Item::Spindle {
                    rpm: 10000.0,
                    dir: SpindleDir::Cw,
                },
                laser(LaserMode::Off),
            ]),
            [
                "spindle started with a laser in the cutter's place",
                "a laser item while the spindle runs",
            ]
        );
        assert_eq!(
            messages(vec![
                laser(LaserMode::Dynamic),
                Item::ToolChange {
                    tool: "flat6".into(),
                    number: 1,
                },
                laser(LaserMode::Off),
            ]),
            ["tool change under an armed laser"]
        );
        assert_eq!(
            messages(vec![
                laser(LaserMode::Dynamic),
                Item::Cycle(DrillCycle {
                    holes: vec![Vec3::new(1.0, 1.0, 0.0)],
                    r_plane: 2.0,
                    depth: -5.0,
                    peck: None,
                    dwell: None,
                    retract: CycleRetract::ToR,
                }),
                laser(LaserMode::Off),
            ]),
            ["a drill cycle with a laser"]
        );
        assert_eq!(
            messages(vec![
                Item::Laser {
                    tool: String::new(),
                    mode: LaserMode::Dynamic,
                },
                laser(LaserMode::Off),
            ]),
            ["laser without a tool id"]
        );
        // Spindle work after the laser is disarmed is spindle work again.
        let mut items = vec![
            laser(LaserMode::Dynamic),
            beam(at(1.0, 0.0, 0.0), 0.5),
            laser(LaserMode::Off),
        ];
        items.extend(head());
        items.push(feed(at(2.0, 0.0, 0.0)));
        assert_eq!(messages(items), Vec::<String>::new());
    }

    #[test]
    fn a_program_never_ends_with_the_laser_armed() {
        let items = vec![laser(LaserMode::Dynamic), beam(at(1.0, 0.0, 0.0), 0.5)];
        let e = validate(&program(items, AxisMode::Fixed), at(0.0, 0.0, 30.0)).unwrap_err();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].code, e[0].block, e[0].item), (code::INVALID_IR, 0, 1));
        assert_eq!(e[0].message, "the program ends with the laser armed");
        // Armed in one block and disarmed in a later one is one program.
        let mut p = program(
            vec![laser(LaserMode::Dynamic), beam(at(1.0, 0.0, 0.0), 0.5)],
            AxisMode::Fixed,
        );
        let mut second = p.blocks[0].clone();
        second.items = vec![beam(at(2.0, 0.0, 0.0), 0.5), laser(LaserMode::Off)];
        p.blocks.push(second);
        assert_eq!(validate(&p, at(0.0, 0.0, 30.0)), Ok(()));
    }

    #[test]
    fn a_tilted_beam_is_unsupported_not_flattened() {
        let tilted = Pose::new(Vec3::new(1.0, 0.0, 0.0), UnitVec3::X);
        let items = vec![
            laser(LaserMode::Dynamic),
            beam(tilted, 0.5),
            laser(LaserMode::Off),
        ];
        assert_eq!(
            codes(&program(items, AxisMode::Fixed)),
            vec![code::UNSUPPORTED_AXIS_MODE]
        );
    }
}
