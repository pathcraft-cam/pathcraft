//! The toolpath preview of the 3D view (architecture §9.1, `view.scene`): a program as one
//! chain of straight segments, each with its move class, in the workpiece frame.
//!
//! Source: the IR's motion semantics (architecture §4): lines move the tip straight; an arc
//! sweeps about `center` in the plane normal to `normal` (counter-clockwise about it when
//! `ccw`), a start and end that coincide in that plane are a full turn, `turns` adds full turns,
//! and the travel along `normal` is spread evenly over the sweep (a helix). Arcs become chords
//! whose sagitta `r (1 − cos(θ/2))` stays within the tolerance (chord geometry, any geometry
//! text). A drill cycle is drawn as RS274NGC describes G81 (NIST RS274NGC v3, §3.5.16 and
//! §3.5.20, G98/G99): to the hole at the start height, down to the retract plane, feed to the
//! bottom, back to the retract plane or the start height; pecks and dwells change only the
//! timing, not the path, and are not drawn.
//!
//! The preview is for looking at; the oracle checks the posted program, never this (§9.1:
//! playback runs from the oracle's stock model, not from the preview).

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::CycleRetract;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use schemars::JsonSchema;
use serde::Serialize;

/// The most segments `view.scene` sends (16 M; about 400 MB of base64).
pub const MAX_SEGMENTS: usize = 16_000_000;

/// Set in a segment's class byte when the segment is a chord of an arc or helix.
pub const ARC_FLAG: u8 = 0x10;

/// What a segment is, for its colour. The IR's move kinds and feed classes (architecture §4),
/// plus the drill cycle's feed and an indexed reorientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MoveClass {
    Rapid,
    Cut,
    Plunge,
    Ramp,
    LeadIn,
    LeadOut,
    Link,
    /// The feed into a hole of a drill cycle.
    Drill,
    /// An indexed rotation of the tool axis (`Item::Reorient`): one segment from the tip before
    /// the turn to its `to`, ending on the new axis. The straight segment stands for the turn
    /// round the rotary axis, which the IR does not name.
    Reorient,
}

impl MoveClass {
    pub const ALL: [MoveClass; 9] = [
        MoveClass::Rapid,
        MoveClass::Cut,
        MoveClass::Plunge,
        MoveClass::Ramp,
        MoveClass::LeadIn,
        MoveClass::LeadOut,
        MoveClass::Link,
        MoveClass::Drill,
        MoveClass::Reorient,
    ];

    /// The id in a segment's class byte (its low four bits).
    pub fn id(self) -> u8 {
        match self {
            MoveClass::Rapid => 0,
            MoveClass::Cut => 1,
            MoveClass::Plunge => 2,
            MoveClass::Ramp => 3,
            MoveClass::LeadIn => 4,
            MoveClass::LeadOut => 5,
            MoveClass::Link => 6,
            MoveClass::Drill => 7,
            MoveClass::Reorient => 8,
        }
    }

    /// The class of a class byte (the arc flag ignored); `None` for an unknown id.
    pub fn from_byte(b: u8) -> Option<MoveClass> {
        let id = b & !ARC_FLAG;
        MoveClass::ALL.into_iter().find(|c| c.id() == id)
    }

    /// The name as it is serialised (`lead_in`, …).
    pub fn name(self) -> &'static str {
        match self {
            MoveClass::Rapid => "rapid",
            MoveClass::Cut => "cut",
            MoveClass::Plunge => "plunge",
            MoveClass::Ramp => "ramp",
            MoveClass::LeadIn => "lead_in",
            MoveClass::LeadOut => "lead_out",
            MoveClass::Link => "link",
            MoveClass::Drill => "drill",
            MoveClass::Reorient => "reorient",
        }
    }

    /// The class of an IR item's motion, as the preview draws it: a move's kind, a drill
    /// cycle's feed, an indexed reorientation; `None` for an item that does not move.
    pub fn of_item(item: &Item) -> Option<MoveClass> {
        match item {
            Item::Move(mv) => Some(MoveClass::of(mv.kind)),
            Item::Cycle(_) => Some(MoveClass::Drill),
            Item::Reorient { .. } => Some(MoveClass::Reorient),
            Item::ToolChange { .. }
            | Item::Laser { .. }
            | Item::Spindle { .. }
            | Item::Coolant { .. }
            | Item::Dwell { .. }
            | Item::Pause { .. }
            | Item::Comment(_) => None,
        }
    }

    fn of(kind: MoveKind) -> MoveClass {
        match kind {
            MoveKind::Rapid => MoveClass::Rapid,
            MoveKind::Feed { class, .. } => match class {
                FeedClass::Cut => MoveClass::Cut,
                FeedClass::Plunge => MoveClass::Plunge,
                FeedClass::Ramp => MoveClass::Ramp,
                FeedClass::LeadIn => MoveClass::LeadIn,
                FeedClass::LeadOut => MoveClass::LeadOut,
                FeedClass::Link => MoveClass::Link,
            },
            // A laser's move: a cut where it burns, a link where its beam is off.
            MoveKind::Beam { power, .. } => {
                if power > 0.0 {
                    MoveClass::Cut
                } else {
                    MoveClass::Link
                }
            }
        }
    }
}

/// The segments of one block (one operation, or one region of it).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Span {
    pub op: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<u32>,
    /// Index of the block's first segment.
    pub first: usize,
    pub count: usize,
}

/// A program as one chain: segment `i` runs from `points[i]` to `points[i + 1]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Segments {
    /// Tip and tool axis in the workpiece frame; one more than there are segments.
    pub points: Vec<Pose>,
    /// One class byte per segment: [`MoveClass::id`], plus [`ARC_FLAG`] for arc chords.
    pub classes: Vec<u8>,
    pub blocks: Vec<Span>,
    /// The segments of each IR item that has any, in program order.
    pub items: Vec<ItemSpan>,
}

/// The segments `first..first + count` came from item `item` of block `block`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemSpan {
    pub block: usize,
    pub item: usize,
    pub first: usize,
    pub count: usize,
}

impl Segments {
    pub fn len(&self) -> usize {
        self.classes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }

    /// Segments and total length per class, in [`MoveClass::ALL`] order.
    pub fn totals(&self) -> Vec<(MoveClass, usize, f64)> {
        let mut t: Vec<(MoveClass, usize, f64)> =
            MoveClass::ALL.iter().map(|&c| (c, 0, 0.0)).collect();
        for (i, &b) in self.classes.iter().enumerate() {
            let (Some(c), Some(a), Some(z)) = (
                MoveClass::from_byte(b),
                self.points.get(i),
                self.points.get(i + 1),
            ) else {
                continue;
            };
            if let Some(e) = t.get_mut(usize::from(c.id())) {
                e.1 += 1;
                e.2 += (z.p - a.p).length();
            }
        }
        t
    }

    /// The tips as little-endian `f32`: x, y, z of the tip, then of the tool axis, per point.
    pub fn points_f32_le(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.points.len().saturating_mul(24));
        for q in &self.points {
            let a = q.axis.get();
            for v in [q.p.x, q.p.y, q.p.z, a.x, a.y, a.z] {
                out.extend_from_slice(&(v as f32).to_le_bytes());
            }
        }
        out
    }
}

/// Why a program cannot be previewed, at its block and item.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewError {
    pub op_id: String,
    pub block: usize,
    pub item: usize,
    pub message: String,
}

struct Builder {
    at: Pose,
    points: Vec<Pose>,
    classes: Vec<u8>,
    limit: usize,
}

impl Builder {
    fn push(&mut self, to: Pose, class: u8) -> Result<(), String> {
        if !to.p.is_finite() || !to.axis.get().is_finite() {
            return Err(format!("a move ends at a non-finite position {}", to.p));
        }
        if self.classes.len() >= self.limit {
            return Err(format!(
                "the preview needs more than {} segments",
                self.limit
            ));
        }
        self.points.push(to);
        self.classes.push(class);
        self.at = to;
        Ok(())
    }

    /// The chords of an arc from the current point, within `tol` of it.
    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        to: Pose,
        center: Vec3,
        normal: UnitVec3,
        ccw: bool,
        turns: u32,
        tol: f64,
        class: u8,
    ) -> Result<(), String> {
        let from = self.at;
        let n = normal.get();
        let flat = |v: Vec3| v - n * v.dot(n);
        let u0 = flat(from.p - center);
        let r = u0.length();
        if r.is_nan() || r <= 1e-9 || !center.is_finite() {
            return Err(format!("an arc about {center} has no radius"));
        }
        let u = u0 * (1.0 / r);
        let v = n.cross(u);
        let e = flat(to.p - center);
        let full = (e - u0).length() <= 1e-9;
        let tau = 2.0 * m::PI;
        let a1 = m::atan2(e.dot(v), e.dot(u));
        let signed = if ccw { a1 } else { -a1 };
        let sweep = if full {
            tau
        } else {
            signed.rem_euclid(tau).min(tau)
        } + f64::from(turns) * tau;
        // The largest chord angle whose sagitta stays within tol.
        let step = if tol >= r {
            m::PI / 2.0
        } else {
            (2.0 * m::acos(1.0 - tol / r)).min(m::PI / 2.0)
        };
        let pieces = (sweep / step).ceil().max(1.0);
        let room = self.limit.saturating_sub(self.classes.len());
        if pieces.is_nan() || pieces > room as f64 {
            return Err(format!(
                "an arc of radius {r} mm needs {pieces} chords; the preview allows {} segments",
                self.limit
            ));
        }
        let pieces = pieces as usize;
        let c = center - n * (center - from.p).dot(n);
        let rise = (to.p - from.p).dot(n);
        // The tool axis turns with the tip about the arc's line (a Simultaneous block's arc,
        // `pathcraft_ir::arc_turned_axis`); along the normal, as in the other modes, it stays.
        for k in 1..pieces {
            let t = k as f64 / pieces as f64;
            let a = if ccw { sweep * t } else { -sweep * t };
            let p = c + u * (r * m::cos(a)) + v * (r * m::sin(a)) + n * (rise * t);
            let axis = pathcraft_ir::arc_turned_axis(from, p, center, normal).unwrap_or(to.axis);
            self.push(Pose::new(p, axis), class)?;
        }
        self.push(to, class)
    }

    /// One hole of a drill cycle about `axis` (G81 with G98/G99).
    fn hole(
        &mut self,
        hole: Vec3,
        r_plane: f64,
        depth: f64,
        initial: f64,
        retract: CycleRetract,
    ) -> Result<(), String> {
        let axis = self.at.axis;
        let a = axis.get();
        let at = |h: f64| Pose::new(hole - a * hole.dot(a) + a * h, axis);
        let rapid = MoveClass::Rapid.id();
        self.push(at(initial), rapid)?;
        self.push(at(r_plane), rapid)?;
        self.push(at(depth), MoveClass::Drill.id())?;
        match retract {
            CycleRetract::ToR => self.push(at(r_plane), rapid),
            CycleRetract::ToInitial => self.push(at(initial), rapid),
        }
    }
}

/// The program as segments, starting at `start` (the setup's start pose). Arcs become chords
/// within `tol` mm; more than `limit` segments is an error, never a cut-off preview.
pub fn segments(
    program: &Program,
    start: Pose,
    tol: f64,
    limit: usize,
) -> Result<Segments, PreviewError> {
    let mut b = Builder {
        at: start,
        points: vec![start],
        classes: Vec::new(),
        limit,
    };
    let mut blocks = Vec::with_capacity(program.blocks.len());
    let mut items = Vec::new();
    for (bi, block) in program.blocks.iter().enumerate() {
        let first = b.classes.len();
        for (ii, item) in block.items.iter().enumerate() {
            let at = b.classes.len();
            let fail = |message: String| PreviewError {
                op_id: block.source.op_id.clone(),
                block: bi,
                item: ii,
                message,
            };
            let r = match item {
                Item::Move(mv) => {
                    let class = MoveClass::of(mv.kind).id();
                    match mv.shape {
                        Shape::Line => b.push(mv.to, class),
                        Shape::Arc {
                            center,
                            normal,
                            ccw,
                            turns,
                        } => b.arc(mv.to, center, normal, ccw, turns, tol, class | ARC_FLAG),
                    }
                }
                Item::Reorient { axis, to, .. } => {
                    b.push(Pose::new(*to, *axis), MoveClass::Reorient.id())
                }
                Item::Cycle(c) => {
                    let initial = b.at.p.dot(b.at.axis.get());
                    c.holes
                        .iter()
                        .try_for_each(|&h| b.hole(h, c.r_plane, c.depth, initial, c.retract))
                }
                Item::ToolChange { .. }
                | Item::Laser { .. }
                | Item::Spindle { .. }
                | Item::Coolant { .. }
                | Item::Dwell { .. }
                | Item::Pause { .. }
                | Item::Comment(_) => Ok(()),
            };
            r.map_err(fail)?;
            let count = b.classes.len() - at;
            if count > 0 {
                items.push(ItemSpan {
                    block: bi,
                    item: ii,
                    first: at,
                    count,
                });
            }
        }
        blocks.push(Span {
            op: block.source.op_id.clone(),
            region: block.source.region,
            first,
            count: b.classes.len() - first,
        });
    }
    Ok(Segments {
        points: b.points,
        classes: b.classes,
        blocks,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_ir::AxisMode;
    use pathcraft_ir::Block;
    use pathcraft_ir::DrillCycle;
    use pathcraft_ir::Move;
    use pathcraft_ir::OpRef;

    fn pose(x: f64, y: f64, z: f64) -> Pose {
        Pose::new(Vec3::new(x, y, z), UnitVec3::Z)
    }

    fn mv(kind: MoveKind, shape: Shape, to: Pose) -> Item {
        Item::Move(Move {
            kind,
            shape,
            to,
            hint: vec![],
        })
    }

    fn feed(class: FeedClass) -> MoveKind {
        MoveKind::Feed { f: 500.0, class }
    }

    fn program(items: Vec<Item>) -> Program {
        Program {
            setup: "top".into(),
            blocks: vec![Block {
                source: OpRef {
                    op_id: "op-1".into(),
                    region: None,
                },
                axis_mode: AxisMode::Fixed,
                items,
            }],
        }
    }

    #[test]
    fn lines_keep_their_class_and_the_chain_starts_at_the_start_pose() {
        let p = program(vec![
            Item::ToolChange {
                tool: "t".into(),
                number: 1,
            },
            mv(MoveKind::Rapid, Shape::Line, pose(10.0, 0.0, 5.0)),
            mv(feed(FeedClass::Plunge), Shape::Line, pose(10.0, 0.0, -1.0)),
            mv(feed(FeedClass::Cut), Shape::Line, pose(20.0, 0.0, -1.0)),
            mv(feed(FeedClass::LeadOut), Shape::Line, pose(21.0, 0.0, -1.0)),
        ]);
        let s = segments(&p, pose(0.0, 0.0, 5.0), 0.01, 100).unwrap();
        assert_eq!(s.points.len(), 5);
        assert_eq!(s.points[0], pose(0.0, 0.0, 5.0));
        assert_eq!(s.classes, [0, 2, 1, 5]);
        assert_eq!(
            s.blocks,
            [Span {
                op: "op-1".into(),
                region: None,
                first: 0,
                count: 4
            }]
        );
        // Each move's segment knows its item; the tool change has none.
        let span = |item, first| ItemSpan {
            block: 0,
            item,
            first,
            count: 1,
        };
        assert_eq!(s.items, [span(1, 0), span(2, 1), span(3, 2), span(4, 3)]);
        let t = s.totals();
        assert_eq!(t[0], (MoveClass::Rapid, 1, 10.0));
        assert_eq!(t[1], (MoveClass::Cut, 1, 10.0));
        assert_eq!(t[2], (MoveClass::Plunge, 1, 6.0));
        assert_eq!(s.points_f32_le().len(), 5 * 24);
    }

    #[test]
    fn arcs_become_chords_within_the_tolerance() {
        // A ccw half circle of radius 10 about (10, 0), then a full helical turn down by 2.
        let n = UnitVec3::Z;
        let p = program(vec![
            mv(
                feed(FeedClass::Cut),
                Shape::Arc {
                    center: Vec3::new(10.0, 0.0, 0.0),
                    normal: n,
                    ccw: true,
                    turns: 0,
                },
                pose(20.0, 0.0, 0.0),
            ),
            mv(
                feed(FeedClass::Ramp),
                Shape::Arc {
                    center: Vec3::new(10.0, 0.0, 0.0),
                    normal: n,
                    ccw: false,
                    turns: 0,
                },
                pose(20.0, 0.0, -2.0),
            ),
        ]);
        let tol = 0.01;
        let s = segments(&p, pose(0.0, 0.0, 0.0), tol, 100_000).unwrap();
        assert!(s.len() > 20, "{}", s.len());
        for (i, w) in s.points.windows(2).enumerate() {
            // Every point on the cylinder of radius 10; every chord midpoint within tol.
            let r = |q: Vec3| ((q.x - 10.0) * (q.x - 10.0) + q.y * q.y).sqrt();
            assert!((r(w[1].p) - 10.0).abs() < 1e-9, "{i}");
            let mid = (w[0].p + w[1].p) * 0.5;
            assert!(10.0 - r(mid) <= tol + 1e-12, "{i}");
        }
        // Counter-clockwise about +Z from (0, 0) the half circle runs through y < 0; the
        // clockwise full turn from (20, 0) starts towards y < 0 as well.
        let half = s.classes.iter().filter(|&&c| c == 1 | ARC_FLAG).count();
        // Every chord of an arc belongs to its item.
        assert_eq!(s.items.len(), 2);
        assert_eq!((s.items[0].first, s.items[0].count), (0, half));
        assert_eq!((s.items[1].first, s.items[1].count), (half, s.len() - half));
        assert!(s.points[half / 2].p.y < -9.0);
        assert!(s.points[half + 1].p.y < 0.0);
        assert_eq!(s.points.last().unwrap().p, Vec3::new(20.0, 0.0, -2.0));
        // The helix descends evenly.
        let full = s.len() - half;
        let z_mid = s.points[half + full / 2].p.z;
        assert!((z_mid + 1.0).abs() < 0.1, "{z_mid}");
    }

    #[test]
    fn a_drill_cycle_is_drawn_hole_by_hole() {
        let p = program(vec![Item::Cycle(DrillCycle {
            holes: vec![Vec3::new(5.0, 5.0, 0.0), Vec3::new(15.0, 5.0, 0.0)],
            r_plane: 1.0,
            depth: -4.0,
            peck: Some(1.0),
            dwell: None,
            retract: CycleRetract::ToR,
        })]);
        let s = segments(&p, pose(0.0, 0.0, 5.0), 0.01, 100).unwrap();
        assert_eq!(s.classes, [0, 0, 7, 0, 0, 0, 7, 0]);
        assert_eq!(s.points[1].p, Vec3::new(5.0, 5.0, 5.0));
        assert_eq!(s.points[3].p, Vec3::new(5.0, 5.0, -4.0));
        assert_eq!(s.points[8].p, Vec3::new(15.0, 5.0, 1.0));
    }

    /// A Simultaneous block's helix about the X axis turns the tool with the tip: every chord
    /// point keeps its tool axis radial, as the arc's end does (M7.3).
    #[test]
    fn an_arc_turns_the_tool_axis_with_the_tip() {
        let down = UnitVec3::new(Vec3::new(0.0, -1.0, 0.0)).unwrap();
        let mut p = program(vec![mv(
            feed(FeedClass::Cut),
            Shape::Arc {
                center: Vec3::ZERO,
                normal: UnitVec3::X,
                ccw: true,
                turns: 0,
            },
            Pose::new(Vec3::new(10.0, -20.0, 0.0), down),
        )]);
        p.blocks[0].axis_mode = AxisMode::Simultaneous;
        let s = segments(&p, pose(0.0, 0.0, 20.0), 0.01, 1000).unwrap();
        assert!(s.points.len() > 10);
        for q in &s.points {
            let radial = Vec3::new(0.0, q.p.y, q.p.z) * (1.0 / 20.0);
            assert!((q.axis.get() - radial).length() < 1e-9, "{q:?}");
        }
    }

    #[test]
    fn a_reorientation_ends_at_its_position_on_the_new_axis() {
        let x = UnitVec3::new(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let p = program(vec![Item::Reorient {
            axis: x,
            hint: vec![],
            to: Vec3::new(5.0, 0.0, 0.0),
        }]);
        let s = segments(&p, pose(0.0, 0.0, 5.0), 0.01, 100).unwrap();
        assert_eq!(s.classes, [MoveClass::Reorient.id()]);
        assert_eq!(s.points[1], Pose::new(Vec3::new(5.0, 0.0, 0.0), x));
    }

    #[test]
    fn limits_and_bad_numbers_are_errors() {
        let lines: Vec<Item> = (0..10)
            .map(|i| mv(MoveKind::Rapid, Shape::Line, pose(f64::from(i), 0.0, 0.0)))
            .collect();
        let e = segments(&program(lines), pose(0.0, 0.0, 0.0), 0.01, 5).unwrap_err();
        assert_eq!((e.block, e.item, e.op_id.as_str()), (0, 5, "op-1"));
        // A helix with four billion turns is refused, not allocated.
        let p = program(vec![mv(
            feed(FeedClass::Cut),
            Shape::Arc {
                center: Vec3::new(1.0, 0.0, 0.0),
                normal: UnitVec3::Z,
                ccw: true,
                turns: u32::MAX,
            },
            pose(2.0, 0.0, 0.0),
        )]);
        assert!(segments(&p, pose(0.0, 0.0, 0.0), 0.01, MAX_SEGMENTS).is_err());
        let nan = program(vec![mv(
            MoveKind::Rapid,
            Shape::Line,
            pose(f64::NAN, 0.0, 0.0),
        )]);
        assert!(segments(&nan, pose(0.0, 0.0, 0.0), 0.01, 10).is_err());
        let degenerate = program(vec![mv(
            feed(FeedClass::Cut),
            Shape::Arc {
                center: Vec3::new(0.0, 0.0, 0.0),
                normal: UnitVec3::Z,
                ccw: true,
                turns: 0,
            },
            pose(1.0, 0.0, 0.0),
        )]);
        assert!(segments(&degenerate, pose(0.0, 0.0, 0.0), 0.01, 10).is_err());
        assert_eq!(MoveClass::from_byte(0x11), Some(MoveClass::Cut));
        assert_eq!(MoveClass::from_byte(0x0f), None);
    }
}
