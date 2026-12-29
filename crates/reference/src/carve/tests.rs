use super::*;
use crate::derive::Carve;
use crate::derive::Cut;
use crate::derive::Removal;
use crate::derive::derived_part;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
    vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(0.0, 0.0, -10.0),
        max: Vec3::new(40.0, 20.0, 0.0),
    }
}

pub(crate) fn volume(mesh: &Mesh) -> f64 {
    assert_eq!(pathcraft_oracle::solid::first_open_edge(mesh), None);
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

pub(crate) fn carve(rings: Vec<Vec<Vec2>>, angle: f64) -> Carve {
    Carve {
        rings,
        depth_per_mm: 1.0 / m::tan(m::deg_to_rad(angle / 2.0)),
        start_depth: 0.0,
        cutting_depth: 50.0,
        bottom: None,
        flat_bottom: false,
        top: None,
    }
}

pub(crate) fn cut(c: Carve) -> Cut {
    Cut {
        bottom: c.bottom.unwrap_or(f64::NEG_INFINITY),
        removal: Removal::Carve(c),
        part: None,
    }
}

/// The height of the mesh's top surface above (x, y): the highest triangle there.
pub(crate) fn top_at(mesh: &Mesh, p: Vec2) -> Option<f64> {
    let mut best: Option<f64> = None;
    for [a, b, c] in mesh.iter_triangles() {
        let (pa, pb, pc) = (v(a.x, a.y), v(b.x, b.y), v(c.x, c.y));
        let d = (pb - pa).cross(pc - pa);
        if d.abs() < 1e-14 {
            continue;
        }
        let l1 = (pb - p).cross(pc - p) / d;
        let l2 = (pc - p).cross(pa - p) / d;
        let l3 = 1.0 - l1 - l2;
        if l1 >= -1e-12 && l2 >= -1e-12 && l3 >= -1e-12 {
            let z = l1 * a.z + l2 * b.z + l3 * c.z;
            best = Some(best.map_or(z, |b: f64| b.max(z)));
        }
    }
    best
}

#[test]
fn a_rectangle_carved_with_a_90_degree_bit_is_a_hip_roof() {
    // A 20 x 10 rectangle: the surface is the distance to the outline below the top, a hip
    // roof upside down of volume b² (3a − b) / 12.
    let mesh = derived_part(
        stock(),
        &[cut(carve(vec![rect(10.0, 5.0, 30.0, 15.0)], 90.0))],
    )
    .unwrap();
    let want = 40.0 * 20.0 * 10.0 - 100.0 * (60.0 - 10.0) / 12.0;
    let got = volume(&mesh);
    assert!((got - want).abs() < 1e-6, "{got} vs {want}");
    // At the centre line 5 mm deep; on the diagonal from a corner, the distance.
    let z = top_at(&mesh, v(20.0, 10.0)).unwrap();
    assert!((z + 5.0).abs() < 1e-9, "{z}");
    let z = top_at(&mesh, v(12.0, 7.0)).unwrap();
    assert!((z + 2.0).abs() < 1e-9, "{z}");
    // Outside the outline the stock top stands.
    assert_eq!(top_at(&mesh, v(5.0, 5.0)), Some(0.0));
}

/// The analytic carved surface: `start + k·ρ` below the top inside the even-odd regions of
/// `rings`, no lower than `floor`; `start − k·dist` below it outside, no higher than the top.
pub(crate) fn analytic(rings: &[Vec<Vec2>], k: f64, start: f64, floor: f64, p: Vec2) -> f64 {
    let d = rings
        .iter()
        .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
        .map(|(a, b)| point_segment_distance(p, a, b))
        .fold(f64::INFINITY, f64::min);
    if crate::derive::even_odd(rings, p) {
        (-start - k * d).max(floor)
    } else {
        (-start + k * d).min(0.0)
    }
}

/// The largest difference (mesh − analytic) above and below, over a grid of the stock.
pub(crate) fn deviation(
    mesh: &Mesh,
    surface: &dyn Fn(Vec2) -> f64,
    lo: Vec2,
    hi: Vec2,
    n: usize,
) -> (f64, f64) {
    let (mut above, mut below) = (0.0f64, 0.0f64);
    for i in 0..=n {
        for j in 0..=n {
            // Off the lattice of the drawing's coordinates.
            let p = v(
                lo.x + (hi.x - lo.x) * (i as f64 + 0.37) / (n as f64 + 1.0),
                lo.y + (hi.y - lo.y) * (j as f64 + 0.61) / (n as f64 + 1.0),
            );
            let z = top_at(mesh, p).unwrap();
            let e = z - surface(p);
            above = above.max(e);
            below = below.max(-e);
        }
    }
    (above, below)
}

/// An L with a reflex corner, and a triangle with a hole.
fn shapes() -> Vec<Vec<Vec2>> {
    vec![
        vec![
            v(3.0, 3.0),
            v(18.0, 3.0),
            v(18.0, 8.0),
            v(9.0, 8.0),
            v(9.0, 17.0),
            v(3.0, 17.0),
        ],
        vec![v(22.0, 2.0), v(38.0, 4.0), v(28.0, 18.0)],
        vec![v(27.0, 7.0), v(29.0, 10.0), v(31.0, 6.5)],
    ]
}

#[test]
fn a_reflex_corner_is_carved_to_the_cone_within_the_facet_tolerance() {
    for angle in [60.0, 90.0, 120.0] {
        let c = carve(shapes(), angle);
        let k = c.depth_per_mm;
        let mesh = derived_part(stock(), &[cut(c)]).unwrap();
        let (above, below) = deviation(
            &mesh,
            &|p| analytic(&shapes(), k, 0.0, f64::NEG_INFINITY, p),
            v(0.0, 0.0),
            v(40.0, 20.0),
            60,
        );
        // Never above the carved surface (no false gouges); below it by at most the facets.
        assert!(above < 1e-9, "{angle}°: {above} above");
        assert!(below <= CONE_FACET_TOL + 1e-9, "{angle}°: {below} below");
    }
}

#[test]
fn the_depth_limits_and_flat_bottom_mode_floor_the_carving() {
    for (cutting, bottom, flat, floor) in [
        // The bit's cutting depth.
        (1.5, None, false, -1.5),
        // heights.bottom above it.
        (5.0, Some(-1.0), false, -1.0),
        // The cutting depth above heights.bottom.
        (0.8, Some(-1.0), false, -0.8),
        // Flat-bottom mode: the floor is heights.bottom.
        (5.0, Some(-1.2), true, -1.2),
    ] {
        let mut c = carve(shapes(), 90.0);
        c.cutting_depth = cutting;
        c.bottom = bottom;
        c.flat_bottom = flat;
        let mesh = derived_part(stock(), &[cut(c)]).unwrap();
        let (above, below) = deviation(
            &mesh,
            &|p| analytic(&shapes(), 1.0, 0.0, floor, p),
            v(0.0, 0.0),
            v(40.0, 20.0),
            50,
        );
        assert!(
            above < 1e-9 && below <= CONE_FACET_TOL + 1e-9,
            "{floor}: {above} {below}"
        );
    }
}

#[test]
fn a_floor_below_the_cutting_depth_or_above_the_start_is_an_error() {
    let mut c = carve(shapes(), 90.0);
    c.cutting_depth = 1.0;
    c.bottom = Some(-2.0);
    c.flat_bottom = true;
    let e = derived_part(stock(), &[cut(c)]).unwrap_err();
    assert!(e.contains("below the bit's cutting depth"), "{e}");
    let mut c = carve(shapes(), 90.0);
    c.start_depth = 1.0;
    c.bottom = Some(-0.5);
    let e = derived_part(stock(), &[cut(c)]).unwrap_err();
    assert!(e.contains("above its start depth"), "{e}");
    let mut c = carve(shapes(), 90.0);
    c.top = Some(-1.0);
    let e = derived_part(stock(), &[cut(c)]).unwrap_err();
    assert!(e.contains("starts at the stock top"), "{e}");
}

#[test]
fn the_start_depth_lowers_the_walls_and_the_cone_cuts_above_it() {
    for (angle, start) in [(90.0, 0.6), (60.0, 1.0)] {
        let mut c = carve(shapes(), angle);
        c.start_depth = start;
        let k = c.depth_per_mm;
        let mesh = derived_part(stock(), &[cut(c)]).unwrap();
        let (above, below) = deviation(
            &mesh,
            &|p| analytic(&shapes(), k, start, f64::NEG_INFINITY, p),
            v(0.0, 0.0),
            v(40.0, 20.0),
            60,
        );
        assert!(above < 1e-9, "{angle}° {start}: {above} above");
        assert!(
            below <= CONE_FACET_TOL + 1e-9,
            "{angle}° {start}: {below} below"
        );
        // The outline lies `start` below the top, and the stock top stands well outside it.
        let z = top_at(&mesh, v(10.0, 3.0)).unwrap();
        assert!((z + start).abs() < 1e-9, "{z}");
        // Snap rounded (D142), the flat top's fan reaches corners where the cone meets it,
        // placed up to half a pixel into the cone: it may lie below the top there by the cone's
        // slope over that, never above it.
        let z = top_at(&mesh, v(1.0, 19.0)).unwrap();
        assert!(z <= 0.0 && z > -crate::terrain::SNAP, "{z}");
    }
}

#[test]
fn a_pocket_clearing_for_the_carving_keeps_off_its_walls() {
    // Flat-bottom mode with the clearing pocket the job's doc asks for: the pocket's allowance
    // is the walls' width at the floor, so the part is the floored carving.
    let floor = -1.5;
    let mut c = carve(shapes(), 90.0);
    c.bottom = Some(floor);
    c.flat_bottom = true;
    let pocket = |a: f64| Cut {
        removal: Removal::Inset {
            rings: shapes(),
            allowance: a,
        },
        bottom: floor,
        part: None,
    };
    let mesh = derived_part(stock(), &[pocket(1.5), cut(c.clone())]).unwrap();
    let (above, below) = deviation(
        &mesh,
        &|p| analytic(&shapes(), 1.0, 0.0, floor, p),
        v(0.0, 0.0),
        v(40.0, 20.0),
        50,
    );
    assert!(
        above < 1e-9 && below <= CONE_FACET_TOL + 1e-9,
        "{above} {below}"
    );
    // A smaller allowance cuts a ledge into the walls at the floor: 0.5 mm in.
    let mesh = derived_part(stock(), &[pocket(1.0), cut(c.clone())]).unwrap();
    let z = top_at(&mesh, v(10.0, 4.2)).unwrap();
    assert!((z - floor).abs() < 1e-9, "{z}");
    let z = top_at(&mesh, v(10.0, 3.8)).unwrap();
    assert!((z + 0.8).abs() < 1e-9, "{z}");
    // Without its carving the inset cannot be measured.
    let e = derived_part(stock(), &[pocket(1.0)]).unwrap_err();
    assert!(e.contains("there is none"), "{e}");
}

#[test]
fn a_carving_cut_out_by_a_profile_has_walls() {
    // The carved shapes, then everything outside a frame cut down to −4 and a pocket into
    // the L's carving: vertical walls where the flat cuts meet the sloped surface.
    let frame = rect(1.0, 1.0, 39.0, 19.0);
    let cuts = [
        cut(carve(shapes(), 90.0)),
        Cut {
            removal: Removal::Outside(vec![frame.clone()]),
            bottom: -4.0,
            part: None,
        },
        Cut {
            removal: Removal::Inside(vec![rect(4.0, 10.0, 8.0, 16.0)]),
            bottom: -2.5,
            part: None,
        },
    ];
    let mesh = derived_part(stock(), &cuts).unwrap();
    let surface = |p: Vec2| {
        let mut z = analytic(&shapes(), 1.0, 0.0, f64::NEG_INFINITY, p);
        if !crate::derive::even_odd(std::slice::from_ref(&frame), p) {
            z = z.min(-4.0);
        }
        if crate::derive::even_odd(&[rect(4.0, 10.0, 8.0, 16.0)], p) {
            z = z.min(-2.5);
        }
        z
    };
    let (above, below) = deviation(&mesh, &surface, v(0.0, 0.0), v(40.0, 20.0), 50);
    assert!(
        above < 1e-9 && below <= CONE_FACET_TOL + 1e-9,
        "{above} {below}"
    );
}

#[test]
fn a_wall_through_the_stock_bottom_is_an_error() {
    let mut s = stock();
    s.min.z = -2.0;
    let e = derived_part(s, &[cut(carve(shapes(), 90.0))]).unwrap_err();
    assert!(e.contains("stock's bottom"), "{e}");
}
