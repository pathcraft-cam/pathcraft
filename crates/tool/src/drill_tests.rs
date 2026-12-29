//! The drill kind (D151): its point's profile, its data and its validation.

use super::*;

fn drill(d: f64, point_angle: f64) -> Tool {
    Tool {
        number: 4,
        name: "5 mm drill".to_owned(),
        cutter: Cutter::Drill { d, point_angle },
        measured_d: None,
        flute_length: 40.0,
        shank_d: d,
        stickout: 50.0,
        gauge_length: 80.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// A 90° point rises as fast as it widens: z(ρ) = ρ up to the radius, where the body begins.
#[test]
fn the_point_is_a_cone_from_a_sharp_tip() {
    let c = Cutter::Drill {
        d: 5.0,
        point_angle: 90.0,
    };
    assert_eq!(c.profile(0.0), Some(0.0));
    assert_eq!(c.profile(1.0), Some(1.0));
    assert_eq!(c.profile(2.5), Some(2.5));
    assert_eq!(c.profile(2.6), None);
    assert_eq!(c.radius_at(0.0), Some(0.0));
    assert_eq!(c.radius_at(1.5), Some(1.5));
    assert_eq!(c.radius_at(2.5), Some(2.5));
    assert_eq!(c.radius_at(10.0), Some(2.5));
    assert_eq!(c.section_radius(1.0), Some(1.0));
    assert_eq!(c.radius_at(-1.0), None);
    // A 118° point: the cone's height is R / tan 59°.
    let c = Cutter::Drill {
        d: 5.0,
        point_angle: 118.0,
    };
    let t = m::tan(m::deg_to_rad(59.0));
    let h = c.profile(2.5).unwrap();
    assert!((h - 2.5 / t).abs() < 1e-12, "{h}");
    assert!((c.radius_at(h / 2.0).unwrap() - 1.25).abs() < 1e-12);
    // The radius rises with the height, and the profile is its inverse.
    for k in 0..=50 {
        let rho = 2.5 * f64::from(k) / 50.0;
        let z = c.profile(rho).unwrap();
        assert!((c.radius_at(z).unwrap() - rho).abs() < 1e-9, "{rho}");
    }
}

#[test]
fn a_drill_is_no_cone_kind_and_no_end_mill() {
    let c = Cutter::Drill {
        d: 5.0,
        point_angle: 118.0,
    };
    assert_eq!(c.kind(), "drill");
    assert_eq!(c.kind_name(), "drill");
    assert_eq!(c.diameter(), 5.0);
    assert_eq!(c.corner_radius(), None);
    assert_eq!(c.included_angle(), None);
    assert_eq!(c.tip_diameter(), None);
    assert!(!c.is_undercut());
    assert_eq!(
        c.with_diameter(4.9),
        Cutter::Drill {
            d: 4.9,
            point_angle: 118.0
        }
    );
}

#[test]
fn a_drill_reads_and_writes_its_json() {
    let c: Cutter = serde_json::from_str(r#"{"kind":"drill","d":5,"point_angle":118}"#).unwrap();
    assert_eq!(
        c,
        Cutter::Drill {
            d: 5.0,
            point_angle: 118.0
        }
    );
    let back: Cutter = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(back, c);
    // The point angle has no default (D151).
    let e = serde_json::from_str::<Cutter>(r#"{"kind":"drill","d":5}"#).unwrap_err();
    assert!(e.to_string().contains("point_angle"), "{e}");
    assert!(
        serde_json::from_str::<Cutter>(r#"{"kind":"drill","d":5,"point_angle":118,"tip_d":0}"#)
            .is_err()
    );
}

#[test]
fn a_drills_fields_are_validated() {
    assert_eq!(drill(5.0, 118.0).validate(), Ok(()));
    let field = |t: Tool| t.validate().unwrap_err().field;
    for a in [0.0, -10.0, 180.0, 200.0, f64::NAN] {
        assert_eq!(field(drill(5.0, a)), "cutter.point_angle", "{a}");
    }
    assert_eq!(field(drill(0.0, 118.0)), "cutter.d");
    assert_eq!(field(drill(f64::INFINITY, 118.0)), "cutter.d");
    let mut t = drill(5.0, 118.0);
    t.center_cutting = false;
    assert_eq!(field(t), "center_cutting");
}
