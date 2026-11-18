//! The cone kinds (V-bit, chamfer mill, engraver): their profile and radius against the closed
//! forms of the module docs, at the tip, at the flank's meeting with the body and past the
//! flutes; their validation; and `radius_at` of every kind as the inverse of `profile`.

use super::*;

fn vbit(angle: f64, tip_d: f64, d: f64) -> Cutter {
    Cutter::Vbit { d, angle, tip_d }
}

/// The three cone kinds with the same angle, tip and body diameter.
fn cones(angle: f64, tip: f64, d: f64) -> [Cutter; 3] {
    [
        Cutter::Vbit {
            d,
            angle,
            tip_d: tip,
        },
        Cutter::Chamfer {
            d,
            angle,
            tip_d: tip,
        },
        Cutter::Engraver {
            d,
            angle,
            tip_flat: tip,
        },
    ]
}

fn tool_with(cutter: Cutter) -> Tool {
    Tool {
        number: 3,
        name: "cone".to_owned(),
        cutter,
        measured_d: None,
        flute_length: 10.0,
        shank_d: 6.35,
        stickout: 20.0,
        gauge_length: 60.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: Vec::new(),
    }
}

#[test]
fn a_90_degree_v_bit_is_exactly_as_deep_as_half_its_width() {
    for tip in [0.0, 0.2, 1.0] {
        let c = vbit(90.0, tip, 6.35);
        let (a, big_r) = (tip / 2.0, 3.175);
        // At the tip: the flat.
        assert_eq!(c.profile(0.0), Some(0.0));
        assert_eq!(c.profile(a), Some(0.0));
        // The flank: z = ρ − a, the radius at height h is h + a, exactly.
        for i in 0..100 {
            let rho = a + (big_r - a) * f64::from(i) / 100.0;
            assert_eq!(c.profile(rho), Some(rho - a), "tip {tip} rho {rho}");
            let h = rho - a;
            assert_eq!(c.radius_at(h), Some(h + a), "tip {tip} h {h}");
        }
        // The flank meets the body at H = R − a: from there up the body's radius.
        let height = big_r - a;
        assert_eq!(c.cone_height(), Some(height));
        assert_eq!(c.profile(big_r), Some(height));
        assert_eq!(c.radius_at(height), Some(big_r));
        assert_eq!(c.radius_at(height + 1.0), Some(big_r));
        assert_eq!(c.radius_at(f64::INFINITY), Some(big_r));
        // Past the body nothing.
        assert_eq!(c.profile(big_r.next_up()), None);
        assert_eq!(c.profile(-0.1), None);
        assert_eq!(c.profile(f64::NAN), None);
        assert_eq!(c.radius_at(-0.1), None);
        assert_eq!(c.radius_at(f64::NAN), None);
    }
}

#[test]
fn cone_profiles_follow_the_closed_form() {
    let s3 = 3f64.sqrt();
    // (angle, tan of the half angle in closed form)
    for (angle, t) in [
        (60.0, 1.0 / s3),
        (120.0, s3),
        (30.0, 2.0 - s3),
        (90.0, 1.0),
        (150.0, 2.0 + s3),
    ] {
        for (tip, d) in [(0.0, 6.35), (0.1, 3.175), (2.0, 12.0), (0.5, 25.0)] {
            for c in cones(angle, tip, d) {
                let (a, big_r) = (tip / 2.0, d / 2.0);
                let height = (big_r - a) / t;
                let tol = 1e-12 * (d + height);
                assert!((c.cone_height().unwrap() - height).abs() <= tol, "{c:?}");
                assert_eq!(c.included_angle(), Some(angle));
                assert_eq!(c.tip_diameter(), Some(tip));
                assert_eq!(c.corner_radius(), None, "a cone has no rounding");
                assert_eq!(c.diameter(), d);
                let mut last = 0.0;
                for i in 0..=400 {
                    let rho = big_r * f64::from(i) / 400.0;
                    let z = c.profile(rho).unwrap();
                    let closed = if rho <= a { 0.0 } else { (rho - a) / t };
                    assert!(
                        (z - closed).abs() <= tol,
                        "{c:?} rho {rho}: {z} vs {closed}"
                    );
                    assert!(
                        z >= last && z <= c.cone_height().unwrap(),
                        "{c:?} rho {rho}"
                    );
                    last = z;
                    // The radius at that height gives the point back on the flank.
                    if rho > a {
                        let back = c.radius_at(z).unwrap();
                        assert!((back - rho).abs() <= tol * t.max(1.0), "{c:?} rho {rho}");
                    }
                }
                assert_eq!(c.profile(big_r), c.cone_height());
                for i in 0..=400 {
                    let h = 1.5 * height * f64::from(i) / 400.0;
                    let rho = c.radius_at(h).unwrap();
                    let closed = (a + h * t).min(big_r);
                    assert!((rho - closed).abs() <= tol * t.max(1.0), "{c:?} h {h}");
                    assert!((a..=big_r).contains(&rho), "{c:?} h {h}: {rho}");
                }
            }
        }
    }
}

#[test]
fn cone_shapes_that_are_none_have_no_profile() {
    let bad = [
        // Angles outside 0 < angle < 180, and one so narrow that the flank has no height.
        (0.0, 0.0, 6.0),
        (180.0, 0.0, 6.0),
        (-30.0, 0.0, 6.0),
        (f64::NAN, 0.0, 6.0),
        (f64::INFINITY, 0.0, 6.0),
        (1e-320, 0.0, 6.0),
        // Tips outside 0 ≤ tip < d.
        (90.0, -0.1, 6.0),
        (90.0, 6.0, 6.0),
        (90.0, 7.0, 6.0),
        (90.0, f64::NAN, 6.0),
        // Bodies not finite and above 0.
        (90.0, 0.0, 0.0),
        (90.0, 0.0, -6.0),
        (90.0, 0.0, f64::NAN),
        (90.0, 0.0, f64::INFINITY),
    ];
    for (angle, tip, d) in bad {
        for c in cones(angle, tip, d) {
            assert_eq!(c.cone_height(), None, "{c:?}");
            for x in [0.0, 1.0, 2.9, 3.0] {
                assert_eq!(c.profile(x), None, "{c:?} at {x}");
                assert_eq!(c.radius_at(x), None, "{c:?} at {x}");
            }
        }
    }
}

#[test]
fn every_kind_s_radius_inverts_its_profile() {
    let r = 3.0;
    let ends = [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
    ];
    // Closed forms: flat R; ball √(h (2R − h)) below R; bull-nose R − r + √(h (2r − h)) below r.
    for i in 0..=300 {
        let h = 4.0 * f64::from(i) / 300.0;
        assert_eq!(ends[0].radius_at(h), Some(r), "h {h}");
        let ball = if h >= r {
            r
        } else {
            (h * (2.0 * r - h)).sqrt()
        };
        assert_eq!(ends[1].radius_at(h), Some(ball), "h {h}");
        let bull = 2.0
            + if h >= 1.0 {
                1.0
            } else {
                (h * (2.0 - h)).sqrt()
            };
        assert_eq!(ends[2].radius_at(h), Some(bull), "h {h}");
    }
    // Where the profile rises, the profile at the radius is the height again.
    for c in [ends[1], ends[2], vbit(60.0, 0.2, 6.0)] {
        let top = c.profile(r).unwrap();
        for i in 1..300 {
            let h = top * f64::from(i) / 300.0;
            let z = c.profile(c.radius_at(h).unwrap()).unwrap();
            assert!((z - h).abs() <= 1e-9, "{c:?} h {h}: {z}");
        }
    }
    assert_eq!(ends[0].radius_at(-1.0), None);
    assert_eq!(Cutter::Bull { d: 6.0, r: 4.0 }.radius_at(1.0), None);
    assert_eq!(Cutter::Ball { d: f64::NAN }.radius_at(1.0), None);
}

#[test]
fn the_tool_cuts_up_to_its_flutes_only() {
    // A 90° V-bit of 6.35 mm: the flank ends 3.175 mm up, the flutes 10 mm up.
    let t = tool_with(vbit(90.0, 0.0, 6.35));
    assert_eq!(t.cutting_radius(0.0), Some(0.0));
    assert_eq!(t.cutting_radius(1.0), Some(1.0));
    assert_eq!(t.cutting_radius(3.175), Some(3.175));
    assert_eq!(t.cutting_radius(10.0), Some(3.175));
    assert_eq!(t.cutting_radius(10.0f64.next_up()), None);
    assert_eq!(t.cutting_radius(f64::NAN), None);
    // Flutes shorter than the flank: the widest cut is at the flute length.
    let mut short = t.clone();
    short.flute_length = 2.0;
    assert_eq!(short.cutting_radius(2.0), Some(2.0));
    assert_eq!(short.cutting_radius(2.5), None);
    // The end mills alike.
    let mut flat = t;
    flat.cutter = Cutter::Flat { d: 6.0 };
    assert_eq!(flat.cutting_radius(0.0), Some(3.0));
    assert_eq!(flat.cutting_radius(11.0), None);
}

#[test]
fn a_cone_keeps_its_angle_and_tip_with_another_diameter() {
    for c in cones(60.0, 0.2, 6.0) {
        let w = c.with_diameter(8.0);
        assert_eq!(w.diameter(), 8.0);
        assert_eq!(w.kind(), c.kind());
        assert_eq!(w.included_angle(), Some(60.0));
        assert_eq!(w.tip_diameter(), Some(0.2));
        // The same flank, longer.
        assert_eq!(w.profile(2.0), c.profile(2.0));
    }
}

#[test]
fn cone_tools_validate_their_fields() {
    for c in cones(90.0, 0.0, 6.35)
        .into_iter()
        .chain(cones(30.0, 0.2, 3.175))
        .chain(cones(179.9, 6.0, 6.35))
        .chain(cones(1.0, 0.1, 3.0))
    {
        assert_eq!(tool_with(c).validate(), Ok(()), "{c:?}");
    }
    let problem = |c: Cutter| {
        let e = tool_with(c).validate().unwrap_err();
        (e.field, e.message)
    };
    for (angle, tip, d, field) in [
        (90.0, 0.0, 0.0, "cutter.d"),
        (90.0, 0.0, f64::NAN, "cutter.d"),
        (90.0, 0.0, f64::INFINITY, "cutter.d"),
        (0.0, 0.0, 6.0, "cutter.angle"),
        (180.0, 0.0, 6.0, "cutter.angle"),
        (f64::NAN, 0.0, 6.0, "cutter.angle"),
        (-90.0, 0.0, 6.0, "cutter.angle"),
        (1e-320, 0.0, 6.0, "cutter.angle"),
        (90.0, -0.1, 6.0, "tip"),
        (90.0, 6.0, 6.0, "tip"),
        (90.0, f64::NAN, 6.0, "tip"),
        (90.0, f64::INFINITY, 6.0, "tip"),
    ] {
        for c in cones(angle, tip, d) {
            let tip_field = match c {
                Cutter::Engraver { .. } => "cutter.tip_flat",
                _ => "cutter.tip_d",
            };
            let want = if field == "tip" { tip_field } else { field };
            assert_eq!(problem(c).0, want, "{c:?}");
        }
    }
    assert_eq!(
        problem(vbit(180.0, 0.0, 6.0)).1,
        "must be the included angle in degrees, above 0 and below 180, is 180"
    );
    assert_eq!(
        problem(vbit(90.0, 6.0, 6.0)).1,
        "must be at least 0 (a sharp point) and below the body diameter cutter.d = 6, is 6"
    );
    assert!(
        problem(vbit(1e-320, 0.0, 6.0))
            .1
            .ends_with(" degrees is too narrow: the flank would have no finite height")
    );
    // A measured diameter is an end mill's: a cone's width comes from its angle and tip.
    for c in cones(60.0, 0.2, 6.0) {
        let mut t = tool_with(c);
        t.measured_d = Some(5.9);
        let e = t.validate().unwrap_err();
        assert_eq!(e.field, "measured_d");
        assert_eq!(
            e.to_string(),
            format!(
                "tool T3: measured_d: a {}'s cut width comes from its angle and tip, not a \
                 measured diameter: enter the measured angle and tip and leave measured_d empty",
                c.kind_name()
            )
        );
    }
}
