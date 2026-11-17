use super::*;
use crate::engagement::EngagedArc;
use crate::engagement::Engagement;
use pathcraft_geom::Polyline;
use pathcraft_geom::Segment;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;

const R: f64 = 4.0;
const TOL: f64 = 1e-9;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
    let outer = Polyline::new(
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .iter()
            .map(|&(x, y)| Vertex::line(v(x, y)))
            .collect(),
        true,
    )
    .unwrap();
    Region::new(outer, vec![]).unwrap()
}

fn chain(points: &[(f64, f64, f64)]) -> Chain {
    Chain {
        points: points.iter().map(|&(x, y, z)| Vec3::new(x, y, z)).collect(),
        bends: vec![],
        material_top: 0.0,
        enters_material: true,
        dwell: None,
        group: 0,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0; 2],
        line_room: [0.0; 2],
        feed_scale: Vec::new(),
        power: Vec::new(),
    }
}

fn sampling() -> Sampling {
    Sampling {
        spacing: 0.25,
        max_samples: 100_000,
    }
}

fn scales_of(material: &[Region], c: &Chain, stepover: f64) -> Scales {
    let nominal = nominal_engagement(stepover).unwrap();
    modulate(c, UnitVec3::Z, material, R, nominal, sampling())
        .unwrap()
        .0
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOL
}

#[test]
fn the_nominal_engagement_and_the_chip_ratio_follow_the_geometry() {
    // a = s·d = 2s·r: a quarter of the diameter is half the radius, 60°.
    assert!(close(nominal_engagement(0.25).unwrap(), m::PI / 3.0));
    assert!(close(nominal_engagement(0.5).unwrap(), m::PI / 2.0));
    assert!(close(nominal_engagement(1.0).unwrap(), m::PI));
    assert!(close(nominal_engagement(2.5).unwrap(), m::PI));
    assert!(close(chip_ratio(m::PI / 6.0), 0.5));
    assert_eq!(chip_ratio(m::PI / 2.0), 1.0);
    assert_eq!(chip_ratio(m::PI), 1.0);
    assert_eq!(chip_ratio(0.0), 0.0);
    assert_eq!(chip_ratio(f64::NAN), 0.0);
    // From the arcs: one that reaches the side equals Bae's rule, one ahead of the tool that
    // contains the direction is 1, one ahead off the direction is cos of its nearer end.
    let sample = |arcs: Vec<(f64, f64)>| Sample {
        move_index: 0,
        t: 0.0,
        distance: 0.0,
        centre: v(0.0, 0.0),
        direction: v(0.0, 1.0),
        engagement: Engagement {
            angle: arcs.iter().map(|(a, b)| b - a).sum(),
            arcs: arcs
                .into_iter()
                .map(|(from, to)| EngagedArc { from, to })
                .collect(),
        },
    };
    let up = m::PI / 2.0;
    let phi = 0.7;
    let side = sample(vec![(up + m::PI / 2.0 - phi, up + m::PI / 2.0)]);
    assert!(close(sample_chip_ratio(&side).unwrap(), m::sin(phi)));
    assert_eq!(
        sample_chip_ratio(&sample(vec![(up - 0.3, up + 0.2)])),
        Some(1.0)
    );
    let ahead = sample(vec![(up + 0.2, up + 0.5)]);
    assert!(close(sample_chip_ratio(&ahead).unwrap(), m::cos(0.2)));
    // Two thin arcs at both sides: the chip is that of the thicker one.
    let both = sample(vec![
        (up - m::PI / 2.0, up - 1.2),
        (up + 1.3, up + m::PI / 2.0),
    ]);
    assert!(close(sample_chip_ratio(&both).unwrap(), m::cos(1.2)));
    assert_eq!(sample_chip_ratio(&sample(vec![])), Some(0.0));
}

/// A straight cut along +x at radial depth a: the material lies on the left from y = r − a on,
/// so the engaged arc runs from the side over arccos(1 − a/r). Its scale is
/// sin φ_nom / sin φ (at most 1 for φ ≥ 90°), within the bounds; a slot gives sin φ_nom.
#[test]
fn straight_cuts_scale_by_the_chip_at_their_radial_depth() {
    let c = chain(&[(-20.0, 0.0, -1.0), (20.0, 0.0, -1.0)]);
    for stepover in [0.1, 0.25, 0.4, 0.5] {
        let nominal = chip_ratio(nominal_engagement(stepover).unwrap());
        for a in [0.05, 0.5, 1.0, 2.0, 3.0, 3.2, 4.0, 6.0] {
            let material = [rect(-60.0, R - a, 60.0, 60.0)];
            let s = scales_of(&material, &c, stepover);
            let phi = m::acos((1.0 - a / R).max(-1.0));
            let want = (nominal / chip_ratio(phi)).clamp(MIN_SCALE, MAX_SCALE);
            assert_eq!(s.scales.len(), 1);
            assert!(
                (s.scales[0] - want).abs() <= 1e-9,
                "s {stepover}, a {a}: {} vs {want}",
                s.scales[0]
            );
            assert!((s.chip[0] - chip_ratio(phi)).abs() <= 1e-9);
            let bound = nominal / chip_ratio(phi) > MAX_SCALE;
            assert_eq!(s.at_max.moves, usize::from(bound), "s {stepover}, a {a}");
        }
        // At the nominal depth itself: the cut feed.
        let a = stepover * 2.0 * R;
        let s = scales_of(&[rect(-60.0, R - a, 60.0, 60.0)], &c, stepover);
        assert!((s.scales[0] - 1.0).abs() <= 1e-9, "s {stepover}: {:?}", s);
        // A slot through the plate: sin φ_nom (1 from a stepover of half the diameter on).
        let s = scales_of(&[rect(-60.0, -60.0, 60.0, 60.0)], &c, stepover);
        let want = m::sin(nominal_engagement(stepover).unwrap().min(m::PI / 2.0));
        assert!((s.scales[0] - want).abs() <= 1e-9, "s {stepover}: {s:?}");
        assert_eq!(s.chip, [1.0]);
    }
}

/// The inside corner of an offset pocket: the previous loop ran at radial depth a inside the
/// current one. Arriving at the corner, the tool engages π/2 + arccos(1 − a/r), the direction
/// of travel included, so the move into the corner slows to sin φ_nom; the leg leaving it cuts
/// at the nominal depth again and keeps the cut feed (Bae et al., the corner of a pocket).
#[test]
fn an_inside_corner_of_an_offset_pocket_slows_by_the_nominal_chip_ratio() {
    let plate = [rect(-60.0, -60.0, 60.0, 60.0)];
    for stepover in [0.1, 0.25, 0.4] {
        let a = stepover * 2.0 * R;
        let before: Vec<Segment> = [v(-a, -40.0), v(-a, -a), v(-40.0, -a)]
            .windows(2)
            .map(|w| Segment {
                a: w[0],
                b: w[1],
                bulge: 0.0,
            })
            .collect();
        let (_, material) = engagement::along_removing(&plate, &before, R, sampling()).unwrap();
        let c = chain(&[(0.0, -30.0, -1.0), (0.0, 0.0, -1.0), (-30.0, 0.0, -1.0)]);
        let s = scales_of(&material, &c, stepover);
        let factor = 2.0 * (stepover * (1.0 - stepover)).sqrt();
        assert!(
            (s.scales[0] - factor).abs() <= 1e-9,
            "s {stepover}: {} vs {factor}",
            s.scales[0]
        );
        assert!((s.scales[1] - 1.0).abs() <= 1e-9, "s {stepover}: {s:?}");
        assert_eq!(s.chip[0], 1.0);
        assert_eq!((s.at_min, s.at_max), (Bound::default(), Bound::default()));
    }
}

#[test]
fn the_bounds_bind_and_say_where() {
    let c = chain(&[
        (-20.0, 0.0, -1.0),
        (0.0, 0.0, -1.0),
        // Along the tool axis: no samples, the cut feed.
        (0.0, 0.0, -2.0),
        (20.0, 0.0, -2.0),
        (40.0, 0.0, -2.0),
    ]);
    // Material only up to x = 10: a slot, then air.
    let material = [rect(-60.0, -60.0, 10.0 - R - 0.5, 60.0)];
    // A stepover of 1 % of the diameter: a slot asks for 0.199 of the cut feed.
    let s = scales_of(&material, &c, 0.01);
    assert_eq!(s.scales[0], MIN_SCALE);
    assert_eq!(s.scales[1], 1.0);
    assert_eq!(s.scales[2], MIN_SCALE, "{s:?}");
    assert_eq!(s.scales[3], MAX_SCALE);
    assert_eq!(
        s.at_min,
        Bound {
            moves: 2,
            first: Some(0)
        }
    );
    assert_eq!(
        s.at_max,
        Bound {
            moves: 1,
            first: Some(3)
        }
    );
    assert_eq!(s.chip[3], 0.0);
    // No material at all: every move with samples at the high bound.
    let s = scales_of(&[], &c, 0.4);
    assert_eq!(s.scales, [MAX_SCALE, 1.0, MAX_SCALE, MAX_SCALE]);
    assert_eq!(s.at_max.moves, 3);
    assert_eq!(s.at_min, Bound::default());
}

#[test]
fn the_material_after_the_chain_lacks_its_sweep() {
    let plate = [rect(-60.0, -60.0, 60.0, 60.0)];
    let c = chain(&[(-20.0, 0.0, -1.0), (20.0, 0.0, -1.0)]);
    let nominal = nominal_engagement(0.4).unwrap();
    let (_, after) = modulate(&c, UnitVec3::Z, &plate, R, nominal, sampling()).unwrap();
    let area: f64 = after.iter().map(Region::area).sum();
    let slot = 40.0 * 2.0 * R + m::PI * R * R;
    assert!((area - (120.0 * 120.0 - slot)).abs() < 1e-3, "{area}");
    // Measured again on what it left, a chain inside the slot cuts air; one to its end meets
    // the material beyond the end, a slot again.
    let inside = chain(&[(-20.0, 0.0, -1.0), (10.0, 0.0, -1.0)]);
    assert_eq!(scales_of(&after, &inside, 0.4).scales, [MAX_SCALE]);
    let k_nom = chip_ratio(nominal);
    assert!((scales_of(&after, &c, 0.4).scales[0] - k_nom).abs() < 1e-9);
}

#[test]
fn bad_input_is_an_error_not_a_guess() {
    for stepover in [f64::NAN, f64::INFINITY, 0.0, -0.5] {
        let e = nominal_engagement(stepover).unwrap_err();
        assert!(matches!(e, FeedError::BadStepover { .. }), "{e:?}");
        assert_eq!(e.code(), code::INVALID_VALUE);
    }
    let plate = [rect(-60.0, -60.0, 60.0, 60.0)];
    let c = chain(&[(-20.0, 0.0, -1.0), (20.0, 0.0, -1.0)]);
    for nominal in [f64::NAN, f64::NEG_INFINITY, 0.0, 4.0] {
        let e = modulate(&c, UnitVec3::Z, &plate, R, nominal, sampling()).unwrap_err();
        assert!(matches!(e, FeedError::BadNominal { .. }), "{e:?}");
        assert!(e.to_string().contains("nominal engagement"), "{e}");
        let p = Profile {
            samples: vec![],
            max: 0.0,
            max_at: None,
            skipped: vec![],
        };
        assert!(matches!(
            move_scales(&p, 1, nominal),
            Err(FeedError::BadNominal { .. })
        ));
    }
    let nominal = nominal_engagement(0.4).unwrap();
    // A coordinate that is not a number, a radius, a spacing, an axis.
    let nan = chain(&[(-20.0, 0.0, -1.0), (f64::NAN, 0.0, -1.0)]);
    let e = modulate(&nan, UnitVec3::Z, &plate, R, nominal, sampling()).unwrap_err();
    assert_eq!(e.code(), code::INVALID_VALUE);
    assert!(e.to_string().contains("not finite"), "{e}");
    for radius in [f64::NAN, 0.0] {
        let e = modulate(&c, UnitVec3::Z, &plate, radius, nominal, sampling()).unwrap_err();
        assert_eq!(e.code(), code::INVALID_VALUE);
    }
    let bad = Sampling {
        spacing: f64::NAN,
        max_samples: 10,
    };
    assert!(modulate(&c, UnitVec3::Z, &plate, R, nominal, bad).is_err());
    let few = Sampling {
        spacing: 0.25,
        max_samples: 10,
    };
    let e = modulate(&c, UnitVec3::Z, &plate, R, nominal, few).unwrap_err();
    assert_eq!(e.code(), code::TOO_LARGE);
    let tilted = UnitVec3::new(Vec3::new(1.0, 0.0, 1.0)).unwrap();
    let e = modulate(&c, tilted, &plate, R, nominal, sampling()).unwrap_err();
    assert_eq!(e.code(), code::UNSUPPORTED_AXIS_MODE);
    // A profile that does not belong to the chain, or holds a sample that is not a number.
    let moves = engagement::chain_moves(&c, UnitVec3::Z).unwrap();
    let mut p = engagement::along(&plate, &moves, R, sampling()).unwrap();
    let e = move_scales(&p, 0, nominal).unwrap_err();
    assert!(matches!(e, FeedError::BadProfile { .. }), "{e:?}");
    p.samples[3].direction = v(f64::NAN, 1.0);
    let e = move_scales(&p, 1, nominal).unwrap_err();
    assert!(matches!(e, FeedError::BadProfile { .. }), "{e:?}");
    p.samples[3].direction = v(1.0, 0.0);
    p.samples[3].engagement.arcs = vec![EngagedArc {
        from: f64::NAN,
        to: 0.0,
    }];
    assert!(move_scales(&p, 1, nominal).is_err());
}
