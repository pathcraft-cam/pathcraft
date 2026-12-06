//! A plain pocket skips its top levels that the setup's earlier operations cleared within its
//! tool's reach, and only those (`Cleared`, the module note).

use super::*;
use crate::material::Cut;
use crate::material::InProcess;
use std::sync::Arc;

/// The cut of a pocket over `curves` down to `bottom` with a flat tool of diameter `d`.
fn earlier(curves: Vec<Polyline>, bottom: f64, d: f64) -> Arc<Cut> {
    let mut c = ctx(curves);
    c.tool = tool(d);
    c.heights.bottom = Some(bottom);
    c.heights.step_down = Some(1.5);
    let p = plan(&pocket(PocketPattern::Offset, 0.4), &c).unwrap();
    Arc::new(Cut {
        op_pointer: "/setups/0/operations/0".into(),
        tool: c.tool,
        toolpath: p.toolpath,
    })
}

/// A pocket over `curves` down to `bottom` (step-down 1.5 mm, Ø6) as the setup's second
/// operation, after `cuts` when given.
fn second(curves: Vec<Polyline>, bottom: f64, cuts: Option<Vec<Arc<Cut>>>) -> Context {
    let mut c = ctx(curves);
    c.op_pointer = "/setups/0/operations/1".into();
    c.heights.bottom = Some(bottom);
    c.heights.step_down = Some(1.5);
    c.material = cuts.map(|cuts| Arc::new(InProcess::new(c.op_pointer.clone(), c.stock, cuts)));
    c
}

fn notes(p: &Plan) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::CLEARED_LEVELS)
        .collect()
}

fn levels_of(p: &Plan) -> Vec<f64> {
    let mut zs: Vec<f64> = Vec::new();
    for ch in &p.toolpath.chains {
        let z = ch.points.iter().map(|q| q.z).fold(f64::INFINITY, f64::min);
        if !zs.iter().any(|&w| (w - z).abs() < 1e-9) {
            zs.push(z);
        }
    }
    zs
}

/// 12-nested-pockets in small: a rectangle cleared to −3, then a circle in its middle to −8.
/// The circle's levels at −1.333 and −2.667 are air and go; the four below are the plain
/// pocket's own, and the first of them enters from the last skipped level.
#[test]
fn a_pocket_skips_the_levels_an_earlier_pocket_cleared() {
    let outer = earlier(vec![rect(0.0, 0.0, 60.0, 40.0)], -3.0, 6.0);
    for kind in [
        pocket(PocketPattern::Offset, 0.4),
        pocket(PocketPattern::Zigzag, 0.4),
        modulated(PocketPattern::Offset, 0.4),
    ] {
        let alone = plan(&kind, &second(vec![circle(30.0, 20.0, 8.0)], -8.0, None)).unwrap();
        let after = plan(
            &kind,
            &second(
                vec![circle(30.0, 20.0, 8.0)],
                -8.0,
                Some(vec![Arc::clone(&outer)]),
            ),
        )
        .unwrap();
        assert_eq!(levels_of(&alone).len(), 6);
        let kept = levels_of(&after);
        assert_eq!(kept.len(), 4, "{kind:?}: {kept:?}");
        assert!((kept[0] + 4.0).abs() < 1e-9, "{kept:?}");
        // The same chains as the plain pocket's from −4 down; only the entry height of the
        // first kept level's changes, to the last skipped level.
        let tail: Vec<&Chain> = alone
            .toolpath
            .chains
            .iter()
            .filter(|ch| ch.points.iter().all(|q| q.z < -3.0))
            .collect();
        assert_eq!(tail.len(), after.toolpath.chains.len());
        for (a, b) in tail.iter().zip(&after.toolpath.chains) {
            assert_eq!(a.points, b.points);
            assert_eq!(a.bends, b.bends);
            if b.points.iter().all(|q| (q.z + 4.0).abs() < 1e-9) {
                assert!(
                    (b.material_top + 8.0 / 3.0).abs() < 1e-9,
                    "{}",
                    b.material_top
                );
            } else {
                assert_eq!(a.material_top, b.material_top);
            }
        }
        let n = notes(&after);
        assert_eq!(n.len(), 1, "{:?}", after.diagnostics);
        assert_eq!(n[0].severity, Severity::Info);
        assert_eq!(n[0].pointer, "/setups/0/operations/1/heights");
        assert!(
            n[0].message
                .starts_with("region 0: 2 of 6 levels skipped (z = -1.333, -2.667)"),
            "{}",
            n[0].message
        );
        assert!(notes(&alone).is_empty());
    }
}

/// Material the earlier pocket left inside the reach, however thin, keeps its levels: the outer
/// rectangle stops 0.05 mm short of the inner one's wall.
#[test]
fn a_sliver_in_the_reach_keeps_every_level() {
    let inner = || vec![rect(10.0, 10.0, 50.0, 30.0)];
    let outer = earlier(vec![rect(0.0, 0.0, 49.95, 40.0)], -3.0, 6.0);
    let kind = pocket(PocketPattern::Offset, 0.4);
    let alone = plan(&kind, &second(inner(), -8.0, None)).unwrap();
    let after = plan(&kind, &second(inner(), -8.0, Some(vec![outer]))).unwrap();
    assert_eq!(alone.toolpath, after.toolpath);
    assert!(notes(&after).is_empty(), "{:?}", after.diagnostics);
}

/// Material in the region's corners that the round tool cannot reach does not keep a level:
/// a Ø10 pocket over a slightly larger rectangle left its corners, and the Ø6 pocket's reach
/// lies inside what it cleared.
#[test]
fn corners_outside_the_reach_do_not_keep_a_level() {
    let inner = || vec![rect(10.0, 10.0, 50.0, 30.0)];
    let outer = earlier(vec![rect(9.0, 9.0, 51.0, 31.0)], -3.0, 10.0);
    let kind = pocket(PocketPattern::Offset, 0.4);
    let after = plan(&kind, &second(inner(), -8.0, Some(vec![outer]))).unwrap();
    assert_eq!(levels_of(&after).len(), 4, "{:?}", after.diagnostics);
}

/// A pocket whose regions the earlier operations cleared to its bottom cuts nothing, with a
/// warning, not an error.
#[test]
fn a_cleared_pocket_warns_and_cuts_nothing() {
    let outer = earlier(vec![rect(0.0, 0.0, 60.0, 40.0)], -8.0, 6.0);
    let p = plan(
        &pocket(PocketPattern::Offset, 0.4),
        &second(vec![circle(30.0, 20.0, 8.0)], -5.0, Some(vec![outer])),
    )
    .unwrap();
    assert!(p.toolpath.chains.is_empty());
    let w: Vec<&Diagnostic> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::NOTHING_TO_CUT)
        .collect();
    assert_eq!(w.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(w[0].severity, Severity::Warning);
    assert_eq!(w[0].pointer, "/setups/0/operations/1/heights/bottom");
    assert!(notes(&p)[0].message.contains("4 of 4 levels skipped"));
}

/// An earlier tool with a shank narrower than its cutter, or an earlier cut the material
/// cannot be read from, turns the skipping off: every level is cut, with an info saying why.
#[test]
fn a_necked_tool_or_an_unreadable_section_cuts_every_level() {
    let kind = pocket(PocketPattern::Offset, 0.4);
    let inner = || vec![circle(30.0, 20.0, 8.0)];
    let alone = plan(&kind, &second(inner(), -8.0, None)).unwrap();

    let outer = earlier(vec![rect(0.0, 0.0, 60.0, 40.0)], -3.0, 6.0);
    let necked = Arc::new(Cut {
        tool: Tool {
            shank_d: 4.0,
            ..outer.tool.clone()
        },
        ..(*outer).clone()
    });
    let p = plan(&kind, &second(inner(), -8.0, Some(vec![necked]))).unwrap();
    assert_eq!(p.toolpath, alone.toolpath);
    let n = notes(&p);
    assert_eq!(n.len(), 1);
    assert!(
        n[0].message
            .contains("T1 (flat) of /setups/0/operations/0 has a shank narrower"),
        "{}",
        n[0].message
    );

    // A point that is not a number: the material model refuses the cut.
    let mut bad = (*outer).clone();
    bad.toolpath.chains[0].points[0].x = f64::NAN;
    let p = plan(&kind, &second(inner(), -8.0, Some(vec![Arc::new(bad)]))).unwrap();
    assert_eq!(p.toolpath, alone.toolpath);
    let n = notes(&p);
    assert_eq!(n.len(), 1, "{:?}", p.diagnostics);
    assert!(
        n[0].message.starts_with(
            "every level from region 0 on is cut: the material the earlier operations left \
             could not be read at z = "
        ),
        "{}",
        n[0].message
    );
}

/// No earlier cut reaches the top level: nothing is read, nothing is skipped.
#[test]
fn a_pocket_below_no_earlier_cut_reads_no_section() {
    let shallow = earlier(vec![rect(0.0, 0.0, 60.0, 40.0)], -0.5, 6.0);
    let kind = pocket(PocketPattern::Offset, 0.4);
    let mut c = second(vec![circle(30.0, 20.0, 8.0)], -8.0, Some(vec![shallow]));
    let alone = plan(&kind, &second(vec![circle(30.0, 20.0, 8.0)], -8.0, None)).unwrap();
    // The top level is −1.333, below the earlier cut's −0.5.
    let near = pathcraft_geom::Aabb2 {
        min: Vec2::new(22.0, 12.0),
        max: Vec2::new(38.0, 28.0),
    };
    assert!(Cleared::new(&c, UnitVec3::Z, &[-1.0 - 1.0 / 3.0], near, &mut Vec::new()).is_none());
    c.heights.step_down = Some(1.5);
    let p = plan(&kind, &c).unwrap();
    assert_eq!(p.toolpath, alone.toolpath);
    assert!(notes(&p).is_empty());
}

/// Only the earlier moves that can reach into the pocket's box are kept, split into runs; the
/// material they leave is the full cut's inside the box (and holds more outside it).
#[test]
fn near_moves_keep_the_material_inside_the_box() {
    let outer = earlier(vec![rect(0.0, 0.0, 60.0, 40.0)], -3.0, 6.0);
    let near = pathcraft_geom::Aabb2 {
        min: Vec2::new(40.0, 25.0),
        max: Vec2::new(55.0, 35.0),
    };
    let kept = near_moves(&outer, near).unwrap();
    let moves = |c: &Cut| -> usize {
        c.toolpath
            .chains
            .iter()
            .map(|ch| ch.points.len().saturating_sub(1))
            .sum()
    };
    assert!(
        moves(&kept) < moves(&outer) / 2,
        "{} of {}",
        moves(&kept),
        moves(&outer)
    );
    assert!(kept.toolpath.chains.len() >= outer.toolpath.chains.len());
    for ch in &kept.toolpath.chains {
        assert!(ch.bends.is_empty() || ch.bends.len() + 1 == ch.points.len());
        assert!(ch.feed_scale.is_empty());
    }
    let stock = ctx(Vec::new()).stock;
    let full = InProcess::new("/op", stock, vec![Arc::clone(&outer)]);
    let part = InProcess::new("/op", stock, vec![Arc::new(kept)]);
    let window = vec![
        regions_from_loops(&[rect(near.min.x, near.min.y, near.max.x, near.max.y)])
            .unwrap()
            .remove(0),
    ];
    let inside = |m: &InProcess| -> f64 {
        let s = m.regions_at(UnitVec3::Z, -2.0, 0.01).unwrap();
        let out = pathcraft_geom::difference(&s, &window, OffsetLimits::default()).unwrap();
        pathcraft_geom::difference(&s, &out, OffsetLimits::default())
            .unwrap()
            .iter()
            .map(Region::area)
            .sum()
    };
    let area = |m: &InProcess| -> f64 {
        m.regions_at(UnitVec3::Z, -2.0, 0.01)
            .unwrap()
            .iter()
            .map(Region::area)
            .sum()
    };
    assert!(
        (inside(&full) - inside(&part)).abs() < 1e-6,
        "{} {}",
        inside(&full),
        inside(&part)
    );
    assert!(area(&part) > area(&full) + 100.0);
    // A box no move comes near keeps nothing.
    let far = pathcraft_geom::Aabb2 {
        min: Vec2::new(100.0, 100.0),
        max: Vec2::new(105.0, 105.0),
    };
    assert!(near_moves(&outer, far).is_none());
}

/// Past `MAX_CLEARED_MOVES` earlier moves near the regions the check reads nothing and every
/// level is cut, with an info that gives the count.
#[test]
fn too_many_earlier_moves_cut_every_level() {
    let kind = pocket(PocketPattern::Offset, 0.4);
    let inner = || vec![circle(30.0, 20.0, 8.0)];
    let alone = plan(&kind, &second(inner(), -8.0, None)).unwrap();
    let outer = earlier(vec![rect(0.0, 0.0, 60.0, 40.0)], -3.0, 6.0);
    // The moves near the circle's box are the ones counted.
    let near = pathcraft_geom::Aabb2 {
        min: Vec2::new(22.0, 12.0),
        max: Vec2::new(38.0, 28.0),
    };
    let n: usize = near_moves(&outer, near)
        .unwrap()
        .toolpath
        .chains
        .iter()
        .map(|ch| ch.points.len().saturating_sub(1).max(1))
        .sum();
    let copies = MAX_CLEARED_MOVES / n + 1;
    let many = vec![Arc::clone(&outer); copies];
    let p = plan(&kind, &second(inner(), -8.0, Some(many))).unwrap();
    assert_eq!(p.toolpath, alone.toolpath);
    let notes = notes(&p);
    assert_eq!(notes.len(), 1, "{:?}", p.diagnostics);
    assert!(
        notes[0].message.starts_with("every level is cut: ")
            && notes[0]
                .message
                .contains(&format!("more than the {MAX_CLEARED_MOVES}")),
        "{}",
        notes[0].message
    );
}
