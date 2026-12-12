//! A waterline limited to selected faces (M2h.12, `faces`).

use super::faces::BAND_MIN;
use super::faces::Selected;
use super::faces::Touch;
use super::faces::band;
use super::tests::Builder;
use super::tests::assert_safe_and_tight;
use super::tests::ctx;
use super::tests::pocket_with_island;
use super::tests::step;
use super::tests::stock;
use super::tests::v3;
use super::*;
use pathcraft_geom::UnitVec3;
use pathcraft_job::Heights;
use std::collections::BTreeSet;
use std::sync::Arc;

// The faces of `pocket_with_island` (a 40 mm block, 10 high, with a pocket from 9 mm out to
// the floor at 4 and an island 3 mm out up to 8; its walls slope over 1 mm).
const OUTER_TOP: u32 = 0;
const POCKET_WALL: u32 = 1;
const FLOOR: u32 = 2;
const ISLAND_WALL: u32 = 3;
const ISLAND_TOP: u32 = 4;
const SIDES: u32 = 5;
const BOTTOM: u32 = 6;

/// The face of each triangle of `pocket_with_island`, by where it lies.
fn faces_of(part: &Mesh) -> Arc<[Option<u32>]> {
    part.triangles()
        .iter()
        .enumerate()
        .map(|(t, _)| {
            let [a, b, c] = part.triangle(t).unwrap();
            let n = (b - a).cross(c - a);
            let m = (a + b + c) * (1.0 / 3.0);
            let r = m.x.abs().max(m.y.abs());
            let flat = n.x == 0.0 && n.y == 0.0;
            Some(if n.z < 0.0 && flat {
                BOTTOM
            } else if r > 19.99 || (!flat && n.z == 0.0) {
                SIDES
            } else if flat && m.z == 10.0 {
                OUTER_TOP
            } else if flat && m.z == 8.0 {
                ISLAND_TOP
            } else if flat && m.z == 4.0 {
                FLOOR
            } else if r > 6.0 {
                POCKET_WALL
            } else {
                ISLAND_WALL
            })
        })
        .collect()
}

/// A context selecting `faces` of `part` for a flat end mill of diameter 4.
fn selecting(part: &Mesh, faces: &[u32], heights: Heights) -> Context {
    let mut c = ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, heights);
    c.select = Selection::Faces(faces.to_vec());
    c.faces = Some(faces_of(part));
    c
}

/// The largest distance in the plane (Chebyshev, the part's square symmetry) of the plan's
/// points from the centre, and the smallest.
fn spread(plan: &Plan) -> (f64, f64) {
    let r = |p: &Vec3| p.x.abs().max(p.y.abs());
    let pts = plan.toolpath.chains.iter().flat_map(|c| c.points.iter());
    pts.fold((0.0, f64::INFINITY), |(hi, lo), p| {
        (hi.max(r(p)), lo.min(r(p)))
    })
}

#[test]
fn the_band_is_the_step_down_between_its_floor_and_the_tool_radius() {
    assert_eq!(band(1.0, 2.0), 1.0);
    assert_eq!(band(0.01, 2.0), BAND_MIN);
    // A coarse step down is capped at the radius.
    assert_eq!(band(10.0, 2.0), 2.0);
    // The cap wins for a tool under 0.1 mm across.
    assert_eq!(band(1.0, 0.02), 0.02);
}

/// A flat triangle covering x ≤ 0 around the origin at z = 0, as a selected face.
fn floor_edge() -> (Mesh, Arc<[Option<u32>]>) {
    let mut b = Builder::default();
    let (p, q, s) = (
        b.v(v3(0.0, -50.0, 0.0)),
        b.v(v3(0.0, 50.0, 0.0)),
        b.v(v3(-100.0, 0.0, 0.0)),
    );
    b.tri(p, q, s);
    let m = b.mesh();
    let of: Arc<[Option<u32>]> = Arc::from(vec![Some(7u32)]);
    (m, of)
}

#[test]
fn a_face_counts_within_the_band_and_not_beyond_it() {
    let (m, of) = floor_edge();
    let sel = Selected::new(&m, Some(&of), &[7], "/s").unwrap();
    let (r, d, e) = (2.0, 0.5, 1e-6);
    let at = |limit: f64| sel.below(limit + d, "/s").unwrap();
    // Above the face: within the band up to d over it.
    let touch = |p: Vec2, limit: f64| {
        let b = at(limit);
        let t = Touch::new(&b, r, 0.0, d, UnitVec3::Z).unwrap();
        t.face_at(p, limit).unwrap()
    };
    let over = Vec2::new(-10.0, 0.0);
    assert_eq!(touch(over, d - e), Some(7));
    assert_eq!(touch(over, d + e), None);
    // Beside its edge at its height: within the band up to d from the cutter's side.
    assert_eq!(touch(Vec2::new(r + d - e, 0.0), 0.0), Some(7));
    assert_eq!(touch(Vec2::new(r + d + e, 0.0), 0.0), None);
}

#[test]
fn selected_faces_that_do_not_reach_the_waterline_are_errors_never_the_whole_part() {
    let part = pocket_with_island();
    let mut c = selecting(&part, &[ISLAND_WALL], step(2.0));
    let at = "/setups/0/operations/0/geometry/select/faces";
    // No faces from the caller.
    c.faces = None;
    let e = super::plan(&Waterline::default(), &c, &part).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, at),
        "{e:?}"
    );
    // Not one per triangle.
    c.faces = Some(Arc::from(vec![Some(ISLAND_WALL)]));
    let e = super::plan(&Waterline::default(), &c, &part).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    // A selected face without a triangle, at its entry.
    c.faces = Some(faces_of(&part));
    c.select = Selection::Faces(vec![ISLAND_WALL, 99]);
    let e = super::plan(&Waterline::default(), &c, &part).unwrap_err();
    assert_eq!(e.pointer, format!("{at}/1"), "{e:?}");
}

#[test]
fn the_island_wall_alone_keeps_only_the_loops_beside_it() {
    let part = pocket_with_island();
    let cutter = Cutter::Flat { d: 4.0 };
    let all = super::plan(
        &Waterline::default(),
        &ctx(stock(25.0, 10.0), cutter.clone(), step(2.0)),
        &part,
    )
    .unwrap();
    let c = selecting(&part, &[ISLAND_WALL], step(2.0));
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert!(!plan.toolpath.chains.is_empty());
    assert!(plan.toolpath.chains.len() < all.toolpath.chains.len());
    // Round the island: within its wall's foot (4) plus the tool radius, the band (2) and the
    // margins; never out at the pocket wall or round the block.
    let (hi, lo) = spread(&plan);
    assert!(hi <= 4.0 + 2.0 + 2.0 + 0.01, "{hi}");
    // Its corners are rounded: 3 + 2 / √2 out at their middle.
    assert!(
        lo >= 3.0 + 2.0 * std::f64::consts::FRAC_1_SQRT_2 - 0.01,
        "{lo}"
    );
    // Every kept loop is one of the whole part's, and safe.
    assert_safe_and_tight(&part, &cutter, &plan, 0.0);
    assert!(
        !plan.diagnostics.iter().any(|d| d.code == code::UNREACHABLE),
        "{:?}",
        plan.diagnostics
    );
}

#[test]
fn the_floor_keeps_the_levels_near_it_and_a_coarse_step_is_capped_at_the_radius() {
    let part = pocket_with_island();
    // A 3 mm step over a 2 mm tool radius: the band is 2, not 3. Levels at 7, 4 and 1, and
    // the floor's.
    let heights = Heights {
        top: Some(10.0),
        bottom: Some(1.0),
        step_down: Some(3.0),
        ..Heights::default()
    };
    // With the floor's own level at 4.0005 (flat levels).
    let w = Waterline::default();
    let at = |plan: &Plan, z: f64| {
        plan.toolpath
            .chains
            .iter()
            .any(|ch| (ch.points[0].z - z).abs() < 1e-9)
    };
    let all = super::plan(
        &w,
        &ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, heights),
        &part,
    )
    .unwrap();
    assert!(at(&all, 7.0) && at(&all, 4.0005), "{:?}", levels_of(&all));
    let plan = super::plan(&w, &selecting(&part, &[FLOOR], heights), &part).unwrap();
    // The level at 7 lies 3 mm over the floor: a 3 mm band would keep its loops, the capped
    // one does not. The floor's own level is kept.
    assert!(
        !at(&plan, 7.0) && at(&plan, 4.0005),
        "{:?}",
        levels_of(&plan)
    );
}

/// The heights of the plan's chains.
fn levels_of(plan: &Plan) -> Vec<f64> {
    plan.toolpath.chains.iter().map(|c| c.points[0].z).collect()
}

/// The points of the plan's loops (not their exits), rounded to a µm, by height.
fn points_of(plan: &Plan) -> BTreeSet<(i64, i64, i64)> {
    let um = |x: f64| (x * 1e6).round() as i64;
    plan.toolpath
        .chains
        .iter()
        .flat_map(|c| {
            let z = c.points[0].z;
            c.points.iter().filter(move |p| p.z == z)
        })
        .map(|p| (um(p.x), um(p.y), um(p.z)))
        .collect()
}

#[test]
fn faces_and_a_slope_range_keep_only_what_both_keep() {
    let part = pocket_with_island();
    let steep = Waterline {
        slope: Some(Slope {
            min_deg: Some(45.0),
            max_deg: None,
        }),
        ..Waterline::default()
    };
    let st = || ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, step(2.0));
    let slope_only = super::plan(&steep, &st(), &part).unwrap();
    let faces_only = super::plan(
        &Waterline::default(),
        &selecting(&part, &[FLOOR], step(2.0)),
        &part,
    )
    .unwrap();
    let both = super::plan(&steep, &selecting(&part, &[FLOOR], step(2.0)), &part).unwrap();
    assert!(!both.toolpath.chains.is_empty());
    // Every point of a kept piece is a point the slope alone and the faces alone keep.
    let (s, f, b) = (
        points_of(&slope_only),
        points_of(&faces_only),
        points_of(&both),
    );
    assert!(b.is_subset(&s) && b.is_subset(&f));
    assert!(b.len() < s.len());
}

#[test]
fn each_selected_face_without_a_loop_is_a_warning_at_its_entry_with_why() {
    let part = pocket_with_island();
    let at = "/setups/0/operations/0/geometry/select/faces";
    let warning = |plan: &Plan, i: usize| -> String {
        let w: Vec<&Diagnostic> = plan
            .diagnostics
            .iter()
            .filter(|d| d.code == code::UNREACHABLE && d.pointer == format!("{at}/{i}"))
            .collect();
        assert_eq!(w.len(), 1, "{:?}", plan.diagnostics);
        assert_eq!(w[0].severity, Severity::Warning);
        w[0].message.clone()
    };
    // An underside.
    let p = super::plan(
        &Waterline::default(),
        &selecting(&part, &[ISLAND_WALL, BOTTOM], step(2.0)),
        &part,
    )
    .unwrap();
    let m = warning(&p, 1);
    assert!(
        m.contains("selected face 6") && m.contains("faces down"),
        "{m}"
    );
    // Above the top.
    let low = Heights {
        top: Some(5.0),
        step_down: Some(1.0),
        ..Heights::default()
    };
    let p = super::plan(
        &Waterline::default(),
        &selecting(&part, &[OUTER_TOP, FLOOR], low),
        &part,
    )
    .unwrap();
    let m = warning(&p, 0);
    assert!(m.contains("above the waterline's top (5 mm)"), "{m}");
    // Between two levels: a 6 mm step (band capped at 2) gives levels at 5 and 0; the island
    // top at 8 lies 3 above the first.
    let coarse = Heights {
        step_down: Some(6.0),
        ..Heights::default()
    };
    let w = Waterline {
        flat_levels: false,
        ..Waterline::default()
    };
    let p = super::plan(
        &w,
        &selecting(&part, &[ISLAND_TOP, ISLAND_WALL], coarse),
        &part,
    )
    .unwrap();
    let m = warning(&p, 0);
    assert!(m.contains("no level's cutter comes within 2 mm"), "{m}");
    // The centre is said: the island top's middle.
    assert!(m.contains("(0, 0, 8)"), "{m}");
}

#[test]
fn no_selected_face_reached_is_nothing_to_cut() {
    let part = pocket_with_island();
    let e = super::plan(
        &Waterline::default(),
        &selecting(&part, &[BOTTOM], step(2.0)),
        &part,
    )
    .unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces");
}

#[test]
fn every_face_selected_cuts_what_the_whole_part_cuts() {
    let part = pocket_with_island();
    let all = super::plan(
        &Waterline::default(),
        &ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, step(2.0)),
        &part,
    )
    .unwrap();
    let every = super::plan(
        &Waterline::default(),
        &selecting(
            &part,
            &[
                OUTER_TOP,
                POCKET_WALL,
                FLOOR,
                ISLAND_WALL,
                ISLAND_TOP,
                SIDES,
                BOTTOM,
            ],
            step(2.0),
        ),
        &part,
    )
    .unwrap();
    assert_eq!(every.toolpath.chains, all.toolpath.chains);
}
