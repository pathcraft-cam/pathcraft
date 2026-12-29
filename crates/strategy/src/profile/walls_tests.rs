//! A profile on a 3D part (M2j.5): picked walls and the silhouette, on solids swept from a
//! profile over a square (`picked::tests::lathe`; face `s · 4 + k` is side `k` of segment `s`).

use super::tests::ctx;
use super::tests::profile;
use super::*;
use crate::Plan;
use crate::picked::tests::Lathe;
use crate::picked::tests::lathe;
use crate::plan;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use std::sync::Arc;

/// A square plate 40 x 40 x 10 round the origin with a 2 mm x 45° chamfer round its top and a
/// 16 x 16 pocket 6 deep. Segments: 0 bottom, 1 outer walls, 2 chamfer, 3 top, 4 pocket walls,
/// 5 floor.
const PLATE: &[(f64, f64)] = &[
    (0.0, 0.0),
    (20.0, 0.0),
    (20.0, 8.0),
    (18.0, 10.0),
    (8.0, 10.0),
    (8.0, 4.0),
    (0.0, 4.0),
];

/// A 40 x 40 base 4 high under a 20 x 20 boss up to 10. Segments: 0 bottom, 1 base walls, 2
/// the base's top, 3 boss walls, 4 the boss's top.
const FLANGE: &[(f64, f64)] = &[
    (0.0, 0.0),
    (20.0, 0.0),
    (20.0, 4.0),
    (10.0, 4.0),
    (10.0, 10.0),
    (0.0, 10.0),
];

/// A 20 x 20 foot 5 high under a 30 x 30 head up to 10, which overhangs it. Segments: 0
/// bottom, 1 foot walls, 2 the head's underside, 3 head walls, 4 top.
const MUSHROOM: &[(f64, f64)] = &[
    (0.0, 0.0),
    (10.0, 0.0),
    (10.0, 5.0),
    (15.0, 5.0),
    (15.0, 10.0),
    (0.0, 10.0),
];

fn side(s: u32) -> Vec<u32> {
    (0..4).map(|k| s * 4 + k).collect()
}

/// The context of a 6 mm end mill on `part` in a stock 60 x 60 round it from 0 to 10, picking
/// `faces` (all of the part for `None`), without a bottom.
fn on_part(part: &Lathe, faces: Option<&[u32]>) -> Context {
    let mut c = ctx(Vec::new());
    c.planar = None;
    c.solid = Some(Arc::new(part.mesh.clone()));
    c.stock = pathcraft_geom::Aabb3 {
        min: pathcraft_geom::Vec3::new(-30.0, -30.0, 0.0),
        max: pathcraft_geom::Vec3::new(30.0, 30.0, 10.0),
    };
    c.part_top = Some(10.0);
    c.heights.bottom = None;
    c.heights.step_down = Some(2.5);
    match faces {
        Some(f) => {
            c.select = Selection::Faces(f.to_vec());
            c.faces = Some(
                part.face_of
                    .iter()
                    .map(|e| f.contains(e).then_some(*e))
                    .collect::<Vec<_>>()
                    .into(),
            );
        }
        None => c.select = Selection::All,
    }
    c
}

fn outside() -> OpKind {
    profile(ProfileSide::Outside, CutDirection::Climb)
}

fn with_tabs(kind: OpKind) -> OpKind {
    match kind {
        OpKind::Profile(mut p) => {
            p.tabs = Some(Tabs {
                count: 4,
                width: 8.0,
                height: 2.0,
                shape: pathcraft_job::TabShape::Rect,
            });
            OpKind::Profile(p)
        }
        other => other,
    }
}

/// The cutting points' largest distance along X or Y from the origin (the half-width of a
/// loop round a square, whose corners an outside loop rounds) and their lowest height.
fn extent(p: &Plan) -> (f64, f64) {
    let pts: Vec<_> = p.toolpath.chains.iter().flat_map(crate::dense).collect();
    let max = pts
        .iter()
        .map(|q| q.x.abs().max(q.y.abs()))
        .fold(0.0, f64::max);
    let low = pts.iter().map(|q| q.z).fold(f64::INFINITY, f64::min);
    (max, low)
}

/// The tool centre's distance from a wall: the radius and the wall margin.
const OFF: f64 = 3.0 + crate::WALL_MARGIN;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn differ(p: &Plan) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::FACES_DIFFER)
        .collect()
}

#[test]
fn picked_outer_walls_give_the_loop_the_side_and_the_bottom() {
    let part = lathe(4, PLATE, true);
    let p = plan(&outside(), &on_part(&part, Some(&side(1)))).unwrap();
    // The tool centre runs 3 mm outside the 40 x 40 outline, down to the walls' foot.
    let (max, low) = extent(&p);
    assert!(near(max, 20.0 + OFF), "{max}");
    assert!(low.abs() < 1e-9, "{low}");
    assert_eq!(differ(&p), Vec::<&Diagnostic>::new());
}

#[test]
fn the_walls_plan_as_the_drawing_of_their_outline() {
    let part = lathe(4, PLATE, true);
    for kind in [outside(), with_tabs(outside())] {
        let walls = plan(&kind, &on_part(&part, Some(&side(1)))).unwrap();
        let mut drawn = on_part(&part, None);
        drawn.solid = None;
        drawn.planar = Some(vec![super::tests::rect(-20.0, -20.0, 20.0, 20.0)]);
        drawn.heights.bottom = Some(0.0);
        let drawing = plan(&kind, &drawn).unwrap();
        let (w, d) = (extent(&walls), extent(&drawing));
        assert!(near(w.0, d.0) && near(w.1, d.1), "{w:?} {d:?}");
        assert_eq!(
            walls.toolpath.chains.len(),
            drawing.toolpath.chains.len(),
            "{kind:?}"
        );
        assert_eq!(walls.diagnostics, drawing.diagnostics, "{kind:?}");
    }
}

#[test]
fn picked_pocket_walls_are_profiled_inside_down_to_the_floor() {
    let part = lathe(4, PLATE, true);
    let kind = profile(ProfileSide::Inside, CutDirection::Climb);
    let p = plan(&kind, &on_part(&part, Some(&side(4)))).unwrap();
    let (max, low) = extent(&p);
    assert!(near(max, 8.0 - OFF), "{max}");
    assert!((low - 4.0).abs() < 1e-9, "{low}");
    assert_eq!(differ(&p), Vec::<&Diagnostic>::new());
}

#[test]
fn a_side_other_than_the_walls_is_named_and_the_material_there_refused() {
    let part = lathe(4, PLATE, true);
    // Outside the pocket's walls is the plate: the tool would cut into it.
    let e = plan(&outside(), &on_part(&part, Some(&side(4)))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select", "{e}");
    assert!(
        e.message.contains("face") && e.message.contains("16"),
        "{e}"
    );
    assert!(e.message.contains("outside the picked walls"), "{e}");
    // The error says why: the walls give the other side.
    assert!(
        e.message
            .contains("the picked walls give the side `inside`, the operation says `outside`"),
        "{e}"
    );
}

#[test]
fn a_silhouette_side_other_than_outside_is_a_warning_and_an_error() {
    let part = lathe(4, PLATE, true);
    for side in [ProfileSide::On, ProfileSide::Inside] {
        let kind = profile(side, CutDirection::Climb);
        let ctx = on_part(&part, None);
        // The warning names the silhouette's side (D132)...
        let OpKind::Profile(p) = &kind else {
            continue;
        };
        let f = walls::read(&ctx).unwrap().unwrap();
        let d = f.differences(p, None, "/setups/0/operations/0");
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].code, code::FACES_DIFFER);
        assert_eq!(d[0].pointer, "/setups/0/operations/0/kind/profile/side");
        assert!(d[0].message.contains("`outside`"), "{}", d[0].message);
        // ...and the plan is refused: inside or on the silhouette is the part.
        let e = plan(&kind, &ctx).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e}");
        assert_eq!(e.pointer, "/setups/0/operations/0/kind/profile/side");
        assert!(e.message.contains("would cut into the part"), "{e}");
    }
}

#[test]
fn a_blind_cavity_inside_the_outline_is_material_on_the_tools_side() {
    let part = lathe(4, PLATE, true);
    let mut faces = side(1);
    faces.extend(side(4));
    let e = plan(&outside(), &on_part(&part, Some(&faces))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("16"), "{e}");
    assert!(
        e.message.contains("at (0, 0) inside the picked walls"),
        "{e}"
    );
}

#[test]
fn a_bottom_above_the_walls_foot_is_a_warning_and_runs() {
    let part = lathe(4, PLATE, true);
    let mut c = on_part(&part, Some(&side(1)));
    c.heights.bottom = Some(2.0);
    let p = plan(&outside(), &c).unwrap();
    let d = differ(&p);
    assert_eq!(d.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(d[0].pointer, "/setups/0/operations/0/heights/bottom");
    assert!(d[0].message.contains("at 0 mm"), "{}", d[0].message);
    assert!((extent(&p).1 - 2.0).abs() < 1e-9);
    // Below the foot: a cut through the part's underside, no warning.
    c.heights.bottom = Some(-1.0);
    let p = plan(&outside(), &c).unwrap();
    assert_eq!(differ(&p), Vec::<&Diagnostic>::new());
    assert!((extent(&p).1 + 1.0).abs() < 1e-9);
}

#[test]
fn a_flange_below_the_walls_is_refused_where_the_cut_goes_deeper() {
    let part = lathe(4, FLANGE, true);
    let mut c = on_part(&part, Some(&side(3)));
    // Down to the base's top: the base is no obstacle.
    let p = plan(&outside(), &c).unwrap();
    assert!((extent(&p).1 - 4.0).abs() < 1e-9);
    c.heights.bottom = Some(2.0);
    let e = plan(&outside(), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("outside the picked walls"), "{e}");
    assert!(e.message.contains("bottom 2 mm"), "{e}");
    // The side is the walls': the step alone is refused.
    assert!(!e.message.contains("give the side"), "{e}");
}

#[test]
fn an_overhang_above_the_walls_is_refused() {
    let part = lathe(4, MUSHROOM, true);
    let e = plan(&outside(), &on_part(&part, Some(&side(1)))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(
        e.message
            .contains("outside the picked walls (faces 5, 6, 7 and 4)"),
        "{e}"
    );
}

#[test]
fn walls_that_do_not_close_are_an_error_naming_their_ends() {
    let part = lathe(4, PLATE, true);
    let e = plan(&outside(), &on_part(&part, Some(&[4, 5, 6]))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("do not close"), "{e}");
    assert!(
        e.message.contains("(20, -20)") || e.message.contains("(-20, -20)"),
        "{e}"
    );
}

#[test]
fn a_picked_face_that_is_no_wall_is_refused_naming_it() {
    let part = lathe(4, PLATE, true);
    let e = plan(&outside(), &on_part(&part, Some(&[4, 5, 6, 7, 12]))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("face 12"), "{e}");
    assert!(e.message.contains("walls"), "{e}");
}

#[test]
fn select_all_on_a_3d_part_is_its_silhouette() {
    let part = lathe(4, MUSHROOM, true);
    let p = plan(&outside(), &on_part(&part, None)).unwrap();
    // Round the head, which overhangs the foot, down to the part's lowest point.
    let (max, low) = extent(&p);
    assert!(near(max, 15.0 + OFF), "{max}");
    assert!(low.abs() < 1e-9, "{low}");
    assert_eq!(differ(&p), Vec::<&Diagnostic>::new());
}

/// Tabs on a 3D part's silhouette (M2j.19): the profile with tabs round the mushroom's
/// silhouette (its overhanging head, 30 x 30) plans as the same profile with tabs on a drawing
/// of that outline with the part's lowest point as its bottom; the tabs stand their height
/// above that bottom, never above the bottom of the head.
#[test]
fn tabs_on_a_silhouette_plan_as_on_the_drawing_of_its_outline() {
    let part = lathe(4, MUSHROOM, true);
    let kind = with_tabs(outside());
    let silhouette = plan(&kind, &on_part(&part, None)).unwrap();
    let mut drawn = on_part(&part, None);
    drawn.solid = None;
    drawn.planar = Some(vec![super::tests::rect(-15.0, -15.0, 15.0, 15.0)]);
    drawn.heights.bottom = Some(0.0);
    let drawing = plan(&kind, &drawn).unwrap();
    let (s, d) = (extent(&silhouette), extent(&drawing));
    assert!(near(s.0, d.0) && near(s.1, d.1), "{s:?} {d:?}");
    assert!(near(s.0, 15.0 + OFF), "{s:?}");
    assert_eq!(
        silhouette.toolpath.chains.len(),
        drawing.toolpath.chains.len()
    );
    assert_eq!(silhouette.diagnostics, drawing.diagnostics);
    // The tabs' tops: on the passes down to the bottom (0) the tool rides over them at their
    // height (2), below the head's underside (5).
    assert!(near(s.1, 0.0), "{s:?}");
    let mut zs: Vec<f64> = silhouette
        .toolpath
        .chains
        .iter()
        .flat_map(crate::dense)
        .map(|q| q.z)
        .collect();
    zs.sort_by(f64::total_cmp);
    zs.dedup_by(|a, b| near(*a, *b));
    // Every height the tool cuts at is a level of 2.5 mm from the top down to 0, or the tabs'
    // top: 2, and nothing else between the bottom and the head's underside.
    let off_levels: Vec<f64> = zs
        .iter()
        .copied()
        .filter(|z| !near(z / 2.5, (z / 2.5).round()))
        .collect();
    assert_eq!(off_levels.len(), 1, "{zs:?}");
    assert!(near(off_levels[0], 2.0) && off_levels[0] < 5.0, "{zs:?}");
}

#[test]
fn another_tool_axis_is_refused() {
    let part = lathe(4, PLATE, true);
    let mut c = on_part(&part, Some(&side(1)));
    c.tool_axis = pathcraft_job::ToolAxis::Fixed([1.0, 0.0, 0.0]);
    let e = plan(&outside(), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e}");
}
