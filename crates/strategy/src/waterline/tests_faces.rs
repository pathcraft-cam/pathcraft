//! A waterline limited to selected faces (M2h.12, `faces`).

use super::faces::BAND_MIN;
use super::faces::Reach;
use super::faces::Selected;
use super::faces::Tally;
use super::faces::Touch;
use super::faces::band;
use super::faces::unreached;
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
    assert_eq!(touch(over, d - e), Some(Some(7)));
    assert_eq!(touch(over, d + e), None);
    // Beside its edge at its height: within the band up to d from the cutter's side.
    assert_eq!(touch(Vec2::new(r + d - e, 0.0), 0.0), Some(Some(7)));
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
        &ctx(stock(25.0, 10.0), cutter, step(2.0)),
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
    assert_safe_and_tight(&part, &Cutter::Flat { d: 4.0 }, &plan, 0.0);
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
    assert_safe_and_tight(&part, &Cutter::Flat { d: 4.0 }, &both, 0.0);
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
    // Between two levels: a 6 mm step (band capped at 2) down to 0 (below the faces' lowest
    // point, the floor at 4, which is the default bottom) gives levels at 5 and 0; the island
    // top at 8 lies 3 above the first.
    let coarse = Heights {
        step_down: Some(6.0),
        bottom: Some(0.0),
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

/// `n` flat triangles 10 mm apart along x at z = 5, face k the k-th; for [`unreached`].
fn row_of_faces(n: u32) -> (Mesh, Arc<[Option<u32>]>) {
    let mut b = Builder::default();
    for k in 0..n {
        let x = 10.0 * f64::from(k);
        let (p, q, r) = (
            b.v(v3(x, 0.0, 5.0)),
            b.v(v3(x + 1.0, 0.0, 5.0)),
            b.v(v3(x, 1.0, 5.0)),
        );
        b.tri(p, q, r);
    }
    let of: Vec<Option<u32>> = (0..n).map(Some).collect();
    (b.mesh(), Arc::from(of))
}

/// What reached [`unreached`] for a 2 mm vertex cutter, a 0.5 mm band and `kept`.
fn reach(kept: &[(Vec2, f64)]) -> Reach<'_> {
    Reach {
        top: 10.0,
        bottom: 0.0,
        d: 0.5,
        r: 2.0,
        corner: 0.0,
        axis: UnitVec3::Z,
        stock: (Vec2::new(-10.0, -10.0), Vec2::new(500.0, 10.0)),
        radius: 2.0,
        kept,
        at: "/s",
    }
}

#[test]
fn a_slack_moves_place_on_a_face_does_not_count_it_reached() {
    let (m, of) = floor_edge();
    let sel = Selected::new(&m, Some(&of), &[7], "/s").unwrap();
    let below = sel.below(1.0, "/s").unwrap();
    let t = Touch::new(&below, 2.0, 0.0, 0.5, UnitVec3::Z).unwrap();
    let over = Vec2::new(-10.0, 0.0);
    // Tested without counting (a slack move, the narrow-space search): on the face, not reached.
    let slack = Tally::new(Some(&t), 0.25);
    assert!(slack.on_faces(over, false));
    assert!(slack.finish().0.is_empty());
    // A kept vertex counts it.
    let kept = Tally::new(Some(&t), 0.25);
    assert!(kept.on_faces(over, true));
    assert_eq!(kept.finish().0, BTreeSet::from([7]));
    // Without a face selection every point is on the faces and none is counted.
    let none = Tally::new(None, 0.25);
    assert!(none.on_faces(over, true));
    assert!(none.finish().0.is_empty());
}

#[test]
fn a_face_missing_from_the_touched_ones_is_tested_again_against_the_kept_vertices() {
    let (m, of) = floor_edge();
    let sel = Selected::new(&m, Some(&of), &[7], "/s").unwrap();
    let ok = || Ok(());
    // A kept vertex 0.4 mm over the face: within the band, so reached although not touched.
    let near = [(Vec2::new(-10.0, 0.0), 0.4)];
    let mut out = Vec::new();
    assert!(!unreached(&sel, &BTreeSet::new(), &reach(&near), &ok, &mut out).unwrap());
    assert!(out.is_empty(), "{out:?}");
    // 0.6 mm over it: beyond the band, a warning.
    let far = [(Vec2::new(-10.0, 0.0), 0.6)];
    assert!(unreached(&sel, &BTreeSet::new(), &reach(&far), &ok, &mut out).unwrap());
    assert_eq!(out.len(), 1, "{out:?}");
}

#[test]
fn unreached_faces_are_said_up_to_the_cap_then_counted() {
    let n = 25u32;
    let (m, of) = row_of_faces(n);
    let entries: Vec<u32> = (0..n).collect();
    let sel = Selected::new(&m, Some(&of), &entries, "/s").unwrap();
    let mut out = Vec::new();
    assert!(unreached(&sel, &BTreeSet::new(), &reach(&[]), &|| Ok(()), &mut out).unwrap());
    assert_eq!(out.len(), MAX_REPORTED + 1);
    assert_eq!(out[0].pointer, "/s/0");
    assert_eq!(
        out[MAX_REPORTED - 1].pointer,
        format!("/s/{}", MAX_REPORTED - 1)
    );
    let tail = out.last().unwrap();
    assert_eq!(tail.pointer, "/s");
    assert_eq!(
        tail.message,
        format!(
            "{} more selected faces get no loop",
            n as usize - MAX_REPORTED
        )
    );
}

#[test]
fn a_cancel_stops_the_unreached_face_pass() {
    let (m, of) = row_of_faces(3);
    let sel = Selected::new(&m, Some(&of), &[0, 1, 2], "/s").unwrap();
    let mut out = Vec::new();
    let e = unreached(
        &sel,
        &BTreeSet::new(),
        &reach(&[]),
        &|| Err(StrategyError::new(code::CANCELLED, "/op", "cancelled")),
        &mut out,
    )
    .unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert!(out.is_empty());
    // An empty selection is an error, not an empty list of reasons.
    let e = Selected::new(&m, Some(&of), &[], "/s").err().unwrap();
    assert_eq!(e.code, code::INVALID_VALUE);
}

/// The face test drops along +Z only: any other axis is `unsupported_axis_mode` (rule 7; the
/// drop-cutter itself takes any axis since M7.9).
#[test]
fn the_face_test_refuses_an_axis_other_than_z() {
    let (m, of) = floor_edge();
    let sel = Selected::new(&m, Some(&of), &[7], "/s").unwrap();
    let below = sel.below(1.0, "/s").unwrap();
    for axis in [UnitVec3::X, -UnitVec3::Z] {
        let e = Touch::new(&below, 2.0, 0.0, 0.5, axis).err().unwrap();
        assert_eq!(e.code(), "unsupported_axis_mode", "{axis:?}");
    }
    assert!(Touch::new(&below, 2.0, 0.0, 0.5, UnitVec3::Z).is_ok());
}

// The faces of `ridge`.
const RIDGE_TOP: u32 = 0;
const RIDGE_SLOPES: u32 = 1;
const RIDGE_REST: u32 = 2;

/// A ruler's cross-section along Y (M2m.9, the owner's ruler): 28 mm wide, flat on top at 3 mm
/// for |x| < 7, sloping 2 mm down to z 1 at |x| = 14 (about 16°), vertical sides from there
/// to the bottom; 40 mm long. With the face of each triangle.
fn ridge() -> (Mesh, Arc<[Option<u32>]>) {
    ridge_tilted(0.0)
}

/// [`ridge`] with the top's front left corner `dz` lower: a flat top tilted by rounding.
fn ridge_tilted(dz: f64) -> (Mesh, Arc<[Option<u32>]>) {
    let profile = [
        (-14.0, 0.0),
        (14.0, 0.0),
        (14.0, 1.0),
        (7.0, 3.0),
        (-7.0, 3.0),
        (-14.0, 1.0),
    ];
    let mut b = Builder::default();
    let front: Vec<u32> = profile
        .iter()
        .enumerate()
        .map(|(i, &(x, z))| b.v(v3(x, -20.0, if i == 4 { z - dz } else { z })))
        .collect();
    let back: Vec<u32> = profile.iter().map(|&(x, z)| b.v(v3(x, 20.0, z))).collect();
    let mut of = Vec::new();
    // The ends: fans of the convex profile, outward (−Y at the front, +Y at the back).
    for i in 1..profile.len() - 1 {
        b.tri(front[0], front[i], front[i + 1]);
        b.tri(back[0], back[i + 1], back[i]);
        of.extend([Some(RIDGE_REST); 2]);
    }
    // The long sides, each edge of the profile swept along Y.
    for i in 0..profile.len() {
        let j = (i + 1) % profile.len();
        b.quad(front[i], back[i], back[j], front[j]);
        let face = match i {
            2 | 4 => RIDGE_SLOPES,
            3 => RIDGE_TOP,
            _ => RIDGE_REST,
        };
        of.extend([Some(face); 2]);
    }
    (b.mesh(), Arc::from(of))
}

/// A ball end mill of 6 mm on the ridge's `faces`.
fn on_ridge(part_faces: &Arc<[Option<u32>]>, faces: &[u32], heights: Heights) -> Context {
    let mut c = ctx(stock(25.0, 3.0), Cutter::Ball { d: 6.0 }, heights);
    c.select = Selection::Faces(faces.to_vec());
    c.faces = Some(part_faces.clone());
    c
}

/// A faces waterline ends at the faces' lowest point (M2m.9): on the ruler, no level below the
/// slopes' foot at z 1 grooves the stock beside the part.
#[test]
fn a_faces_waterline_bottoms_at_the_faces_lowest_point() {
    let (part, of) = ridge();
    let c = on_ridge(&of, &[RIDGE_SLOPES], Heights::default());
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert_safe_and_tight(&part, &Cutter::Ball { d: 6.0 }, &plan, 0.0);
    let z = levels_of(&plan);
    let lowest = z.iter().copied().fold(f64::INFINITY, f64::min);
    assert!((lowest - 1.0).abs() < 1e-9, "{z:?}");
    // The ball's corner leaves the slopes' foot 3 · (1 − cos 15.9°) = 0.115 mm high: said, at
    // the bottom, never silently (the lead's review of M2m.9).
    let foot: Vec<&Diagnostic> = plan
        .diagnostics
        .iter()
        .filter(|d| d.pointer.ends_with("/heights/bottom"))
        .collect();
    assert_eq!(foot.len(), 1, "{:?}", plan.diagnostics);
    assert_eq!(
        (foot[0].severity, foot[0].code),
        (Severity::Warning, code::UNREACHABLE)
    );
    assert!(
        foot[0].message.contains("0.115 mm") && foot[0].message.contains(", 1)"),
        "{}",
        foot[0].message
    );
    // Its place, for the front ends (#191): on the foot, at z 1, by a slope's lower edge.
    let at = foot[0].at.unwrap();
    assert!(
        (at.z - 1.0).abs() < 1e-9 && (at.x.abs() - 14.0).abs() < 1e-6,
        "{at:?}"
    );
    // A flat end mill reaches the foot at its tip: nothing to say.
    let mut flat = on_ridge(&of, &[RIDGE_SLOPES], Heights::default());
    flat.tool = super::tests::tool(Cutter::Flat { d: 6.0 });
    let plan = super::plan(&Waterline::default(), &flat, &part).unwrap();
    let said = |plan: &Plan| {
        plan.diagnostics
            .iter()
            .any(|d| d.pointer.ends_with("/heights/bottom"))
    };
    assert!(!said(&plan), "{:?}", plan.diagnostics);
    // A bottom that is given still rules.
    let low = Heights {
        bottom: Some(0.0),
        ..Heights::default()
    };
    let plan = super::plan(
        &Waterline::default(),
        &on_ridge(&of, &[RIDGE_SLOPES], low),
        &part,
    )
    .unwrap();
    assert!(levels_of(&plan).iter().any(|z| *z < 1.0 - 1e-9));
    assert!(!said(&plan), "{:?}", plan.diagnostics);
    // The whole part's waterline still ends at the part's lowest point.
    let all = super::plan(
        &Waterline::default(),
        &ctx(
            stock(25.0, 3.0),
            Cutter::Ball { d: 6.0 },
            Heights::default(),
        ),
        &part,
    )
    .unwrap();
    assert!(levels_of(&all).iter().any(|z| *z < 1.0 - 1e-9));
}

/// The stepover along the surface (M2m.9): on the ruler's 16° slopes the levels lie
/// stepover × sin(slope) apart, where the default step down left 0.62 mm terraces.
#[test]
fn a_stepover_along_the_surface_spaces_the_levels_by_the_slope() {
    let (part, of) = ridge();
    let sin = 2.0 / (2.0f64 * 2.0 + 7.0 * 7.0).sqrt();
    let w = Waterline {
        flat_levels: false,
        stepover: Some(0.5),
        ..Waterline::default()
    };
    let plan = super::plan(
        &w,
        &on_ridge(&of, &[RIDGE_SLOPES], Heights::default()),
        &part,
    )
    .unwrap();
    assert_safe_and_tight(&part, &Cutter::Ball { d: 6.0 }, &plan, 0.0);
    let mut z = levels_of(&plan);
    z.sort_by(|a, b| b.total_cmp(a));
    z.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    // 7.28 mm of slope at 0.5 mm: 15 levels from just below the top at 3 down to 1.
    assert_eq!(z.len(), 15, "{z:?}");
    let mut prev = 3.0;
    for h in &z {
        assert!((prev - h) / sin <= 0.5 + 1e-9, "{prev} → {h}");
        prev = *h;
    }
    assert!((prev - 1.0).abs() < 1e-9, "{z:?}");
    // Without it, the default step down (a quarter of 6 mm) gives 2 levels.
    let plain = super::plan(
        &Waterline {
            flat_levels: false,
            ..Waterline::default()
        },
        &on_ridge(&of, &[RIDGE_SLOPES], Heights::default()),
        &part,
    )
    .unwrap();
    let mut z = levels_of(&plain);
    z.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    assert_eq!(z.len(), 2, "{z:?}");
}

/// The step down still caps the spacing, and over the whole part (`all`) every facet not
/// turned down sets it: the vertical sides at most the stepover itself.
#[test]
fn the_step_down_caps_a_stepover_along_the_surface() {
    let (part, of) = ridge();
    let w = Waterline {
        flat_levels: false,
        stepover: Some(2.0),
        ..Waterline::default()
    };
    let capped = super::plan(&w, &on_ridge(&of, &[RIDGE_SLOPES], step(0.25)), &part).unwrap();
    let mut z = levels_of(&capped);
    z.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    // 2 mm of height at 0.25: 8 levels, more than 7.28 / 2 asks for.
    assert_eq!(z.len(), 8, "{z:?}");
    let all = super::plan(
        &w,
        &ctx(
            stock(25.0, 3.0),
            Cutter::Ball { d: 6.0 },
            Heights::default(),
        ),
        &part,
    )
    .unwrap();
    assert_safe_and_tight(&part, &Cutter::Ball { d: 6.0 }, &all, 0.0);
    let mut z = levels_of(&all);
    z.sort_by(|a, b| b.total_cmp(a));
    z.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    // The slopes from 3 to 1 at 2 mm along ask for 3.6 steps, the sides from 1 to 0 at 1.5 mm
    // (the step down caps the stepover of 2) for 0.7: 5 levels.
    assert_eq!(z.len(), 5, "{z:?}");
    assert_eq!(*z.last().unwrap(), 0.0);
}

/// A flat top tilted by rounding (1e-12 mm, as a turned part gets) asks for no levels of its
/// own under a stepover along the surface: the same loops as the exact top (the lead's review
/// of M2m.9, where it gave 45 chains for 17).
#[test]
fn a_floor_tilted_by_rounding_adds_no_levels() {
    let w = Waterline {
        stepover: Some(0.5),
        ..Waterline::default()
    };
    let chains = |dz: f64| {
        let (part, of) = ridge_tilted(dz);
        let c = on_ridge(&of, &[RIDGE_SLOPES, RIDGE_TOP], Heights::default());
        levels_of(&super::plan(&w, &c, &part).unwrap())
    };
    let (exact, noisy) = (chains(0.0), chains(1e-12));
    assert_eq!(exact.len(), noisy.len(), "{exact:?}\n{noisy:?}");
    for (a, b) in exact.iter().zip(&noisy) {
        assert!((a - b).abs() < 1e-9, "{exact:?}\n{noisy:?}");
    }
}

/// A top face alone: the faces' lowest point is the top, so the default bottom is no bottom;
/// nothing to cut at the selection, as before M2m.9 gave it.
#[test]
fn a_top_face_alone_is_nothing_to_cut() {
    let (part, of) = ridge();
    let e = super::plan(
        &Waterline::default(),
        &on_ridge(&of, &[RIDGE_TOP], Heights::default()),
        &part,
    )
    .unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e:?}");
    assert!(e.pointer.ends_with("/geometry/select/faces"), "{e:?}");
}
