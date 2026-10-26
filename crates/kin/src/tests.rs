use super::*;

fn linear(name: &str, dir: Vec3, limits: Option<(f64, f64)>) -> Joint {
    Joint {
        name: name.into(),
        dir: UnitVec3::new(dir).unwrap(),
        kind: JointKind::Linear { limits },
        max_feed: 5000.0,
        max_accel: 500.0,
    }
}

fn rotary(name: &str, dir: Vec3, pivot: Vec3, range: Range) -> Joint {
    Joint {
        name: name.into(),
        dir: UnitVec3::new(dir).unwrap(),
        kind: JointKind::Rotary { pivot, range },
        max_feed: 7200.0,
        max_accel: 3600.0,
    }
}

fn xyz(limits: Option<(f64, f64)>) -> Vec<Joint> {
    vec![
        linear("X", Vec3::new(1.0, 0.0, 0.0), limits),
        linear("Y", Vec3::new(0.0, 1.0, 0.0), limits),
        linear("Z", Vec3::new(0.0, 0.0, 1.0), limits),
    ]
}

/// A 4th axis along X through (0, 10, -5); joints X, Y, Z, A.
fn fourth_axis() -> Chain {
    let mut j = xyz(None);
    j.push(rotary(
        "A",
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 10.0, -5.0),
        Range::Continuous,
    ));
    Chain::new(j, &["A"], &["X", "Y", "Z"]).unwrap()
}

/// An AC trunnion: A along X (on the base) carries C along Z; both pivots at `a_pivot` and the
/// origin; joints X, Y, Z, A, C.
fn trunnion(a_pivot: Vec3) -> Chain {
    let mut j = xyz(None);
    j.push(rotary(
        "A",
        Vec3::new(1.0, 0.0, 0.0),
        a_pivot,
        Range::Limited {
            min: -2.0,
            max: 3.2,
        },
    ));
    j.push(rotary(
        "C",
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::ZERO,
        Range::Continuous,
    ));
    Chain::new(j, &["A", "C"], &["X", "Y", "Z"]).unwrap()
}

fn deg(d: f64) -> f64 {
    d * m::PI / 180.0
}

fn assert_pose(chain: &Chain, joints: &[f64], p: Vec3, axis: Vec3) {
    let pose = fk(chain, &Joints(joints.to_vec())).unwrap();
    assert!(
        (pose.p - p).length() <= 1e-9,
        "{joints:?}: tip {} expected {p}",
        pose.p
    );
    // 1e-9 rad: the angle between unit vectors, via the chord length.
    assert!(
        (pose.axis.get() - axis).length() <= 1e-9,
        "{joints:?}: axis {} expected {axis}",
        pose.axis.get()
    );
}

/// Ten poses computed by hand (roadmap M0 exit criterion: 4th axis along X; AC trunnion).
/// For a part-side rotary, the tool at machine-aligned q sees the part point
/// p = R(-θ)(q - pivot) + pivot, and the axis R(-θ) ẑ.
#[test]
fn hand_computed_poses() {
    let s = 0.5f64.sqrt();
    let a = fourth_axis();
    // 1. A = 0: the tool position as commanded.
    assert_pose(
        &a,
        &[10.0, 2.0, 3.0, 0.0],
        Vec3::new(10.0, 2.0, 3.0),
        Vec3::new(0.0, 0.0, 1.0),
    );
    // 2. A = 90: q - c = (10, 0, 20) -> R_x(-90) -> (10, 20, 0) -> + c.
    assert_pose(
        &a,
        &[10.0, 10.0, 15.0, deg(90.0)],
        Vec3::new(10.0, 30.0, -5.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    // 3. A = 180: q - c = (1, 0, 10) -> (1, 0, -10).
    assert_pose(
        &a,
        &[1.0, 10.0, 5.0, deg(180.0)],
        Vec3::new(1.0, 10.0, -15.0),
        Vec3::new(0.0, 0.0, -1.0),
    );
    // 4. A = -90: q - c = (0, 2, 0) -> R_x(90) -> (0, 0, 2).
    assert_pose(
        &a,
        &[0.0, 12.0, -5.0, deg(-90.0)],
        Vec3::new(0.0, 10.0, -3.0),
        Vec3::new(0.0, -1.0, 0.0),
    );
    // 5. A = 45: q - c = (0, 0, √2) -> R_x(-45) -> (0, 1, 1).
    assert_pose(
        &a,
        &[0.0, 10.0, -5.0 + 2.0f64.sqrt(), deg(45.0)],
        Vec3::new(0.0, 11.0, -4.0),
        Vec3::new(0.0, s, s),
    );

    let t = trunnion(Vec3::ZERO);
    // 6. C = 90: R_z(-90) (10, 0, 5) = (0, -10, 5).
    assert_pose(
        &t,
        &[10.0, 0.0, 5.0, 0.0, deg(90.0)],
        Vec3::new(0.0, -10.0, 5.0),
        Vec3::new(0.0, 0.0, 1.0),
    );
    // 7. A = 90: R_x(-90) (1, 2, 3) = (1, 3, -2).
    assert_pose(
        &t,
        &[1.0, 2.0, 3.0, deg(90.0), 0.0],
        Vec3::new(1.0, 3.0, -2.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    // 8. A = 90, C = 90: R_z(-90) R_x(-90) (1, 2, 3) = R_z(-90) (1, 3, -2) = (3, -1, -2).
    assert_pose(
        &t,
        &[1.0, 2.0, 3.0, deg(90.0), deg(90.0)],
        Vec3::new(3.0, -1.0, -2.0),
        Vec3::new(1.0, 0.0, 0.0),
    );
    // 9. A = 180, C = 180: R_z(-180) (1, -2, -3) = (-1, 2, -3).
    assert_pose(
        &t,
        &[1.0, 2.0, 3.0, deg(180.0), deg(180.0)],
        Vec3::new(-1.0, 2.0, -3.0),
        Vec3::new(0.0, 0.0, -1.0),
    );
    // 10. A pivot 50 mm below the WCS, A = 90: (0, 0, 50) -> (0, 50, 0) -> + pivot.
    let t = trunnion(Vec3::new(0.0, 0.0, -50.0));
    assert_pose(
        &t,
        &[0.0, 0.0, 0.0, deg(90.0), 0.0],
        Vec3::new(0.0, 50.0, -50.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
}

#[test]
fn a_three_axis_chain_is_the_identity() {
    let c = Chain::new(xyz(None), &[], &["X", "Y", "Z"]).unwrap();
    assert!(!c.has_rotary());
    assert_pose(
        &c,
        &[1.5, -2.0, 7.25],
        Vec3::new(1.5, -2.0, 7.25),
        Vec3::new(0.0, 0.0, 1.0),
    );
}

#[test]
fn ik_inverts_fk_without_rotary_motion() {
    for (chain, prev) in [
        (
            Chain::new(xyz(None), &[], &["X", "Y", "Z"]).unwrap(),
            vec![0.0, 0.0, 0.0],
        ),
        (fourth_axis(), vec![0.0, 0.0, 0.0, deg(90.0)]),
        (
            trunnion(Vec3::new(0.0, 0.0, -50.0)),
            vec![0.0, 0.0, 0.0, deg(30.0), deg(-120.0)],
        ),
    ] {
        let prev = Joints(prev);
        let mut want = prev.clone();
        want.0[0] = 12.5;
        want.0[1] = -3.0;
        want.0[2] = 40.0;
        let pose = fk(&chain, &want).unwrap();
        let got = ik(&chain, pose, &prev, &[]).unwrap();
        for (g, w) in got.0.iter().zip(&want.0) {
            assert!((g - w).abs() < 1e-9, "{got:?} vs {want:?}");
        }
    }
}

#[test]
fn ik_refuses_rotary_motion_and_checks_limits() {
    let a = fourth_axis();
    let prev = Joints(vec![0.0, 0.0, 0.0, 0.0]);
    let tilted = Pose::new(Vec3::new(1.0, 2.0, 3.0), UnitVec3::Y);
    assert_eq!(ik(&a, tilted, &prev, &[]), Err(KinError::NeedsRotaryMotion));
    let up = Pose::new(Vec3::new(1.0, 2.0, 3.0), UnitVec3::Z);
    assert!(ik(&a, up, &prev, &[(3, 0.0)]).is_ok());
    assert_eq!(
        ik(&a, up, &prev, &[(3, 1.0)]),
        Err(KinError::NeedsRotaryMotion)
    );

    let c = Chain::new(xyz(Some((-10.0, 10.0))), &[], &["X", "Y", "Z"]).unwrap();
    let e = ik(
        &c,
        Pose::new(Vec3::new(0.0, 11.0, 0.0), UnitVec3::Z),
        &Joints(vec![0.0; 3]),
        &[],
    )
    .unwrap_err();
    assert!(
        matches!(e, KinError::OutOfRange { ref joint, .. } if joint == "Y"),
        "{e:?}"
    );
    assert!(
        ik(
            &c,
            Pose::new(Vec3::new(10.0, -10.0, 0.0), UnitVec3::Z),
            &Joints(vec![0.0; 3]),
            &[]
        )
        .is_ok()
    );
}

#[test]
fn bad_inputs_are_errors() {
    let c = fourth_axis();
    assert_eq!(
        fk(&c, &Joints(vec![0.0; 3])),
        Err(KinError::WrongJointCount {
            expected: 4,
            got: 3
        })
    );
    assert_eq!(
        fk(&c, &Joints(vec![0.0, f64::NAN, 0.0, 0.0])),
        Err(KinError::NonFinite)
    );
    let up = Pose::new(Vec3::new(f64::INFINITY, 0.0, 0.0), UnitVec3::Z);
    assert_eq!(
        ik(&c, up, &Joints(vec![0.0; 4]), &[]),
        Err(KinError::NonFinite)
    );
}

#[test]
fn chains_are_checked() {
    let bad = |j: Vec<Joint>, part: &[&str], tool: &[&str]| {
        matches!(Chain::new(j, part, tool), Err(KinError::BadChain(_)))
    };
    assert!(bad(xyz(None), &["X"], &["Y", "Z"]));
    assert!(bad(xyz(None), &[], &["X", "Y"]));
    assert!(bad(xyz(None), &[], &["X", "Y", "Z", "Z"]));
    assert!(bad(xyz(None), &[], &["X", "Y", "Q"]));
    let mut dependent = xyz(None);
    dependent[2] = linear("Z", Vec3::new(1.0, 1.0, 0.0), None);
    assert!(bad(dependent, &[], &["X", "Y", "Z"]));
    let mut two = xyz(None);
    two.pop();
    assert!(bad(two, &[], &["X", "Y"]));
}

#[test]
fn unwrap_takes_the_nearest_turn_on_continuous_axes_only() {
    let a = fourth_axis();
    let prev = Joints(vec![0.0, 0.0, 0.0, deg(350.0)]);
    let next = Joints(vec![5.0, 0.0, 0.0, deg(10.0)]);
    let u = unwrap(&a, &prev, &next);
    assert_eq!(u.0[0], 5.0);
    assert!((u.0[3] - deg(370.0)).abs() < 1e-12);
    let t = trunnion(Vec3::ZERO);
    let prev = Joints(vec![0.0, 0.0, 0.0, deg(170.0), deg(-170.0)]);
    let next = Joints(vec![0.0, 0.0, 0.0, deg(-170.0), deg(170.0)]);
    let u = unwrap(&t, &prev, &next);
    // A is limited: unchanged. C is continuous: -190 degrees.
    assert_eq!(u.0[3], deg(-170.0));
    assert!((u.0[4] - deg(-190.0)).abs() < 1e-12);
}

#[test]
fn sides_are_listed_base_outwards() {
    let t = trunnion(Vec3::ZERO);
    assert_eq!(t.part_side(), &[3, 4]);
    assert_eq!(t.tool_side(), &[0, 1, 2]);
}
