//! Machine-neutral toolpath IR (architecture §4).
//!
//! Coordinates are in the setup's workpiece frame, mm. Every position is a `Pose` (tip plus tool
//! axis); the IR never holds joint values, units, dialect words or line numbers. `validate`
//! checks the invariants of §4 and rejects what v1 cannot machine with `unsupported_axis_mode`.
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
                    tool = true;
                    spindle_on = false;
                }
                Item::Spindle { rpm, dir } => {
                    spindle_on = *dir != SpindleDir::Off;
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
                    if !tool || !spindle_on {
                        err(
                            i,
                            code::INVALID_IR,
                            "motion before a tool change and a running spindle".to_owned(),
                        );
                    }
                    for e in check_move(m, from) {
                        err(i, e.0, e.1);
                    }
                    from = m.to;
                }
                Item::Cycle(c) => {
                    if !tool || !spindle_on {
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
    if let MoveKind::Feed { f, .. } = m.kind
        && !(f.is_finite() && f > 0.0)
    {
        e.push((code::INVALID_IR, format!("feed {f} must be above 0")));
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
}
