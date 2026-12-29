use super::*;
use pathcraft_geom::m;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_ir::SpindleDir;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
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

/// X, Y, Z (with `limits`) and A along X through the origin, part side, in `range` (radians).
fn fourth_axis(range: Range, limits: Option<(f64, f64)>) -> KinChain {
    let linear = JointKind::Linear { limits };
    let joints = vec![
        joint("X", UnitVec3::X, linear),
        joint("Y", UnitVec3::Y, linear),
        joint("Z", UnitVec3::Z, linear),
        joint(
            "A",
            UnitVec3::X,
            JointKind::Rotary {
                pivot: Vec3::ZERO,
                range,
            },
        ),
    ];
    KinChain::new(joints, &["A"], &["X", "Y", "Z"]).unwrap()
}

fn machine() -> KinChain {
    fourth_axis(Range::Continuous, None)
}

/// The tip 20 mm from the X axis at `x`, turned by `deg` about +X, the tool axis radial: where
/// A at `deg` puts the tool that stands at Z 20 above the axis (architecture §12.1: at A +90°
/// the tool axis is workpiece +Y).
fn about_x(x: f64, deg: f64) -> Pose {
    let a = deg * m::PI / 180.0;
    let (c, s) = (m::cos(a), m::sin(a));
    Pose::new(
        Vec3::new(x, 20.0 * s, 20.0 * c),
        UnitVec3::new(Vec3::new(0.0, s, c)).unwrap(),
    )
}

fn hinted(pose: Pose, joint: &str, deg: f64) -> PosePoint {
    PosePoint {
        pose,
        hint: vec![JointHint {
            joint: joint.into(),
            deg,
        }],
    }
}

/// An arc about the X axis; counter-clockwise seen from +X turns +Z towards −Y, so the
/// clockwise one turns the tool as A turns positive.
fn about_axis(ccw: bool) -> PoseBend {
    PoseBend::Arc {
        center: Vec3::ZERO,
        normal: UnitVec3::X,
        ccw,
    }
}

/// A slot wound once and a quarter round the part: three quarter-turn helices, a half turn and
/// a straight along the axis, hints carrying the unwrapped angle; every arc clockwise, the way
/// the tool turns as A turns positive.
fn wound() -> PoseChain {
    PoseChain {
        points: vec![
            hinted(about_x(0.0, 0.0), "A", 0.0),
            hinted(about_x(10.0, 90.0), "A", 90.0),
            hinted(about_x(20.0, 180.0), "A", 180.0),
            hinted(about_x(30.0, 270.0), "A", 270.0),
            hinted(about_x(30.0, 450.0), "A", 450.0),
            PosePoint::new(about_x(40.0, 450.0)),
        ],
        bends: vec![
            about_axis(false),
            about_axis(false),
            about_axis(false),
            about_axis(false),
            PoseBend::Straight,
        ],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    }
}

#[test]
fn a_wound_chain_is_valid_and_its_moves_are_valid_ir() {
    let c = wound();
    assert_eq!(c.check(&machine()), Ok(()));
    let path = PoseToolpath {
        chains: vec![c.clone(), c.clone()],
        reorder: false,
    };
    assert_eq!(path.check(&machine()), Ok(()));
    // The same moves as a Simultaneous block (linking's job from M7.12): ir::validate agrees.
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
    for (k, p) in c.points.iter().enumerate().skip(1) {
        let shape = match c.bend(k - 1) {
            PoseBend::Straight => Shape::Line,
            PoseBend::Arc {
                center,
                normal,
                ccw,
            } => Shape::Arc {
                center,
                normal,
                ccw,
                turns: 0,
            },
        };
        items.push(Item::Move(Move {
            kind: MoveKind::Feed {
                f: 500.0,
                class: FeedClass::Cut,
            },
            shape,
            to: p.pose,
            hint: p.hint.clone(),
        }));
    }
    let program = Program {
        setup: "s".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "wrap".into(),
                region: None,
            },
            axis_mode: AxisMode::Simultaneous,
            items,
        }],
    };
    assert_eq!(
        pathcraft_ir::validate_with_joints(&program, about_x(0.0, 0.0), &["A"]),
        Ok(())
    );
    // A tool position beyond the linear travel is the envelope's question, not the hint's.
    let limited = fourth_axis(Range::Continuous, Some((-5.0, 5.0)));
    assert_eq!(c.check(&limited), Ok(()));
}

#[test]
fn empty_chains_are_errors_and_one_point_is_a_hole() {
    let mut c = wound();
    c.points.truncate(1);
    c.bends.clear();
    // A drilled hole: entered and left along its tool axis, no move of its own.
    c.check(&machine()).unwrap();
    c.points.clear();
    assert!(c.check(&machine()).unwrap_err().contains("has 0"));
    let path = PoseToolpath {
        chains: vec![wound(), c],
        reorder: true,
    };
    assert!(path.check(&machine()).unwrap_err().starts_with("chain 1:"));
}

#[test]
fn non_finite_positions_are_errors_and_bad_axes_cannot_be_built() {
    for bad in [f64::NAN, f64::INFINITY] {
        let mut c = wound();
        c.points[2].pose.p.y = bad;
        let e = c.check(&machine()).unwrap_err();
        assert!(e.starts_with("point 2:") && e.contains("not finite"), "{e}");
    }
    // A tool axis is a unit vector by construction: a zero or non-finite one is no axis, and a
    // longer one is normalised before a pose can hold it.
    for v in [
        Vec3::ZERO,
        Vec3::new(f64::NAN, 0.0, 1.0),
        Vec3::new(0.0, f64::INFINITY, 0.0),
        Vec3::new(0.0, 0.0, 1e-320),
    ] {
        assert_eq!(UnitVec3::new(v), None, "{v}");
    }
    let long = UnitVec3::new(Vec3::new(0.0, 3.0, 4.0)).unwrap();
    assert!((long.get().length() - 1.0).abs() < 1e-15);
}

#[test]
fn hints_that_contradict_the_pose_are_errors() {
    let check = |deg: f64| {
        let mut c = wound();
        c.points[1] = hinted(about_x(10.0, 90.0), "A", deg);
        c.check(&machine())
    };
    // 90° reaches the pose; 45°, −90° and 270° do not.
    assert_eq!(check(90.0), Ok(()));
    for deg in [45.0, -90.0, 270.0] {
        let e = check(deg).unwrap_err();
        assert!(
            e.starts_with("move 0:") && e.contains("do not reach the pose"),
            "{deg}: {e}"
        );
    }
    // 450° and −270° reach it, a whole turn away from the quarter turn the arc makes.
    for deg in [450.0, -270.0] {
        let e = check(deg).unwrap_err();
        assert!(
            e.starts_with("move 0:") && e.contains("but the arc turns it by 90.000°"),
            "{deg}: {e}"
        );
    }
    // A hint outside the joint's range.
    let mut c = wound();
    c.points.truncate(2);
    c.bends.truncate(1);
    let half = fourth_axis(
        Range::Limited {
            min: -m::PI / 4.0,
            max: m::PI / 4.0,
        },
        None,
    );
    assert!(c.check(&half).unwrap_err().contains("outside"));
}

#[test]
fn hints_name_each_rotary_joint_once_with_a_finite_angle() {
    let with = |hint: Vec<JointHint>| {
        let mut c = wound();
        c.points[1].hint = hint;
        c.check(&machine()).unwrap_err()
    };
    let h = |joint: &str, deg: f64| JointHint {
        joint: joint.into(),
        deg,
    };
    assert!(with(vec![h("B", 90.0)]).contains("not a rotary joint"));
    assert!(with(vec![h("X", 90.0)]).contains("not a rotary joint"));
    assert!(with(vec![h("A", f64::NAN)]).contains("not finite"));
    assert!(with(vec![h("A", 90.0), h("A", 450.0)]).contains("two hints"));
    // An angle beyond the turns an f64 counts exactly.
    assert!(with(vec![h("A", 90.0 + 360.0 * 2e6)]).contains("more than"));
}

#[test]
fn an_arc_whose_axis_does_not_turn_with_it_is_an_error() {
    let mut c = wound();
    // The tool stays upright while the tip turns.
    c.points[1].pose.axis = UnitVec3::Z;
    c.points[1].hint.clear();
    let e = c.check(&machine()).unwrap_err();
    assert!(
        e.starts_with("move 0:") && e.contains("does not turn with the arc"),
        "{e}"
    );
    // Turned by the arc's angle the wrong way round.
    let mut c = wound();
    c.points[1].pose.axis = about_x(0.0, -90.0).axis;
    c.points[1].hint.clear();
    assert!(
        c.check(&machine())
            .unwrap_err()
            .contains("does not turn with the arc")
    );
    // An end off the start's radius, and a centre that is not finite.
    let mut c = wound();
    c.points[1].pose.p = c.points[1].pose.p * 1.01;
    assert!(c.check(&machine()).unwrap_err().contains("arc radius"));
    let mut c = wound();
    c.bends[1] = PoseBend::Arc {
        center: Vec3::new(f64::NAN, 0.0, 0.0),
        normal: UnitVec3::X,
        ccw: false,
    };
    assert!(c.check(&machine()).unwrap_err().starts_with("move 1:"));
}

#[test]
fn moves_bends_and_feed_factors_must_fit() {
    // A straight move to the opposite axis has no great circle.
    let mut c = wound();
    c.points.truncate(2);
    c.bends = vec![PoseBend::Straight];
    c.points[1] = PosePoint::new(Pose::new(Vec3::new(0.0, 0.0, -20.0), -UnitVec3::Z));
    assert!(c.check(&machine()).unwrap_err().contains("opposite"));
    let mut c = wound();
    c.bends.pop();
    assert!(
        c.check(&machine())
            .unwrap_err()
            .contains("4 bends for 5 moves")
    );
    let mut c = wound();
    c.feed_scale = vec![1.0; 3];
    assert!(c.check(&machine()).unwrap_err().contains("3 feed factors"));
    c.feed_scale = vec![1.0, 0.5, 0.0, 1.0, 1.0];
    assert!(
        c.check(&machine())
            .unwrap_err()
            .starts_with("move 2: feed factor 0")
    );
    c.feed_scale[2] = 0.8;
    assert_eq!(c.check(&machine()), Ok(()));
}

#[test]
fn hints_must_turn_the_joint_the_way_the_move_turns_the_tool() {
    // A counter-clockwise half turn from A 270 to A 90 turns A by −180°, which a hint of 450°
    // contradicts and a hint of 90° gives.
    let mut c = wound();
    c.bends[3] = about_axis(true);
    let e = c.check(&machine()).unwrap_err();
    assert!(
        e.starts_with("move 3:") && e.contains("joint A turns 180.000°"),
        "{e}"
    );
    c.points[4].hint[0].deg = 90.0;
    c.points[5].pose = about_x(40.0, 90.0);
    assert_eq!(c.check(&machine()), Ok(()));
    // A straight move turns the short way along its great circle: A 0 to A 270 is −90°.
    let line = |deg: Option<f64>| PoseChain {
        points: vec![
            PosePoint::new(about_x(0.0, 0.0)),
            match deg {
                Some(d) => hinted(about_x(5.0, 270.0), "A", d),
                None => PosePoint::new(about_x(5.0, 270.0)),
            },
        ],
        bends: vec![],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    assert_eq!(line(None).check(&machine()), Ok(()));
    assert_eq!(line(Some(-90.0)).check(&machine()), Ok(()));
    assert!(
        line(Some(270.0))
            .check(&machine())
            .unwrap_err()
            .contains("great circle")
    );
    // An arc over half a turn needs a hint at its end: the nearest angle turns the other way.
    let mut c = wound();
    c.points[4].hint.clear();
    assert!(
        c.check(&machine())
            .unwrap_err()
            .contains("a hint at the end")
    );
}

#[test]
fn a_nearly_opposite_axis_follows_its_great_circle() {
    // Axes within ARC_RADIUS_TOL / ρ of opposite (ρ = 20 mm, the tip's distance from A's axis)
    // define no great circle (D143 by analogy).
    let tol = pathcraft_ir::arc_axis_tol(20.0);
    let chain_at = |q: f64, deg: f64| PoseChain {
        points: vec![
            PosePoint::new(about_x(0.0, 0.0)),
            hinted(about_x(0.0, q), "A", deg),
        ],
        bends: vec![],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    let half = 180.0 - (0.5 * tol).to_degrees();
    assert!(
        chain_at(half, half)
            .check(&machine())
            .unwrap_err()
            .contains("is opposite")
    );
    // Just past the angle, through +Y: A turns +180° less a little, not −180°.
    let q = 180.0 - (1.01 * tol).to_degrees();
    let chain = |deg: f64| chain_at(q, deg);
    assert_eq!(chain(q).check(&machine()), Ok(()));
    assert!(
        chain(q - 360.0)
            .check(&machine())
            .unwrap_err()
            .contains("great circle")
    );
}

#[test]
fn unreachable_poses_foreign_arcs_and_whole_turns_are_errors() {
    // A pose without a hint that no angle of A reaches.
    let mut c = wound();
    c.points[5] = PosePoint::new(Pose::new(Vec3::new(40.0, 0.0, 20.0), UnitVec3::X));
    let e = c.check(&machine()).unwrap_err();
    assert!(
        e.starts_with("move 4:") && e.contains("cannot reach"),
        "{e}"
    );
    // An arc about Y from A 0 to A 180 passes through ±X.
    let c = PoseChain {
        points: vec![
            PosePoint::new(about_x(0.0, 0.0)),
            hinted(about_x(0.0, 180.0), "A", 180.0),
        ],
        bends: vec![PoseBend::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::Y,
            ccw: true,
        }],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    assert!(
        c.check(&machine())
            .unwrap_err()
            .contains("not the direction")
    );
    // An arc whose ends coincide would be a whole turn, which a chain's arcs never are.
    let c = PoseChain {
        points: vec![
            PosePoint::new(about_x(0.0, 0.0)),
            PosePoint::new(about_x(10.0, 0.0)),
        ],
        bends: vec![about_axis(false)],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    assert!(c.check(&machine()).unwrap_err().contains("ends coincide"));
}

/// The room fields default to no room, and a room that is not a length is an error.
#[test]
fn the_room_defaults_to_none_and_must_be_a_length() {
    let c = wound();
    assert_eq!(
        (c.material_above, c.waste, c.lead_room, c.line_room),
        (None, None, [0.0; 2], [0.0; 2])
    );
    let mut ok = wound();
    ok.material_above = Some(-2.5);
    ok.waste = Some(pathcraft_geom::Side::Left);
    ok.lead_room = [3.0, 0.0];
    ok.line_room = [0.0, 4.0];
    ok.check(&machine()).unwrap();
    for bad in [f64::NAN, f64::INFINITY] {
        let mut c = wound();
        c.material_above = Some(bad);
        assert!(c.check(&machine()).unwrap_err().contains("material above"));
    }
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        let mut c = wound();
        c.lead_room = [0.0, bad];
        assert!(c.check(&machine()).unwrap_err().contains("room"));
        let mut c = wound();
        c.line_room = [bad, 0.0];
        assert!(c.check(&machine()).unwrap_err().contains("room"));
    }
}

/// A laser's chain gives one beam power per move, each from 0 to 1; a cutter's gives none.
#[test]
fn beam_powers_fit_the_moves_and_are_fractions() {
    let c = wound();
    assert!(!c.is_laser());
    let moves = c.points.len() - 1;
    let mut laser = wound();
    laser.power = vec![0.5; moves];
    laser.power[0] = 0.0;
    laser.power[moves - 1] = 1.0;
    assert!(laser.is_laser());
    laser.check(&machine()).unwrap();
    let mut short = wound();
    short.power = vec![0.5; moves - 1];
    assert_eq!(
        short.check(&machine()).unwrap_err(),
        format!("{} beam powers for {moves} moves", moves - 1)
    );
    for bad in [-0.1, 1.5, f64::NAN, f64::INFINITY] {
        let mut c = wound();
        c.power = vec![0.5; moves];
        c.power[2] = bad;
        let e = c.check(&machine()).unwrap_err();
        assert!(
            e.starts_with("move 2: beam power") && e.ends_with("must be a fraction from 0 to 1"),
            "{e}"
        );
    }
}
