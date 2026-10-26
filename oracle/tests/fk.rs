//! `oracle::fk` against the ten hand-computed poses of the roadmap M0 exit criterion (4th axis
//! along X; AC trunnion). The expected numbers are worked out by hand: for a part-side rotary,
//! the tool at machine-aligned q sees the part point p = R(-θ)(q - pivot) + pivot, axis R(-θ) ẑ.

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::fk;

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn joint(name: &str, dir: Vec3, kind: JointKind) -> Joint {
    Joint {
        name: name.into(),
        dir: UnitVec3::new(dir).unwrap(),
        kind,
        max_feed: 5000.0,
        max_accel: 500.0,
    }
}

fn xyz() -> Vec<Joint> {
    let lin = JointKind::Linear { limits: None };
    vec![
        joint("X", v(1.0, 0.0, 0.0), lin),
        joint("Y", v(0.0, 1.0, 0.0), lin),
        joint("Z", v(0.0, 0.0, 1.0), lin),
    ]
}

fn fourth_axis() -> Chain {
    let mut j = xyz();
    j.push(joint(
        "A",
        v(1.0, 0.0, 0.0),
        JointKind::Rotary {
            pivot: v(0.0, 10.0, -5.0),
            range: Range::Continuous,
        },
    ));
    Chain::new(j, &["A"], &["X", "Y", "Z"]).unwrap()
}

fn trunnion(a_pivot: Vec3) -> Chain {
    let mut j = xyz();
    j.push(joint(
        "A",
        v(1.0, 0.0, 0.0),
        JointKind::Rotary {
            pivot: a_pivot,
            range: Range::Limited {
                min: -2.0,
                max: 3.2,
            },
        },
    ));
    j.push(joint(
        "C",
        v(0.0, 0.0, 1.0),
        JointKind::Rotary {
            pivot: Vec3::ZERO,
            range: Range::Continuous,
        },
    ));
    Chain::new(j, &["A", "C"], &["X", "Y", "Z"]).unwrap()
}

/// Joint values: linear mm, rotary degrees (G-code values).
fn check(chain: &Chain, values: &[f64], p: Vec3, axis: Vec3) {
    let pose = fk::pose(chain, values).unwrap();
    assert!(
        (pose.p - p).length() <= 1e-9,
        "{values:?}: tip {} expected {p}",
        pose.p
    );
    assert!(
        (pose.axis.get() - axis).length() <= 1e-9,
        "{values:?}: axis {} expected {axis}",
        pose.axis.get()
    );
}

#[test]
fn ten_hand_computed_poses() {
    let s = 0.5f64.sqrt();
    let a = fourth_axis();
    check(
        &a,
        &[10.0, 2.0, 3.0, 0.0],
        v(10.0, 2.0, 3.0),
        v(0.0, 0.0, 1.0),
    );
    check(
        &a,
        &[10.0, 10.0, 15.0, 90.0],
        v(10.0, 30.0, -5.0),
        v(0.0, 1.0, 0.0),
    );
    check(
        &a,
        &[1.0, 10.0, 5.0, 180.0],
        v(1.0, 10.0, -15.0),
        v(0.0, 0.0, -1.0),
    );
    check(
        &a,
        &[0.0, 12.0, -5.0, -90.0],
        v(0.0, 10.0, -3.0),
        v(0.0, -1.0, 0.0),
    );
    check(
        &a,
        &[0.0, 10.0, -5.0 + 2.0f64.sqrt(), 45.0],
        v(0.0, 11.0, -4.0),
        v(0.0, s, s),
    );
    let t = trunnion(Vec3::ZERO);
    check(
        &t,
        &[10.0, 0.0, 5.0, 0.0, 90.0],
        v(0.0, -10.0, 5.0),
        v(0.0, 0.0, 1.0),
    );
    check(
        &t,
        &[1.0, 2.0, 3.0, 90.0, 0.0],
        v(1.0, 3.0, -2.0),
        v(0.0, 1.0, 0.0),
    );
    check(
        &t,
        &[1.0, 2.0, 3.0, 90.0, 90.0],
        v(3.0, -1.0, -2.0),
        v(1.0, 0.0, 0.0),
    );
    check(
        &t,
        &[1.0, 2.0, 3.0, 180.0, 180.0],
        v(-1.0, 2.0, -3.0),
        v(0.0, 0.0, -1.0),
    );
    let t = trunnion(v(0.0, 0.0, -50.0));
    check(
        &t,
        &[0.0, 0.0, 0.0, 90.0, 0.0],
        v(0.0, 50.0, -50.0),
        v(0.0, 1.0, 0.0),
    );
}

#[test]
fn three_axis_chain_is_the_identity_and_bad_values_are_errors() {
    let c = Chain::new(xyz(), &[], &["X", "Y", "Z"]).unwrap();
    check(&c, &[1.5, -2.0, 7.25], v(1.5, -2.0, 7.25), v(0.0, 0.0, 1.0));
    assert!(fk::pose(&c, &[1.0, 2.0]).is_err());
    assert!(fk::pose(&c, &[1.0, f64::NAN, 0.0]).is_err());
}

#[test]
fn subdivision_is_the_identity_without_rotary_motion_and_bounds_the_deviation_with_it() {
    let a = fourth_axis();
    let segs = fk::subdivide(&a, &[0.0, 0.0, 0.0, 30.0], &[10.0, 5.0, 2.0, 30.0], 0.0025).unwrap();
    assert_eq!(segs.len(), 1);
    // C turns 90° with the tool 20 mm off the axis: the tip sweeps a quarter circle (part frame).
    let t = trunnion(Vec3::ZERO);
    let tol = 0.0025;
    let segs = fk::subdivide(
        &t,
        &[20.0, 0.0, 0.0, 0.0, 0.0],
        &[20.0, 0.0, 0.0, 0.0, 90.0],
        tol,
    )
    .unwrap();
    assert!(segs.len() > 8, "{}", segs.len());
    for s in &segs {
        // Every chord stays within tol of the circle r = 20 at its midpoint.
        let m = (s.from.p + s.to.p) * 0.5;
        let r = (m.x * m.x + m.y * m.y).sqrt();
        assert!(20.0 - r < tol, "{r}");
    }
    assert!((segs.last().unwrap().to.p - v(0.0, -20.0, 0.0)).length() < 1e-9);
}
