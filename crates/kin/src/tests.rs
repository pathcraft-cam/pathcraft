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
fn ik_refuses_rotary_motion_it_does_not_solve_and_checks_limits() {
    // Two rotary joints: rotary motion stays unsolved.
    let t = trunnion(Vec3::ZERO);
    let prev = Joints(vec![0.0; 5]);
    let tilted = Pose::new(Vec3::new(1.0, 2.0, 3.0), UnitVec3::Y);
    assert_eq!(ik(&t, tilted, &prev, &[]), Err(KinError::NeedsRotaryMotion));
    let up = Pose::new(Vec3::new(1.0, 2.0, 3.0), UnitVec3::Z);
    assert!(ik(&t, up, &prev, &[(3, 0.0)]).is_ok());
    assert_eq!(
        ik(&t, up, &prev, &[(3, 1.0)]),
        Err(KinError::NeedsRotaryMotion)
    );
    // A rotary joint on the tool side (a head): unsolved too.
    let mut j = xyz(None);
    j.push(rotary(
        "B",
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::ZERO,
        Range::Continuous,
    ));
    let head = Chain::new(j, &[], &["X", "Y", "Z", "B"]).unwrap();
    assert_eq!(head.single_part_rotary(), None);
    assert_eq!(
        ik(&head, tilted, &Joints(vec![0.0; 4]), &[]),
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

/// A 4th axis through `pivot` along `dir`; joints X, Y, Z and `name`.
fn one_rotary(name: &str, dir: Vec3, pivot: Vec3, range: Range) -> Chain {
    let mut j = xyz(None);
    j.push(rotary(name, dir, pivot, range));
    Chain::new(j, &[name], &["X", "Y", "Z"]).unwrap()
}

fn assert_joints(got: &Joints, want: &[f64]) {
    assert_eq!(got.0.len(), want.len());
    for (g, w) in got.0.iter().zip(want) {
        assert!((g - w).abs() <= 1e-9, "{:?} vs {want:?}", got.0);
    }
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn axis(x: f64, y: f64, z: f64) -> UnitVec3 {
    UnitVec3::new(v(x, y, z)).unwrap()
}

/// fk then ik returns the joint values, over a grid of linear values and angles (several turns
/// both ways), for 4th axes along +X, -X and +Y with pivots on and off the origin.
#[test]
fn ik_inverts_fk_for_one_part_side_rotary_over_a_grid() {
    let chains = [
        one_rotary("A", v(1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous),
        one_rotary(
            "A",
            v(-1.0, 0.0, 0.0),
            v(0.0, 10.0, -5.0),
            Range::Continuous,
        ),
        one_rotary("B", v(0.0, 1.0, 0.0), v(3.0, 0.0, -40.0), Range::Continuous),
    ];
    let mut cases = 0;
    for chain in &chains {
        for xi in [-30.0, 0.0, 12.5] {
            for yi in [-7.0, 0.0, 22.0] {
                for zi in [-15.0, 4.0, 60.0] {
                    for step in -20..=20 {
                        let a = deg(f64::from(step) * 37.0);
                        let want = [xi, yi, zi, a];
                        let pose = fk(chain, &Joints(want.to_vec())).unwrap();
                        // From a previous angle a little off: the nearest solution is `a`.
                        let prev = Joints(vec![0.0, 0.0, 0.0, a + 0.4]);
                        let got = ik(chain, pose, &prev, &[]).unwrap();
                        assert_joints(&got, &want);
                        let back = fk(chain, &got).unwrap();
                        assert!((back.p - pose.p).length() <= 1e-9);
                        assert!((back.axis.get() - pose.axis.get()).length() <= 1e-9);
                        // With the hint, the hint is taken exactly, from any previous angle.
                        let got = ik(chain, pose, &Joints(vec![0.0; 4]), &[(3, a)]).unwrap();
                        assert_eq!(got.0[3], a);
                        assert_joints(&got, &want);
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 3 * 27 * 41);
}

/// Hand-computed poses for one part-side rotary joint (architecture §12.1). For direction d the
/// part turns by P(q) = R_d(q), so the tool's pose in the workpiece frame is R_d(-q) of the
/// linear values (about the pivot) and R_d(-q) +Z. RS274's positive turn (gcode.md §2 item 15)
/// is direction -X for a part-side A.
#[test]
fn ik_matches_hand_computed_four_axis_poses() {
    let s = 0.5f64.sqrt();
    let plus_x = one_rotary("A", v(1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous);
    let minus_x = one_rotary("A", v(-1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous);
    let plus_y = one_rotary("B", v(0.0, 1.0, 0.0), Vec3::ZERO, Range::Continuous);
    let zero = Joints(vec![0.0; 4]);
    let cases: [(&Chain, Vec3, UnitVec3, [f64; 4]); 7] = [
        // +X, A = +90: R_x(-90) (0, 0, 10) = (0, 10, 0), axis R_x(-90) Z = +Y.
        (
            &plus_x,
            v(0.0, 10.0, 0.0),
            axis(0.0, 1.0, 0.0),
            [0.0, 0.0, 10.0, deg(90.0)],
        ),
        // -X, A = +90: R_x(+90) (0, 0, 10) = (0, -10, 0), axis -Y (RS274's direction).
        (
            &minus_x,
            v(0.0, -10.0, 0.0),
            axis(0.0, -1.0, 0.0),
            [0.0, 0.0, 10.0, deg(90.0)],
        ),
        // The same workpiece pose on +X needs A = -90.
        (
            &plus_x,
            v(0.0, -10.0, 0.0),
            axis(0.0, -1.0, 0.0),
            [0.0, 0.0, 10.0, deg(-90.0)],
        ),
        // +X, A = 45, tip 20 above the axis at X 5: (5, 20 s, 20 s), axis (0, s, s).
        (
            &plus_x,
            v(5.0, 20.0 * s, 20.0 * s),
            axis(0.0, s, s),
            [5.0, 0.0, 20.0, deg(45.0)],
        ),
        // -X, A = 45: (5, -20 s, 20 s), axis (0, -s, s).
        (
            &minus_x,
            v(5.0, -20.0 * s, 20.0 * s),
            axis(0.0, -s, s),
            [5.0, 0.0, 20.0, deg(45.0)],
        ),
        // +X, A = 180 from A = 0: (2, 3, 4) -> (2, -3, -4), axis -Z; the tie of +180 and -180
        // goes to the smaller angle.
        (
            &plus_x,
            v(2.0, -3.0, -4.0),
            axis(0.0, 0.0, -1.0),
            [2.0, 3.0, 4.0, deg(-180.0)],
        ),
        // +Y, B = -90: R_y(90) (0, 0, 10) = (10, 0, 0), axis +X.
        (
            &plus_y,
            v(10.0, 0.0, 0.0),
            axis(1.0, 0.0, 0.0),
            [0.0, 0.0, 10.0, deg(-90.0)],
        ),
    ];
    for (chain, p, a, want) in cases {
        let got = ik(chain, Pose::new(p, a), &zero, &[]).unwrap();
        assert_joints(&got, &want);
        assert_pose(chain, &want, p, a.get());
    }
}

#[test]
fn ik_takes_the_least_travel_within_the_range() {
    let up_y = Pose::new(v(0.0, 10.0, 0.0), axis(0.0, 1.0, 0.0));
    let cont = one_rotary("A", v(1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous);
    let at = |chain: &Chain, prev: f64| ik(chain, up_y, &Joints(vec![0.0, 0.0, 0.0, prev]), &[]);
    // The solutions are 90 + k 360.
    assert_joints(
        &at(&cont, deg(300.0)).unwrap(),
        &[0.0, 0.0, 10.0, deg(450.0)],
    );
    assert_joints(
        &at(&cont, deg(-200.0)).unwrap(),
        &[0.0, 0.0, 10.0, deg(-270.0)],
    );
    // A tie (270 is 180 from both 90 and 450): the smaller angle.
    assert_joints(
        &at(&cont, deg(270.0)).unwrap(),
        &[0.0, 0.0, 10.0, deg(90.0)],
    );
    // A limited range keeps the nearest solution inside it.
    let lim = one_rotary(
        "A",
        v(1.0, 0.0, 0.0),
        Vec3::ZERO,
        Range::Limited {
            min: deg(-100.0),
            max: deg(400.0),
        },
    );
    assert_joints(&at(&lim, deg(800.0)).unwrap(), &[0.0, 0.0, 10.0, deg(90.0)]);
    assert_joints(
        &at(&lim, deg(-1000.0)).unwrap(),
        &[0.0, 0.0, 10.0, deg(90.0)],
    );
    // No solution inside the range.
    let narrow = one_rotary(
        "A",
        v(1.0, 0.0, 0.0),
        Vec3::ZERO,
        Range::Limited {
            min: deg(-45.0),
            max: deg(45.0),
        },
    );
    assert!(matches!(
        at(&narrow, 0.0),
        Err(KinError::OutOfRange { ref joint, .. }) if joint == "A"
    ));
    // The range's ends are solutions.
    let edge = one_rotary(
        "A",
        v(1.0, 0.0, 0.0),
        Vec3::ZERO,
        Range::Limited {
            min: deg(-90.0),
            max: deg(90.0),
        },
    );
    assert_joints(
        &at(&edge, deg(-90.0)).unwrap(),
        &[0.0, 0.0, 10.0, deg(90.0)],
    );
}

#[test]
fn an_axis_off_the_rotary_cone_is_unreachable() {
    let s = 0.5f64.sqrt();
    let a = one_rotary("A", v(1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous);
    let zero = Joints(vec![0.0; 4]);
    for u in [axis(s, 0.0, s), axis(1.0, 0.0, 0.0), axis(-1.0, 0.0, 0.0)] {
        assert_eq!(
            ik(&a, Pose::new(Vec3::ZERO, u), &zero, &[]),
            Err(KinError::Unreachable)
        );
    }
}

/// A rotary table (C along Z): the tool axis lies on the joint's axis and every angle reaches
/// it; the angle is the hint, else the previous one, never an arbitrary one.
#[test]
fn the_singular_case_keeps_the_previous_angle() {
    let c = one_rotary("C", v(0.0, 0.0, 1.0), Vec3::ZERO, Range::Continuous);
    let pose = Pose::new(v(10.0, 0.0, 5.0), UnitVec3::Z);
    let got = ik(&c, pose, &Joints(vec![0.0, 0.0, 0.0, deg(90.0)]), &[]).unwrap();
    // R_z(90) (10, 0, 5) = (0, 10, 5).
    assert_joints(&got, &[0.0, 10.0, 5.0, deg(90.0)]);
    let got = ik(&c, pose, &Joints(vec![0.0; 4]), &[(3, deg(-90.0))]).unwrap();
    assert_joints(&got, &[0.0, -10.0, 5.0, deg(-90.0)]);
    let lim = one_rotary(
        "C",
        v(0.0, 0.0, 1.0),
        Vec3::ZERO,
        Range::Limited { min: 0.0, max: 1.0 },
    );
    assert_eq!(
        ik(&lim, pose, &Joints(vec![0.0, 0.0, 0.0, 2.0]), &[]),
        Err(KinError::Singular)
    );
    assert!(matches!(
        ik(&lim, pose, &Joints(vec![0.0; 4]), &[(3, 2.0)]),
        Err(KinError::OutOfRange { .. })
    ));
}

#[test]
fn hints_must_reach_the_pose() {
    let a = one_rotary("A", v(1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous);
    let zero = Joints(vec![0.0; 4]);
    let pose = Pose::new(v(0.0, 10.0, 0.0), axis(0.0, 1.0, 0.0));
    let got = ik(&a, pose, &zero, &[(3, deg(450.0))]).unwrap();
    assert_eq!(got.0[3], deg(450.0));
    assert!(matches!(
        ik(&a, pose, &zero, &[(3, deg(91.0))]),
        Err(KinError::BadHint { ref joint, .. }) if joint == "A"
    ));
    assert!(matches!(
        ik(&a, pose, &zero, &[(0, deg(90.0))]),
        Err(KinError::BadHint { ref joint, .. }) if joint == "X"
    ));
    assert!(matches!(
        ik(&a, pose, &zero, &[(9, deg(90.0))]),
        Err(KinError::BadHint { .. })
    ));
    let lim = one_rotary(
        "A",
        v(1.0, 0.0, 0.0),
        Vec3::ZERO,
        Range::Limited {
            min: deg(-180.0),
            max: deg(180.0),
        },
    );
    assert!(matches!(
        ik(&lim, pose, &zero, &[(3, deg(450.0))]),
        Err(KinError::OutOfRange { .. })
    ));
}

/// Hostile angles: NaN and infinite ones, and ones so large that a turn count would lose
/// precision, are errors; none loops or panics.
#[test]
fn hostile_angles_are_errors() {
    let a = one_rotary("A", v(1.0, 0.0, 0.0), Vec3::ZERO, Range::Continuous);
    let pose = Pose::new(v(0.0, 10.0, 0.0), axis(0.0, 1.0, 0.0));
    let zero = Joints(vec![0.0; 4]);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(ik(&a, pose, &zero, &[(3, bad)]), Err(KinError::NonFinite));
        assert_eq!(
            ik(&a, pose, &Joints(vec![0.0, 0.0, 0.0, bad]), &[]),
            Err(KinError::NonFinite)
        );
        assert_eq!(
            unwrap(&a, &zero, &Joints(vec![0.0, 0.0, 0.0, bad]), &[]),
            Err(KinError::NonFinite)
        );
    }
    for huge in [1e300, -1e300, f64::MAX, (MAX_TURNS + 1.0) * 2.0 * m::PI] {
        let big = Joints(vec![0.0, 0.0, 0.0, huge]);
        assert!(matches!(
            ik(&a, pose, &big, &[]),
            Err(KinError::AngleTooLarge { .. })
        ));
        assert!(matches!(
            ik(&a, pose, &zero, &[(3, huge)]),
            Err(KinError::AngleTooLarge { .. })
        ));
        assert!(matches!(
            unwrap(&a, &big, &zero, &[]),
            Err(KinError::AngleTooLarge { .. })
        ));
        assert!(matches!(
            unwrap(&a, &zero, &big, &[]),
            Err(KinError::AngleTooLarge { .. })
        ));
    }
    // The largest allowed angle still works.
    let far = MAX_TURNS * 2.0 * m::PI;
    let got = ik(&a, pose, &Joints(vec![0.0, 0.0, 0.0, far]), &[]).unwrap();
    assert!((got.0[3] - far).abs() <= deg(180.0));
}

/// In the operation frame of the joint values (`part_motion`), the tool axis is +Z and the tip
/// is at the linear values (architecture §12.1).
#[test]
fn the_operation_frame_holds_the_linear_values() {
    let a = one_rotary(
        "A",
        v(-1.0, 0.0, 0.0),
        v(0.0, 10.0, -5.0),
        Range::Continuous,
    );
    for q in [deg(0.0), deg(30.0), deg(-135.0), deg(400.0)] {
        let j = Joints(vec![3.0, -4.0, 25.0, q]);
        let pose = fk(&a, &j).unwrap();
        let p = part_motion(&a, &j).unwrap();
        assert!((p.point(pose.p) - v(3.0, -4.0, 25.0)).length() <= 1e-9);
        assert!((p.vector(pose.axis.get()) - UnitVec3::Z.get()).length() <= 1e-9);
    }
    assert_eq!(
        part_motion(&a, &Joints(vec![0.0; 3])),
        Err(KinError::WrongJointCount {
            expected: 4,
            got: 3
        })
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
    let u = unwrap(&a, &prev, &next, &[]).unwrap();
    assert_eq!(u.0[0], 5.0);
    assert!((u.0[3] - deg(370.0)).abs() < 1e-12);
    let t = trunnion(Vec3::ZERO);
    let prev = Joints(vec![0.0, 0.0, 0.0, deg(170.0), deg(-170.0)]);
    let next = Joints(vec![0.0, 0.0, 0.0, deg(-170.0), deg(170.0)]);
    let u = unwrap(&t, &prev, &next, &[]).unwrap();
    // A is limited: unchanged. C is continuous: -190 degrees.
    assert_eq!(u.0[3], deg(-170.0));
    assert!((u.0[4] - deg(-190.0)).abs() < 1e-12);
    // A tie (180 from both 0 and 360): the smaller angle.
    let u = unwrap(
        &a,
        &Joints(vec![0.0, 0.0, 0.0, deg(180.0)]),
        &Joints(vec![0.0; 4]),
        &[],
    )
    .unwrap();
    assert_eq!(u.0[3], 0.0);
}

/// A hint carries the unwrapped angle (architecture §12.1): the turn follows it, not `prev`.
#[test]
fn unwrap_follows_hints() {
    let a = fourth_axis();
    let prev = Joints(vec![0.0; 4]);
    let next = Joints(vec![0.0, 0.0, 0.0, deg(10.0)]);
    let u = unwrap(&a, &prev, &next, &[(3, deg(730.0))]).unwrap();
    assert!((u.0[3] - deg(730.0)).abs() < 1e-12);
    let u = unwrap(&a, &prev, &next, &[(3, deg(-350.0))]).unwrap();
    assert!((u.0[3] - deg(-350.0)).abs() < 1e-12);
    assert!(matches!(
        unwrap(&a, &prev, &next, &[(3, deg(731.0))]),
        Err(KinError::BadHint { .. })
    ));
    assert!(matches!(
        unwrap(&a, &prev, &next, &[(1, 0.0)]),
        Err(KinError::BadHint { ref joint, .. }) if joint == "Y"
    ));
    // A limited joint is never turned: its hint must be its value.
    let t = trunnion(Vec3::ZERO);
    let next = Joints(vec![0.0, 0.0, 0.0, deg(20.0), 0.0]);
    assert!(unwrap(&t, &Joints(vec![0.0; 5]), &next, &[(3, deg(20.0))]).is_ok());
    assert!(matches!(
        unwrap(&t, &Joints(vec![0.0; 5]), &next, &[(3, deg(380.0))]),
        Err(KinError::BadHint { .. })
    ));
    assert_eq!(
        unwrap(&a, &Joints(vec![0.0; 3]), &next, &[]),
        Err(KinError::WrongJointCount {
            expected: 4,
            got: 3
        })
    );
}

#[test]
fn sides_are_listed_base_outwards() {
    let t = trunnion(Vec3::ZERO);
    assert_eq!(t.part_side(), &[3, 4]);
    assert_eq!(t.tool_side(), &[0, 1, 2]);
}
