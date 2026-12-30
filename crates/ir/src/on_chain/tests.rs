use super::*;
use crate::Block;
use crate::FeedClass;
use crate::Move;
use crate::MoveKind;
use crate::OpRef;
use crate::SpindleDir;
use pathcraft_kin::Joint;
use pathcraft_kin::Range;

fn joint(name: &str, dir: UnitVec3, kind: JointKind) -> Joint {
    Joint {
        name: name.into(),
        dir,
        kind,
        max_feed: 5000.0,
        max_accel: 500.0,
    }
}

fn xyz() -> Vec<Joint> {
    let linear = JointKind::Linear {
        limits: Some((-5.0, 5.0)),
    };
    vec![
        joint("X", UnitVec3::X, linear),
        joint("Y", UnitVec3::Y, linear),
        joint("Z", UnitVec3::Z, linear),
    ]
}

/// X, Y, Z (with a small travel, which these checks leave to the envelope) and A along X
/// through the origin.
fn fourth_axis() -> Chain {
    let mut j = xyz();
    j.push(joint(
        "A",
        UnitVec3::X,
        JointKind::Rotary {
            pivot: Vec3::ZERO,
            range: Range::Continuous,
        },
    ));
    Chain::new(j, &["A"], &["X", "Y", "Z"]).unwrap()
}

fn three_axis() -> Chain {
    Chain::new(xyz(), &[], &["X", "Y", "Z"]).unwrap()
}

/// The pose A at `deg` gives the tool standing 20 mm above the X axis at `x` (architecture
/// §12.1: at A +90° the tool axis is workpiece +Y).
fn a(x: f64, deg: f64) -> Pose {
    let r = deg.to_radians();
    let (c, s) = (m::cos(r), m::sin(r));
    Pose::new(
        Vec3::new(x, 20.0 * s, 20.0 * c),
        UnitVec3::new(Vec3::new(0.0, s, c)).unwrap(),
    )
}

fn hint(deg: f64) -> Vec<JointHint> {
    vec![JointHint {
        joint: "A".into(),
        deg,
    }]
}

fn arc(ccw: bool, to: Pose, hint: Vec<JointHint>) -> Item {
    Item::Move(Move {
        kind: MoveKind::Feed {
            f: 500.0,
            class: FeedClass::Cut,
        },
        shape: Shape::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::X,
            ccw,
            turns: 0,
        },
        to,
        hint,
    })
}

fn line(to: Pose, hint: Vec<JointHint>) -> Item {
    Item::Move(Move {
        kind: MoveKind::Feed {
            f: 500.0,
            class: FeedClass::Cut,
        },
        shape: Shape::Line,
        to,
        hint,
    })
}

fn program(moves: Vec<Item>) -> Program {
    let mut items = vec![
        Item::ToolChange {
            tool: "t".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 12000.0,
            dir: SpindleDir::Cw,
        },
    ];
    items.extend(moves);
    Program {
        setup: "s".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "wrap".into(),
                region: None,
            },
            axis_mode: AxisMode::Simultaneous,
            items,
        }],
    }
}

/// The messages of the problems on `chain`, the program starting at A 0.
fn problems(moves: Vec<Item>, chain: &Chain) -> Vec<String> {
    validate_on_chain(&program(moves), a(0.0, 0.0), chain)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.message)
        .collect()
}

fn ok(moves: Vec<Item>) {
    assert_eq!(problems(moves, &fourth_axis()), Vec::<String>::new());
}

fn refused(moves: Vec<Item>, part: &str) {
    let p = problems(moves, &fourth_axis());
    assert!(p.len() == 1 && p[0].contains(part), "{part}: {p:?}");
}

/// A slot wound once and a quarter round the part: as A turns positive the tool axis turns
/// clockwise seen from +X, so the arcs are clockwise.
fn wound() -> Vec<Item> {
    vec![
        arc(false, a(10.0, 90.0), hint(90.0)),
        arc(false, a(20.0, 180.0), hint(180.0)),
        arc(false, a(30.0, 270.0), vec![]),
        arc(false, a(30.0, 450.0), hint(450.0)),
        line(a(40.0, 450.0), vec![]),
    ]
}

#[test]
fn a_wound_path_turns_the_joint_with_the_tool() {
    ok(wound());
    // Unhinted quarter turns take the nearest angle, the arcs' way.
    ok(vec![
        arc(false, a(10.0, 90.0), vec![]),
        arc(true, a(10.0, 0.0), vec![]),
    ]);
    // An arc whose axis lies along its normal turns nothing.
    ok(vec![Item::Move(Move {
        kind: MoveKind::Feed {
            f: 500.0,
            class: FeedClass::Cut,
        },
        shape: Shape::Arc {
            center: Vec3::new(5.0, 0.0, 0.0),
            normal: UnitVec3::Z,
            ccw: true,
            turns: 0,
        },
        to: Pose::new(Vec3::new(10.0, 0.0, 20.0), UnitVec3::Z),
        hint: hint(0.0),
    })]);
    // A whole turn more, hinted.
    let mut turned = arc(false, a(10.0, 90.0), hint(450.0));
    if let Item::Move(Move {
        shape: Shape::Arc { turns, .. },
        ..
    }) = &mut turned
    {
        *turns = 1;
    }
    ok(vec![turned]);
}

#[test]
fn an_arc_hinted_against_its_sweep_is_refused() {
    // Counter-clockwise from A 270 to A 90 turns A by −180°, not +180°.
    let mut moves = wound();
    moves[3] = arc(true, a(30.0, 450.0), hint(450.0));
    refused(
        moves,
        "joint A turns 180.000° from 270.000° to 450.000°, but the arc turns it by -180.000°",
    );
    let mut moves = wound();
    moves[3] = arc(true, a(30.0, 450.0), hint(90.0));
    ok(moves);
    // A quarter turn hinted a whole turn further.
    refused(
        vec![arc(false, a(10.0, 90.0), hint(450.0))],
        "but the arc turns it by 90.000°",
    );
    // Over half a turn the nearest angle goes the other way: the end needs its hint.
    refused(
        vec![arc(false, a(10.0, 270.0), vec![])],
        "a hint at the end",
    );
    ok(vec![arc(false, a(10.0, 270.0), hint(270.0))]);
}

#[test]
fn a_line_turns_the_joint_the_short_way() {
    ok(vec![line(a(5.0, -90.0), hint(-90.0))]);
    ok(vec![line(a(5.0, -90.0), vec![])]);
    // A 270° hint for the line's −90° turn.
    refused(vec![line(a(5.0, -90.0), hint(270.0))], "great circle");
}

#[test]
fn a_nearly_opposite_axis_turns_the_way_its_great_circle_goes() {
    // D143 by analogy: axes within ARC_RADIUS_TOL / ρ of opposite define no great circle, ρ the
    // tip's distance from the joint's axis (20 mm here at both ends).
    let tol = crate::arc_axis_tol(20.0);
    let short_of_opposite = |eps: f64| {
        let q = m::PI - eps;
        let to = Pose::new(
            Vec3::new(0.0, 20.0 * m::sin(q), 20.0 * m::cos(q)),
            UnitVec3::new(Vec3::new(0.0, m::sin(q), m::cos(q))).unwrap(),
        );
        (q, to)
    };
    for k in [0.0, 0.5] {
        let (q, to) = short_of_opposite(k * tol);
        refused(
            vec![line(to, hint(q.to_degrees()))],
            "opposite the start axis",
        );
        refused(vec![line(to, vec![])], "opposite the start axis");
    }
    // Just past the angle the great circle passes +Y, so A turns +180° less a little, and a
    // hint the other way round is refused.
    let (q, to) = short_of_opposite(1.01 * tol);
    ok(vec![line(to, hint(q.to_degrees()))]);
    ok(vec![line(to, vec![])]);
    refused(
        vec![line(to, hint((q - 2.0 * m::PI).to_degrees()))],
        "great circle",
    );
}

#[test]
fn unreachable_poses_and_foreign_arcs_are_refused() {
    // An arc about Y turns the axis through ±X, which A about X never reaches, though both
    // ends (A 0 and A 180) are reachable.
    let half = Pose::new(Vec3::new(0.0, 0.0, -20.0), -UnitVec3::Z);
    let about_y = Item::Move(Move {
        kind: MoveKind::Feed {
            f: 500.0,
            class: FeedClass::Cut,
        },
        shape: Shape::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::Y,
            ccw: true,
            turns: 0,
        },
        to: half,
        hint: hint(180.0),
    });
    refused(vec![about_y], "not the direction");
    // A pose without a hint is reachable or refused.
    let x = Pose::new(Vec3::new(20.0, 0.0, 0.0), UnitVec3::X);
    refused(vec![line(x, vec![])], "cannot reach");
    // A turning axis on a machine without a rotary joint.
    let p = problems(vec![line(a(5.0, 30.0), vec![])], &three_axis());
    assert!(p.len() == 1 && p[0].contains("cannot reach"), "{p:?}");
}

#[test]
fn bad_hints_are_reported_once() {
    for (h, part) in [
        (hint(45.0), "do not reach the pose"),
        (hint(f64::NAN), "not finite"),
        (
            vec![
                JointHint {
                    joint: "A".into(),
                    deg: 90.0,
                },
                JointHint {
                    joint: "A".into(),
                    deg: 450.0,
                },
            ],
            "two hints",
        ),
        (
            vec![JointHint {
                joint: "X".into(),
                deg: 90.0,
            }],
            "not a rotary joint",
        ),
    ] {
        refused(vec![arc(false, a(10.0, 90.0), h)], part);
    }
}

#[test]
fn fixed_and_indexed_blocks_are_unchanged() {
    let mut p = program(vec![line(
        Pose::new(Vec3::new(10.0, 0.0, 20.0), UnitVec3::Z),
        vec![],
    )]);
    p.blocks[0].axis_mode = AxisMode::Fixed;
    assert_eq!(validate_on_chain(&p, a(0.0, 0.0), &fourth_axis()), Ok(()));
    assert_eq!(validate_on_chain(&p, a(0.0, 0.0), &three_axis()), Ok(()));
}

/// `v` turned by `angle` towards a direction across it.
fn tilted(v: Vec3, angle: f64) -> UnitVec3 {
    let across = UnitVec3::new(v.cross(Vec3::new(0.3, -0.5, 0.8)))
        .unwrap()
        .get();
    UnitVec3::new(v * m::cos(angle) + across * m::sin(angle)).unwrap()
}

/// D143: on an arc of radius `r`, the normal is along the joint's direction, and the tool axis
/// along the normal, within `ARC_RADIUS_TOL / r`, and not past it.
#[test]
fn an_arcs_directions_are_compared_at_its_angular_tolerance() {
    let d = UnitVec3::X;
    for r in [0.01, 1.0, 20.0] {
        let tol = crate::arc_axis_tol(r);
        let arc = |normal: UnitVec3, axis: UnitVec3| {
            let from = Pose::new(Vec3::new(700.0, 0.0, r), axis);
            let to = Pose::new(Vec3::new(700.0, r, 0.0), axis);
            let path = Path::Arc {
                center: Vec3::new(700.0, 0.0, 0.0),
                normal,
                ccw: false,
                turns: 0,
            };
            expected_turn(from, to, d, Vec3::ZERO, path)
        };
        // The normal off the joint's direction.
        for k in [0.5, -0.5] {
            let (turn, _) = arc(tilted(d.get(), k * tol), UnitVec3::Z).unwrap().unwrap();
            // Clockwise about +X from +Z to +Y: A turns a quarter turn positive.
            assert!((turn - m::PI / 2.0).abs() < tol, "r = {r}: {turn}");
        }
        let past = arc(tilted(d.get(), 1.01 * tol), UnitVec3::Z).unwrap_err();
        assert!(past.contains("not the direction"), "r = {r}: {past}");
        // The tool axis along the normal: no joint turns, also for an arc about another line.
        let normal = UnitVec3::Y;
        let along = arc(normal, tilted(normal.get(), 0.5 * tol))
            .unwrap()
            .unwrap();
        assert_eq!(along.0, 0.0);
        let off = arc(normal, tilted(normal.get(), 1.01 * tol)).unwrap_err();
        assert!(off.contains("not the direction"), "r = {r}: {off}");
    }
}

/// D143 by analogy on a straight move: at each end the tool axis is along the joint's direction
/// within `ARC_RADIUS_TOL / ρ`, ρ the tip's distance from the joint's axis line; a tip on that
/// line is an error on a line whose tool axis changes.
#[test]
fn a_lines_axis_along_the_joint_is_compared_at_the_tips_distance() {
    let d = UnitVec3::X;
    let pivot = Vec3::new(0.0, 3.0, -2.0);
    for rho in [0.01, 1.0, 20.0] {
        let tol = crate::arc_axis_tol(rho);
        let tip = pivot + Vec3::new(400.0, 0.0, rho);
        let line = |axis: UnitVec3| {
            let from = Pose::new(tip, axis);
            let to = Pose::new(tip + Vec3::new(5.0, 0.0, 0.0), UnitVec3::Z);
            expected_turn(from, to, d, pivot, Path::Line)
        };
        assert_eq!(line(tilted(d.get(), 0.5 * tol)), Ok(None), "ρ = {rho}");
        assert!(
            line(tilted(d.get(), 1.01 * tol)).unwrap().is_some(),
            "ρ = {rho}"
        );
    }
    // The tip on the joint's axis, within ARC_RADIUS_TOL of it, at either end of a line that
    // turns the tool axis.
    let on = pivot + Vec3::new(10.0, 0.0, 0.5e-6);
    let off = Pose::new(on + Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let turned = UnitVec3::new(Vec3::new(0.0, 0.6, 0.8)).unwrap();
    for (from, to) in [(Pose::new(on, turned), off), (off, Pose::new(on, turned))] {
        let e = expected_turn(from, to, d, pivot, Path::Line).unwrap_err();
        assert!(e.contains("lies on the rotary joint's axis"), "{e}");
    }
    // In a program: a move to the axis of the part that turns the tool on its way.
    refused(
        vec![line(Pose::new(Vec3::new(5.0, 0.0, 0.0), turned), vec![])],
        "lies on the rotary joint's axis",
    );
}

/// The poses of a tool at A = `deg` with its tip at the height `z` along its own axis over the
/// X axis at `x`: `z < 0` is beyond the joint's axis, `z = 0` on it.
fn height(x: f64, z: f64, deg: f64) -> Pose {
    let axis = a(x, deg).axis;
    Pose::new(Vec3::new(x, 0.0, 0.0) + axis.get() * z, axis)
}

/// A line that keeps its tool axis turns no joint, so its tip may pass through the joint's
/// axis, end on it, run along it and leave it (M7.24, architecture §12.1 "No singularity at
/// the joint's axis"): at A = 0 and at an angle off the coordinate axes.
#[test]
fn a_line_that_keeps_its_tool_axis_may_cross_and_touch_the_joints_axis() {
    for deg in [0.0, 30.0, -135.0] {
        let mut moves = Vec::new();
        if deg != 0.0 {
            moves.push(arc(deg < 0.0, a(0.0, deg), vec![]));
        }
        moves.extend([
            // Through the axis: both ends 8 mm from it, on opposite sides.
            line(height(5.0, 8.0, deg), vec![]),
            line(height(5.0, -8.0, deg), vec![]),
            // Onto it, along it, across it off the tool's line, and back onto it.
            line(height(5.0, 0.0, deg), vec![]),
            line(height(9.0, 0.0, deg), vec![]),
            line(
                Pose::new(Vec3::new(9.0, 3.0, -4.0), height(0.0, 0.0, deg).axis),
                vec![],
            ),
            line(height(9.0, 0.0, deg), vec![]),
            // A move of no length on the axis.
            line(height(9.0, 0.0, deg), vec![]),
            line(height(9.0, 20.0, deg), vec![]),
        ]);
        ok(moves);
    }
    // The tip within ARC_RADIUS_TOL of the axis counts as on it.
    let d = UnitVec3::X;
    let near = Pose::new(Vec3::new(5.0, 0.5e-6, -0.5e-6), UnitVec3::Z);
    for (from, to) in [
        (near, height(5.0, -8.0, 0.0)),
        (height(5.0, 8.0, 0.0), near),
    ] {
        let turn = expected_turn(from, to, d, Vec3::ZERO, Path::Line).unwrap();
        assert_eq!(turn.map(|t| t.0), Some(0.0));
    }
    // The joint still turns by less than half a turn there: a hint that winds it once round
    // with the tip on the axis is refused as anywhere else.
    refused(
        vec![
            line(height(5.0, 0.0, 0.0), vec![]),
            line(height(9.0, 0.0, 0.0), hint(360.0)),
        ],
        "great circle",
    );
    // A tip that is not a number is no pose, standing still or not.
    let nan = Pose::new(Vec3::new(5.0, f64::NAN, 0.0), UnitVec3::Z);
    let e = expected_turn(nan, height(5.0, 8.0, 0.0), d, Vec3::ZERO, Path::Line).unwrap_err();
    assert!(e.contains("lies on the rotary joint's axis"), "{e}");
}

/// On a joint along the tool axis (a table turning about Z under a Z spindle) the angle is free
/// wherever the tip is, on the joint's axis too: a still line there may carry any hint.
#[test]
fn an_axis_along_the_joint_stays_free_on_the_joints_axis() {
    let d = UnitVec3::Z;
    let on = |z: f64| Pose::new(Vec3::new(0.0, 0.0, z), UnitVec3::Z);
    assert_eq!(
        expected_turn(on(5.0), on(1.0), d, Vec3::ZERO, Path::Line),
        Ok(None)
    );
    let beside = Pose::new(Vec3::new(4.0, 0.0, 1.0), UnitVec3::Z);
    assert_eq!(
        expected_turn(on(5.0), beside, d, Vec3::ZERO, Path::Line),
        Ok(None)
    );
}

/// Two axes near opposite on a line whose ends lie 1 mm and 20 mm from the joint's axis are
/// compared at the angle of the nearer end, the larger one.
#[test]
fn opposite_axes_are_compared_at_the_nearer_ends_distance() {
    let d = UnitVec3::X;
    let tol = crate::arc_axis_tol(1.0);
    let pair = |eps: f64| {
        let q = m::PI - eps;
        let from = Pose::new(Vec3::new(0.0, 0.0, 1.0), UnitVec3::Z);
        let to = Pose::new(
            Vec3::new(3.0, 20.0 * m::sin(q), 20.0 * m::cos(q)),
            UnitVec3::new(Vec3::new(0.0, m::sin(q), m::cos(q))).unwrap(),
        );
        expected_turn(from, to, d, Vec3::ZERO, Path::Line)
    };
    let e = pair(0.5 * tol).unwrap_err();
    assert!(e.contains("is opposite") && e.contains("tip 1 mm"), "{e}");
    assert!(pair(1.01 * tol).unwrap().is_some());
}
