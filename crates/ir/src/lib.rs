//! Machine-neutral toolpath IR (architecture §4).
//!
//! Coordinates are in the setup's workpiece frame, mm. Every position is a `Pose` (tip plus tool
//! axis); the IR never holds joint values, units, dialect words or line numbers. `validate`
//! checks the invariants of §4 and rejects what v1 cannot machine with `unsupported_axis_mode`.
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

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use std::fmt;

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
    /// Indexed rotation; starts and ends on the clearance surface.
    Reorient {
        axis: UnitVec3,
        hint: Vec<JointHint>,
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
const AXIS_TOL: f64 = 1e-12;

/// Checks the invariants of architecture §4. `start` is the setup's start pose on its clearance
/// surface. Returns every problem found.
pub fn validate(program: &Program, start: Pose) -> Result<(), Vec<IrError>> {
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
        // v1 machines in 3 axes: a fixed +Z axis, nothing else (architecture §12).
        if block.axis_mode != AxisMode::Fixed {
            err(
                0,
                code::UNSUPPORTED_AXIS_MODE,
                format!(
                    "axis mode {:?} is not implemented yet (roadmap M6, M7)",
                    block.axis_mode
                ),
            );
        }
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
                Item::Reorient { .. } => err(
                    i,
                    code::UNSUPPORTED_AXIS_MODE,
                    "reorientation is not implemented yet (roadmap M6)".to_owned(),
                ),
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
                    for e in check_move(m, from) {
                        err(i, e.0, e.1);
                    }
                    from = m.to;
                }
                Item::Cycle(c) => {
                    if laser_head {
                        err(
                            i,
                            code::INVALID_IR,
                            "a drill cycle with a laser".to_owned(),
                        );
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
            "joint hints need rotary axes (roadmap M6)".to_owned(),
        ));
    }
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
        let n = normal.get();
        let flat = |v: Vec3| v - n * v.dot(n);
        let r0 = flat(from.p - center).length();
        let r1 = flat(m.to.p - center).length();
        if r0 <= ARC_RADIUS_TOL {
            e.push((code::INVALID_IR, "arc of zero radius".to_owned()));
        } else if (r0 - r1).abs() > ARC_RADIUS_TOL {
            e.push((
                code::INVALID_IR,
                format!("arc radius {r0} at the start but {r1} at the end"),
            ));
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn multi_axis_content_is_unsupported() {
        assert_eq!(
            codes(&program(head(), AxisMode::Indexed)),
            vec!["unsupported_axis_mode"]
        );
        assert_eq!(
            codes(&program(head(), AxisMode::Simultaneous)),
            vec!["unsupported_axis_mode"]
        );
        let mut items = head();
        items.push(Item::Reorient {
            axis: UnitVec3::X,
            hint: vec![],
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
