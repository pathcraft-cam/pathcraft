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
    // 1e-10 rad short of opposite: the great circle passes +Y, so A turns +180° less a little.
    let eps = 1e-10;
    let q = m::PI - eps;
    let to = Pose::new(
        Vec3::new(0.0, 20.0 * m::sin(q), 20.0 * m::cos(q)),
        UnitVec3::new(Vec3::new(0.0, m::sin(q), m::cos(q))).unwrap(),
    );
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
