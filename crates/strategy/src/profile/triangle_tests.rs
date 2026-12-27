//! Triangular tabs (D149): below the tab top every level is one round of the loop that climbs
//! and descends each tab's flanks at feed, with the tip on the triangle; a flank steeper than
//! the tool may ramp is refused.

use super::tests::circle;
use super::tests::ctx;
use super::tests::rect;
use super::*;
use crate::Bend;
use crate::plan;
use pathcraft_geom::Vec3;
use pathcraft_job::OpKind;

const TAB_TOP: f64 = -4.0;

fn triangles(count: u32, width: f64, height: f64) -> OpKind {
    OpKind::Profile(Profile {
        isolation: None,
        side: ProfileSide::Outside,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count,
            width,
            height,
            shape: TabShape::Triangle,
        }),
    })
}

/// The length of the move from `a` to `b` in the plane (an arc's own length).
fn plane_length(a: Vec3, b: Vec3, bend: Option<&Bend>) -> f64 {
    match bend {
        Some(Bend::Arc { center, ccw }) => {
            let (r0, r1) = (a.xy() - center.xy(), b.xy() - center.xy());
            let turn = if *ccw {
                m::atan2(r1.y, r1.x) - m::atan2(r0.y, r0.x)
            } else {
                m::atan2(r0.y, r0.x) - m::atan2(r1.y, r1.x)
            };
            turn.rem_euclid(2.0 * m::PI) * r0.length()
        }
        _ => (b.xy() - a.xy()).length(),
    }
}

/// The lowest height of a chain: its level.
fn level(c: &Chain) -> f64 {
    c.points.iter().map(|p| p.z).fold(f64::INFINITY, f64::min)
}

/// Checks the levels of a plan of `count` triangular tabs `width` wide and 2 mm high, on a
/// profile from 0 to -6 in steps of 1.5 (the tab top -4 a level of its own): one round per
/// level, each below the tab top rising along `count` flanks to the tab top and down again,
/// no move steeper than the flank (within what the loop's linearisation, on which `width` is
/// measured, differs from the arcs cut), the rising length per tab what the level leaves of a
/// flank.
fn check(p: &Plan, count: usize, width: f64) {
    let chains = &p.toolpath.chains;
    let levels: Vec<f64> = chains.iter().map(level).collect();
    assert_eq!(levels.len(), 5, "{levels:?}");
    for (got, want) in levels.iter().zip([-1.5, -3.0, -4.0, -4.5, -6.0]) {
        assert!((got - want).abs() < 1e-9, "{levels:?}");
    }
    let slope = 2.0 * 2.0 / width;
    let start = chains[0].points[0].xy();
    for (c, z) in chains.iter().zip(&levels) {
        // A closed round, from the same place at every level.
        let (first, last) = (c.points[0], c.points[c.points.len() - 1]);
        assert!((first.xy() - start).length() < 1e-6);
        assert!((first.xy() - last.xy()).length() < 1e-6);
        assert!((first.z - z).abs() < 1e-9 && (last.z - z).abs() < 1e-9);
        assert!(c.enters_material);
        let mut rising = 0.0;
        let mut falling = 0.0;
        let mut apexes = 0;
        for (k, w) in c.points.windows(2).enumerate() {
            let len = plane_length(w[0], w[1], c.bends.get(k));
            let dz = w[1].z - w[0].z;
            assert!(
                dz.abs() <= slope * len * (1.0 + 1e-3) + 1e-9,
                "level {z}: move {k} rises {dz} over {len}"
            );
            assert!(w[1].z <= TAB_TOP.max(*z) + 1e-9 && w[1].z >= z - 1e-9);
            if dz > 1e-12 {
                rising += len;
            } else if dz < -1e-12 {
                falling += len;
            }
            if (w[1].z - TAB_TOP).abs() < 1e-9 && dz > 0.0 {
                apexes += 1;
            }
        }
        if *z < TAB_TOP - 1e-9 {
            // The flank stands (z + 6) / 2 of the way up at this level.
            let per_tab = (1.0 - (z + 6.0) / 2.0) * width / 2.0;
            assert_eq!(apexes, count, "level {z}");
            assert!(
                (rising / (count as f64 * per_tab) - 1.0).abs() < 1e-3,
                "{rising}"
            );
            assert!(
                (falling / (count as f64 * per_tab) - 1.0).abs() < 1e-3,
                "{falling}"
            );
            // The highest material at the entry is the tab top's.
            assert!(c.material_top >= TAB_TOP);
        } else {
            assert_eq!(rising, 0.0);
            assert_eq!(falling, 0.0);
        }
    }
}

/// Around a plate with straight sides the flanks are straight ramps.
#[test]
fn triangular_tabs_ride_their_flanks_on_a_straight_wall() {
    let p = plan(
        &triangles(4, 8.0, 2.0),
        &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]),
    )
    .unwrap();
    check(&p, 4, 8.0);
}

/// Around a disc the flanks follow the loop's arc: helical moves.
#[test]
fn triangular_tabs_on_an_arc_are_helices() {
    let p = plan(
        &triangles(3, 8.0, 2.0),
        &ctx(vec![circle(20.0, 10.0, 10.0)]),
    )
    .unwrap();
    check(&p, 3, 8.0);
    let helices: usize = p
        .toolpath
        .chains
        .iter()
        .map(|c| {
            c.points
                .windows(2)
                .zip(&c.bends)
                .filter(|(w, b)| matches!(b, Bend::Arc { .. }) && (w[1].z - w[0].z).abs() > 1e-6)
                .count()
        })
        .sum();
    assert!(helices >= 2 * 3 * 2, "{helices}");
}

/// Rectangular tabs are cut as before: the stretches between them stop at every tab.
#[test]
fn rectangular_tabs_keep_their_stretches() {
    let mut k = triangles(4, 8.0, 2.0);
    if let OpKind::Profile(p) = &mut k {
        p.tabs = p.tabs.map(|t| Tabs {
            shape: TabShape::Rect,
            ..t
        });
    }
    let p = plan(&k, &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)])).unwrap();
    // Three levels of one round, two of four stretches.
    assert_eq!(p.toolpath.chains.len(), 3 + 2 * 4);
    assert!(
        p.toolpath
            .chains
            .iter()
            .all(|c| c.points.iter().all(|q| (q.z - c.points[0].z).abs() < 1e-12))
    );
}

/// A flank steeper than the tool's ramp limit is refused at `tabs/shape`, naming both angles;
/// one at most as steep is cut.
#[test]
fn a_flank_steeper_than_the_ramp_limit_is_refused() {
    let parts = vec![rect(0.0, 0.0, 40.0, 20.0)];
    let mut c = ctx(parts.clone());
    c.tool.max_ramp_angle = Some(20.0);
    // atan(2 * 2 / 8) = 26.565°.
    let e = plan(&triangles(4, 8.0, 2.0), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(
        e.pointer.ends_with("/kind/profile/tabs/shape"),
        "{}",
        e.pointer
    );
    assert!(e.message.contains("26.565°"), "{}", e.message);
    assert!(e.message.contains("(20°"), "{}", e.message);
    // atan(2 * 2 / 12) = 18.435°.
    let p = plan(&triangles(2, 12.0, 2.0), &c).unwrap();
    check(&p, 2, 12.0);
    // A tool that does not cut at its centre and states no ramp angle ramps at 0°.
    let mut c = ctx(parts);
    c.tool.center_cutting = false;
    let e = plan(&triangles(2, 12.0, 2.0), &c).unwrap_err();
    assert!(
        e.pointer.ends_with("/kind/profile/tabs/shape"),
        "{}",
        e.pointer
    );
    assert!(e.message.contains("(0°"), "{}", e.message);
}

/// The check measures the flanks the tool cuts, not the width asked for: around a disc a flank
/// along the arc is a little shorter than along the linearised loop `width` is measured on, so
/// a ramp limit of exactly the nominal angle refuses it; on a straight wall it is cut.
#[test]
fn the_ramp_check_measures_the_flanks_cut() {
    let nominal = m::atan2(2.0 * 2.0, 8.0).to_degrees();
    let mut c = ctx(vec![circle(20.0, 10.0, 10.0)]);
    c.tool.max_ramp_angle = Some(nominal);
    let e = plan(&triangles(3, 8.0, 2.0), &c).unwrap_err();
    assert!(
        e.pointer.ends_with("/kind/profile/tabs/shape"),
        "{}",
        e.pointer
    );
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.tool.max_ramp_angle = Some(nominal + 1e-9);
    let p = plan(&triangles(4, 8.0, 2.0), &c).unwrap();
    check(&p, 4, 8.0);
    // No move of the plan is steeper than the limit.
    let limit = m::tan((nominal + 1e-9).to_radians());
    for ch in &p.toolpath.chains {
        for (k, w) in ch.points.windows(2).enumerate() {
            let len = plane_length(w[0], w[1], ch.bends.get(k));
            assert!((w[1].z - w[0].z).abs() <= limit * len + 1e-12);
        }
    }
}

/// Triangular tabs are planned for flat end mills only (D150): another cutter is refused at
/// `tabs/shape`, by name.
#[test]
fn triangular_tabs_need_a_flat_end_mill() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.tool.cutter = pathcraft_tool::Cutter::Ball { d: 6.0 };
    let e = plan(&triangles(4, 8.0, 2.0), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(
        e.pointer.ends_with("/kind/profile/tabs/shape"),
        "{}",
        e.pointer
    );
    assert!(e.message.contains("T1"), "{}", e.message);
}
