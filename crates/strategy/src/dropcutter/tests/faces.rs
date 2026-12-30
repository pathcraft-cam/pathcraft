//! A raster limited to picked faces (M2m.5, `dropcutter::faces`), on a bar shaped like a ruler:
//! a flat top for |x| < 7, two planar slopes of about 16° down to z = 1 at |x| = 14, vertical
//! sides below them, in a wider stock.

use super::*;
use std::sync::Arc;

const BOTTOM: u32 = 0;
const LEFT_WALL: u32 = 1;
const LEFT_SLOPE: u32 = 2;
const TOP: u32 = 3;
const RIGHT_SLOPE: u32 = 4;
const RIGHT_WALL: u32 = 5;
const LENGTH: f64 = 10.0;

/// The bar from y = 0 to [`LENGTH`], and each triangle's face: the section's six sides in the
/// order of the constants above (two triangles each), then the two ends (6 at y = 0, 7 at y =
/// [`LENGTH`]), whose vertices are their own (the faces meet by coordinates only, as a STEP
/// part's do).
fn ruler() -> (Mesh, Arc<[Option<u32>]>) {
    let section = [
        (14.0, 0.0),
        (-14.0, 0.0),
        (-14.0, 1.0),
        (-7.0, 3.0),
        (7.0, 3.0),
        (14.0, 1.0),
        (14.0, 0.0),
    ];
    let mut b = Builder::default();
    b.sweep(&section, 0.0, LENGTH);
    let mut faces: Vec<Option<u32>> = (0..12).map(|t| Some(t / 2)).collect();
    for (y, face) in [(0.0, 6), (LENGTH, 7)] {
        let ids: Vec<u32> = section[..6]
            .iter()
            .map(|&(x, z)| b.v(v3(x, y, z)))
            .collect();
        for k in 1..5 {
            let (a, p, q) = (ids[0], ids[k], ids[k + 1]);
            let n = (b.vertices[p as usize] - b.vertices[a as usize])
                .cross(b.vertices[q as usize] - b.vertices[a as usize]);
            // Outward: -y at the start, +y at the end.
            if (n.y > 0.0) == (y > 0.0) {
                b.triangles.push([a, p, q]);
            } else {
                b.triangles.push([a, q, p]);
            }
            faces.push(Some(face));
        }
    }
    (b.mesh(), faces.into())
}

/// The ruler's stock: 2 mm wider than the bar on every side, its top the bar's.
fn stock() -> Aabb3 {
    Aabb3 {
        min: v3(-16.0, -2.0, 0.0),
        max: v3(16.0, LENGTH + 2.0, 3.0),
    }
}

/// A context with the ball R3 on the ruler, picking `picked`.
fn picked(picked: &[u32]) -> (Context, Mesh) {
    let (part, faces) = ruler();
    let mut c = ctx(stock(), BALL);
    c.select = Selection::Faces(picked.to_vec());
    c.faces = Some(faces);
    (c, part)
}

/// The tips of the plan's cuts: every chain's points but its last, the retract to the stock top.
fn tips(p: &Plan) -> Vec<Vec3> {
    p.toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points[..ch.points.len() - 1].iter().copied())
        .collect()
}

fn unreachable(p: &Plan) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::UNREACHABLE)
        .collect()
}

/// The slopes picked: every kept location's ball touches a slope. On a slope of θ the ball's
/// centre lies `3 · sin θ` outside its contact, so the centres lie from 7 + 3 · sin θ to
/// 14 + 3 · sin θ off the axis, and the tip never lower than where the ball touches the foot of
/// the slope, 1 − 3 · (1 − cos θ): no slot beside the bar's walls, as a footprint would cut.
#[test]
fn a_raster_on_picked_slopes_keeps_the_locations_touching_them() {
    let (c, part) = picked(&[LEFT_SLOPE, RIGHT_SLOPE]);
    let p = plan(&raster(0.5), &c, &part).unwrap();
    assert!(unreachable(&p).is_empty(), "{:?}", p.diagnostics);
    let theta = m::atan2(2.0, 7.0);
    let side = 3.0 * m::sin(theta);
    let low = 1.0 - 3.0 * (1.0 - m::cos(theta));
    let pts = tips(&p);
    assert!(pts.len() > 20, "{}", pts.len());
    let (mut inner, mut outer) = (f64::INFINITY, 0.0f64);
    for q in &pts {
        let x = q.x.abs();
        assert!(
            x >= 7.0 + side - 0.01 && x <= 14.0 + side + 0.01,
            "{q} touches no slope"
        );
        assert!(
            q.y >= -0.01 && q.y <= LENGTH + 0.01,
            "{q} beyond the bar's ends"
        );
        assert!(q.z >= low - 1e-6, "{q} below the foot of the slope ({low})");
        inner = inner.min(x);
        outer = outer.max(x);
    }
    // Both ends of the slopes are cut, up to a sample's bisection.
    assert!(inner < 7.0 + side + 0.05, "{inner}");
    assert!(outer > 14.0 + side - 0.05, "{outer}");
    // Both slopes are cut, and every move stays on the surface.
    assert!(pts.iter().any(|q| q.x < 0.0) && pts.iter().any(|q| q.x > 0.0));
    let (dip, _) = worst_dip(&p, &cl(&part, BALL, 0.0), 8);
    assert!(dip <= CHORD_TOL, "{dip}");
}

/// Where both rasters keep a location, the picked raster's passes are the whole raster's: the
/// faces only choose where to cut, never how.
#[test]
fn a_picked_raster_cuts_as_the_whole_raster_where_it_cuts() {
    let (c, part) = picked(&[TOP]);
    let p = plan(&raster(1.0), &c, &part).unwrap();
    let mut all = c.clone();
    all.select = Selection::All;
    all.faces = None;
    let full = plan(&raster(1.0), &all, &part).unwrap();
    let whole = tips(&full);
    let pts = tips(&p);
    assert!(!pts.is_empty());
    for q in &pts {
        // On the top: the ball's centre over it, the tip at its height.
        assert!(q.x.abs() <= 7.0 + 1e-6 && (q.z - 3.0).abs() < 1e-9, "{q}");
    }
    // Inside the top's band, away from the edges, the same points as the whole raster's.
    for q in whole
        .iter()
        .filter(|q| q.x.abs() < 6.0 && q.y > 0.5 && q.y < 9.5)
    {
        let near = pts
            .iter()
            .map(|r| (*r - *q).length())
            .fold(f64::INFINITY, f64::min);
        assert!(near <= 1e-9, "{q}: {near}");
    }
}

/// A picked face no pass touches is a warning at its entry, with its centre and why; the picked
/// faces that are touched are cut.
#[test]
fn a_picked_face_no_pass_touches_is_said_with_why() {
    // A wall, the base and the top: the wall is vertical, the base faces down.
    let (c, part) = picked(&[TOP, RIGHT_WALL, BOTTOM]);
    let p = plan(&raster(1.0), &c, &part).unwrap();
    let u = unreachable(&p);
    assert_eq!(u.len(), 2, "{u:?}");
    let at = "/setups/0/operations/0/geometry/select/faces";
    assert_eq!(u[0].pointer, format!("{at}/1"));
    assert!(u[0].message.contains("picked face 5"), "{}", u[0].message);
    assert!(u[0].message.contains("(14, 5, 0.5)"), "{}", u[0].message);
    assert!(u[0].message.contains("vertical"), "{}", u[0].message);
    assert_eq!(u[1].pointer, format!("{at}/2"));
    assert!(u[1].message.contains("faces down"), "{}", u[1].message);
    assert!(u.iter().all(|d| d.severity == Severity::Warning));
    assert!(!tips(&p).is_empty());
    // Below the bottom.
    let mut c2 = c.clone();
    c2.select = Selection::Faces(vec![TOP, LEFT_SLOPE]);
    c2.heights.bottom = Some(2.5);
    // The left slope rises to 3 at its top: still above the bottom in part, so it is cut.
    let p = plan(&raster(1.0), &c2, &part).unwrap();
    assert!(unreachable(&p).is_empty(), "{:?}", p.diagnostics);
}

/// Picked faces and a slope range together: a location is kept only where its contact lies on
/// a picked face and on a facet in the range. The top, picked but flat, is said as outside the
/// range; the right slope is cut alone, and its border contacts stay strict for the picked
/// faces (the wall beside its foot is left out, over air or not).
#[test]
fn a_picked_raster_with_a_slope_range_cuts_where_both_keep() {
    let (c, part) = picked(&[TOP, RIGHT_SLOPE]);
    let mut r = raster(0.5);
    r.slope = Some(Slope {
        min_deg: Some(10.0),
        max_deg: Some(30.0),
    });
    let p = plan(&r, &c, &part).unwrap();
    let u = unreachable(&p);
    assert_eq!(u.len(), 1, "{u:?}");
    assert_eq!(
        u[0].pointer,
        "/setups/0/operations/0/geometry/select/faces/0"
    );
    assert!(
        u[0].message.contains("outside the operation's range"),
        "{}",
        u[0].message
    );
    let theta = m::atan2(2.0, 7.0);
    let side = 3.0 * m::sin(theta);
    let low = 1.0 - 3.0 * (1.0 - m::cos(theta));
    let pts = tips(&p);
    assert!(pts.len() > 10, "{}", pts.len());
    for q in &pts {
        assert!(
            q.x >= 7.0 + side - 0.01 && q.x <= 14.0 + side + 0.01,
            "{q} touches no part of the right slope"
        );
        assert!(q.z >= low - 1e-6, "{q} below the foot of the slope ({low})");
    }
}

/// Picked faces the bottom holds every pass above are not reached: the passes held at the
/// bottom touch nothing of them. The ruler's slopes rise to the top at 3, the bottom just
/// under it: nothing to cut, where the held passes would have counted the slopes as cut.
#[test]
fn picked_faces_held_under_the_bottom_are_not_reached() {
    let (mut c, part) = picked(&[LEFT_SLOPE, RIGHT_SLOPE]);
    c.heights.bottom = Some(2.999);
    let e = plan(&raster(0.5), &c, &part).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces");
}

/// Picked faces none of which any pass touches leave nothing to cut: an error at the selection,
/// after the warnings would have said why.
#[test]
fn picked_faces_no_pass_touches_are_nothing_to_cut() {
    let (c, part) = picked(&[RIGHT_WALL, LEFT_WALL]);
    let e = plan(&raster(1.0), &c, &part).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces");
}

/// The raster never cuts the whole part in place of faces it cannot read: no faces from the
/// caller, a list of another mesh's length, no entries, an entry without triangles, are errors
/// at the selection; picked edges, curves and regions are `unsupported`.
#[test]
fn faces_the_raster_cannot_read_are_errors_at_the_selection() {
    let at = "/setups/0/operations/0/geometry/select/faces";
    let (c, part) = picked(&[TOP]);
    let mut none = c.clone();
    none.faces = None;
    let short = {
        let mut s = c.clone();
        s.faces = Some(Arc::from(vec![Some(TOP); 3]));
        s
    };
    let mut empty = c.clone();
    empty.select = Selection::Faces(vec![]);
    for c in [none, short, empty] {
        let e = plan(&raster(1.0), &c, &part).unwrap_err();
        assert_eq!((e.code, e.pointer.as_str()), (code::INVALID_VALUE, at));
    }
    let mut missing = c.clone();
    missing.select = Selection::Faces(vec![TOP, 42]);
    let e = plan(&raster(1.0), &missing, &part).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, format!("{at}/1"));
    assert!(e.message.contains("face 42"), "{}", e.message);
    for (select, kind) in [
        (Selection::Edges(vec![0]), "edges"),
        (Selection::Curves(vec![0]), "curves"),
        (Selection::Regions(vec![0]), "regions"),
    ] {
        let mut c = c.clone();
        c.select = select;
        let e = plan(&raster(1.0), &c, &part).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED);
        assert_eq!(
            e.pointer,
            format!("/setups/0/operations/0/geometry/select/{kind}")
        );
    }
}
