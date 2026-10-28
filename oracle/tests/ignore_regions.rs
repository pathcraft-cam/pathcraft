//! Declared ignore regions (oracle.md §2, step 4): a profile's holding tab is intended leftover,
//! excused exactly where and as high as the job declares it, and nothing beside or above it.
//! A synthetic 6 mm slot along a plate wall with one tab, cut in two levels, declared as polygons
//! and as the oracle's exact tab shape.

mod common;
use common::*;
use pathcraft_geom::m;
use pathcraft_oracle::IgnoreRegion;
use pathcraft_oracle::RegionShape;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;

/// Tool centre line of the slot (the wall is y = 10; 0.001 mm wall margin).
const YC: f64 = 13.001;
const R: f64 = 3.0;
/// The tab span along the tool centre, and its top.
const X0: f64 = 17.0;
const X1: f64 = 23.0;
const TOP: f64 = -8.0;

/// The plate 0..40 × 0..10 mm, 10 mm high, in stock 6 mm wider: the slot y 10..16 is waste.
fn tab_input() -> pathcraft_oracle::VerifyInput {
    input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 10.0, 0.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 16.0, 0.0),
    )
}

/// The slot cut to the tab top along its whole length, then to the bottom on both sides of the
/// tab: the second stretch runs from x = 44 back to `right_end`, the first from `left_end` to
/// x = -4. `tab_z` is the level of the first pass (the tab's top as cut).
fn tab_program(tab_z: f64, right_end: f64, left_end: f64) -> Vec<String> {
    program(&[
        format!("G0 X-4 Y{}", f(YC)),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f(tab_z)),
        "G1 X44 F1000".to_owned(),
        "G1 Z-10 F300".to_owned(),
        format!("G1 X{} F1000", f(right_end)),
        format!("G1 Z{} F300", f(tab_z)),
        format!("G1 X{} F1000", f(left_end)),
        "G1 Z-10 F300".to_owned(),
        "G1 X-4 F1000".to_owned(),
        "G1 Z1 F300".to_owned(),
    ])
}

/// The exact tab of the span X0..X1: the slot band over it minus the discs the tool cuts at the
/// ends of the neighbouring stretches. The span is 2R long, so the discs touch on the centre line
/// and the tab is two pieces, one on each side. Each disc arc is a polygon whose edges stay
/// outside the disc (vertices at R / cos(step / 2)), so the regions lie inside the true tab.
fn exact_tab(top: f64) -> Vec<IgnoreRegion> {
    let steps = 90;
    let step = std::f64::consts::FRAC_PI_2 / steps as f64;
    let rho = R / m::cos(step / 2.0);
    let arc = |cx: f64, a0: f64, sign: f64| -> Vec<[f64; 2]> {
        (0..=steps)
            .map(|k| {
                let a = a0 + sign * step * k as f64;
                let r = if k == 0 || k == steps { R } else { rho };
                [cx + r * m::cos(a), YC + r * m::sin(a)]
            })
            .collect()
    };
    use std::f64::consts::{FRAC_PI_2, PI};
    // Wall side: along y = YC − R from X0 to X1, up the disc at X1 to the centre line, down the
    // disc at X0.
    let mut low = arc(X1, -FRAC_PI_2, -1.0); // (X1, YC−R) → (X1−R, YC)
    low.extend(arc(X0, 0.0, -1.0).into_iter().skip(1)); // (X0+R, YC) → (X0, YC−R)
    // Outer side, mirrored.
    let mut high = arc(X0, FRAC_PI_2, -1.0); // (X0, YC+R) → (X0+R, YC)
    high.extend(arc(X1, PI, -1.0).into_iter().skip(1)); // (X1−R, YC) → (X1, YC+R)
    vec![
        IgnoreRegion {
            shape: RegionShape::Polygon(low),
            top: Some(top),
        },
        IgnoreRegion {
            shape: RegionShape::Polygon(high),
            top: Some(top),
        },
    ]
}

/// The same tab as the oracle's exact tab shape: within R of the span, farther than R from its
/// ends.
fn tab_shape(top: f64) -> Vec<IgnoreRegion> {
    vec![IgnoreRegion {
        shape: RegionShape::Tab {
            span: vec![[X0, YC], [20.0, YC], [X1, YC]],
            radius: R,
        },
        top: Some(top),
    }]
}

/// Both ways of declaring the tab.
fn tab_regions(top: f64) -> [Vec<IgnoreRegion>; 2] {
    [exact_tab(top), tab_shape(top)]
}

fn run(lines: &[String], regions: Vec<IgnoreRegion>) -> Report {
    let mut inp = tab_input();
    inp.expect.ignore_regions = regions;
    let r = pathcraft_oracle::verify(&text(lines), &inp);
    assert!(r.pass, "{:?}", r.blocking().collect::<Vec<_>>());
    r
}

#[test]
fn a_declared_tab_is_intended_leftover_and_counts_as_covered() {
    let lines = tab_program(TOP, X1, X0);
    let plain = run(&lines, vec![]);
    assert!(plain.count(code::UNEXPECTED_LEFTOVER) >= 1);
    assert!(plain.metrics.coverage_pct < 100.0);
    assert!((plain.metrics.max_leftover_mm - 2.0).abs() < 1e-3);

    for regions in tab_regions(TOP) {
        let r = run(&lines, regions);
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{:?}",
            r.with_code(code::UNEXPECTED_LEFTOVER).collect::<Vec<_>>()
        );
        // Reported, never hidden, with its area.
        assert!(r.count(code::IGNORED_LEFTOVER) >= 1);
        assert!(r.metrics.ignored_leftover_area_mm2 > 1.0);
        // With its height above the floor: the 2 mm tab, not 0 above its own top.
        for f in r.with_code(code::IGNORED_LEFTOVER) {
            assert!((f.value.unwrap() - 2.0).abs() < 1e-3, "{f:?}");
        }
        assert_eq!(r.metrics.coverage_pct, 100.0);
        assert_eq!(r.metrics.max_leftover_mm, 0.0);
    }
}

#[test]
fn a_stretch_cut_short_beside_a_tab_is_still_reported() {
    // The stretch right of the tab stops 0.3 mm early, the one left of it 0.3 mm early too:
    // material just outside the tab, which the tab region does not excuse.
    for (right, left) in [(X1 + 0.3, X0), (X1, X0 - 0.3)] {
        for regions in tab_regions(TOP) {
            let r = run(&tab_program(TOP, right, left), regions.clone());
            assert!(
                r.count(code::UNEXPECTED_LEFTOVER) >= 1,
                "{right} {left}: the miss beside the tab is not reported"
            );
            assert!(r.metrics.coverage_pct < 100.0);
            let l = r.with_code(code::UNEXPECTED_LEFTOVER).next().unwrap();
            let at = l.at.unwrap();
            assert!(!regions.iter().any(|t| t.contains(at[0], at[1])), "{at:?}");
        }
    }
}

#[test]
fn a_tab_higher_than_declared_is_reported_just_past_the_slack() {
    // slack = scallop_max 0.01 + tol.leftover 0.02 = 0.03 mm above the declared top.
    for regions in tab_regions(TOP) {
        let ok = run(&tab_program(TOP + 0.025, X1, X0), regions.clone());
        assert_eq!(ok.count(code::UNEXPECTED_LEFTOVER), 0);
        assert_eq!(ok.metrics.coverage_pct, 100.0);

        let r = run(&tab_program(TOP + 0.035, X1, X0), regions);
        assert!(r.count(code::UNEXPECTED_LEFTOVER) >= 1);
        assert_eq!(r.count(code::IGNORED_LEFTOVER), 0);
        assert!(r.metrics.coverage_pct < 100.0);
        // Measured from the region's top, not from the floor below it.
        assert!(
            (r.metrics.max_leftover_mm - 0.035).abs() < 1e-3,
            "{}",
            r.metrics.max_leftover_mm
        );
    }
}

#[test]
fn an_ignore_region_must_be_finite_and_well_formed() {
    let lines = tab_program(TOP, X1, X0);
    for bad in [
        IgnoreRegion::rect(0.0, 0.0, f64::NAN, 1.0, None),
        IgnoreRegion::rect(0.0, 0.0, 1.0, 1.0, Some(f64::INFINITY)),
        IgnoreRegion {
            shape: RegionShape::Polygon(vec![[0.0, 0.0], [1.0, 1.0]]),
            top: None,
        },
        IgnoreRegion {
            shape: RegionShape::Tab {
                span: vec![[0.0, 0.0]],
                radius: 3.0,
            },
            top: None,
        },
        IgnoreRegion {
            shape: RegionShape::Tab {
                span: vec![[0.0, 0.0], [6.0, 0.0]],
                radius: 0.0,
            },
            top: None,
        },
        IgnoreRegion {
            shape: RegionShape::Tab {
                span: vec![[0.0, 0.0], [6.0, f64::NAN]],
                radius: 3.0,
            },
            top: None,
        },
    ] {
        let mut inp = tab_input();
        inp.expect.ignore_regions = vec![bad];
        let r = pathcraft_oracle::verify(&text(&lines), &inp);
        assert!(!r.pass);
        assert!(r.count(code::INVALID_INPUT) >= 1);
    }
}
