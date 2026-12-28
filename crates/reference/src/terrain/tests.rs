use super::*;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(0.0, 0.0, -5.0),
        max: Vec3::new(10.0, 10.0, 0.0),
    }
}

fn cell(poly: Vec<Vec2>, z: Affine) -> Cell {
    Cell { poly, z }
}

fn volume(mesh: &Mesh) -> f64 {
    assert_eq!(pathcraft_oracle::solid::first_open_edge(mesh), None);
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

#[test]
fn cells_with_t_junctions_and_steps_make_a_closed_solid() {
    // Left half a slope from 0 down to −2; the right half split in two at y = 3 (a corner on
    // the left half's edge), one cell flat at −1 (a step), one cut through.
    let slope = Affine {
        a: -0.4,
        b: 0.0,
        c: 0.0,
    };
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(5.0, 0.0), v(5.0, 10.0), v(0.0, 10.0)],
            slope,
        ),
        cell(
            vec![v(5.0, 0.0), v(10.0, 0.0), v(10.0, 3.0), v(5.0, 3.0)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(5.0, 3.0), v(10.0, 3.0), v(10.0, 10.0), v(5.0, 10.0)],
            Affine::constant(-7.0),
        ),
    ];
    let mesh = terrain(stock(), &cells).unwrap();
    // Slope: 50 mm² at a mean height 4 above the bottom; the flat cell 15 mm² at 4.
    let want = 50.0 * 4.0 + 15.0 * 4.0;
    assert!((volume(&mesh) - want).abs() < 1e-9, "{}", volume(&mesh));
}

#[test]
fn a_gap_between_cells_is_an_error() {
    let cells = [cell(
        vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 9.0), v(0.0, 9.0)],
        Affine::constant(0.0),
    )];
    let e = terrain(stock(), &cells).unwrap_err();
    assert!(e.contains("cover"), "{e}");
}

#[test]
fn hostile_heights_are_errors_not_panics() {
    let cells = [cell(
        vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)],
        Affine::constant(f64::NAN),
    )];
    assert!(terrain(stock(), &cells).is_err());
}

/// Issue #529: a nearly vertical edge whose top end lies on a grid column's boundary. Its ends
/// are 2e-15 mm apart in x, in columns 299 and 300, and the edge enters column 300 only at its
/// top end. The right cells' shared corner (15, 10) lies within `ON_EDGE` of the edge but in
/// column 300, where the edge's own y range is the single point y = 30: it must still be found
/// and inserted, or the two sides of the edge do not match and the mesh reads as a gap.
#[test]
fn a_corner_on_a_nearly_vertical_edge_at_a_column_boundary_is_found() {
    let stock = Aabb3 {
        min: Vec3::new(0.0, 0.0, -5.0),
        max: Vec3::new(30.0, 30.0, 0.0),
    };
    let x_lo = 14.999_999_999_999_998;
    assert!(15.0 - x_lo > 0.0 && 15.0 - x_lo < 1e-14);
    assert_eq!(Welder::key(v(15.0, 0.0)).0, 300);
    assert_eq!(Welder::key(v(x_lo, 0.0)).0, 299);
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(x_lo, 0.0), v(15.0, 30.0), v(0.0, 30.0)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(x_lo, 0.0), v(30.0, 0.0), v(30.0, 10.0), v(15.0, 10.0)],
            Affine::constant(-2.0),
        ),
        cell(
            vec![v(15.0, 10.0), v(30.0, 10.0), v(30.0, 30.0), v(15.0, 30.0)],
            Affine::constant(-3.0),
        ),
    ];
    let mesh = terrain(stock, &cells).unwrap();
    // 450 mm² 4 above the bottom, 150 mm² at 3 and 300 mm² at 2.
    let want = 450.0 * 4.0 + 150.0 * 3.0 + 300.0 * 2.0;
    assert!((volume(&mesh) - want).abs() < 1e-6, "{}", volume(&mesh));
    // The same with the edge running down instead of up, and mirrored about x = 15.
    let m = |p: Vec2| v(30.0 - p.x, p.y);
    let mirrored: Vec<Cell> = cells
        .iter()
        .map(|c| cell(c.poly.iter().rev().map(|&p| m(p)).collect(), c.z))
        .collect();
    let mesh = terrain(stock, &mirrored).unwrap();
    assert!((volume(&mesh) - want).abs() < 1e-6, "{}", volume(&mesh));
}

/// #143: a sliver 5e-9 mm wide between two cells, as clipping each triangle on its own leaves
/// where the design and the margin meet. Its middle corner lies within a pixel of its own long
/// edge and of the neighbours' edges; inserted into them by distance it folded the loops back
/// ("faces of the derived part overlap"). Snap rounded (D142) it closes up.
#[test]
fn a_sliver_narrower_than_a_pixel_closes_up() {
    let tip = v(5.0 + 5e-9, 5.0);
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(5.0, 0.0), v(5.0, 10.0), v(0.0, 10.0)],
            Affine::constant(-1.0),
        ),
        cell(vec![v(5.0, 0.0), tip, v(5.0, 10.0)], Affine::constant(-2.0)),
        cell(
            vec![v(5.0, 0.0), v(10.0, 0.0), v(10.0, 5.0), tip],
            Affine::constant(-3.0),
        ),
        cell(
            vec![tip, v(10.0, 5.0), v(10.0, 10.0), v(5.0, 10.0)],
            Affine::constant(-3.0),
        ),
    ];
    let mesh = terrain(stock(), &cells).unwrap();
    // 50 mm² 4 above the bottom and 50 mm² at 2; the sliver is gone.
    let want = 50.0 * 4.0 + 50.0 * 2.0;
    assert!((volume(&mesh) - want).abs() < 1e-6, "{}", volume(&mesh));
}

/// Two copies of one corner a float step apart, on either side of a pixel's border: 4.46484375
/// is 44 648 437.5 steps of [`SNAP`], a dyadic coordinate that designs give. Welded first, they
/// snap to one pixel; snapped apart, the edges from them did not match ("gap").
#[test]
fn copies_of_a_corner_across_a_pixel_border_are_one() {
    let y: f64 = 4.464_843_75;
    let down = f64::from_bits(y.to_bits() - 1);
    assert_ne!(Hot::pixel(v(5.0, y)), Hot::pixel(v(5.0, down)));
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, y), v(5.0, y), v(0.0, y)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(0.0, y), v(5.0, y), v(5.0, 10.0), v(0.0, 10.0)],
            Affine::constant(-2.0),
        ),
        cell(
            vec![v(5.0, down), v(10.0, y), v(10.0, 10.0), v(5.0, 10.0)],
            Affine::constant(-3.0),
        ),
    ];
    let mesh = terrain(stock(), &cells).unwrap();
    let want = 10.0 * y * 4.0 + 5.0 * (10.0 - y) * 3.0 + 5.0 * (10.0 - y) * 2.0;
    assert!((volume(&mesh) - want).abs() < 1e-6, "{}", volume(&mesh));
}

/// A cell whose snapped loop runs along an edge both ways and through one pixel twice
/// (Hobby's weakly simple polygon) splits into simple loops that keep its part on their left.
#[test]
fn a_weakly_simple_loop_splits_into_simple_loops() {
    let keys = [
        (0, 0),
        (10, 0),
        (10, 10),
        (20, 10),
        (20, 20),
        (10, 20),
        (0, 10),
    ];
    // 0 → 1 → 2 → 3 → 4 → 5 → 2 → 6: a pinch at 2; and a bridge 6 → 0 → 6 put in front.
    let ids = [0, 1, 2, 3, 4, 5, 2, 6, 0, 6];
    let mut got: Vec<Vec<u32>> = lobes(&ids, &keys)
        .into_iter()
        .filter_map(|l| cleaned(l, &keys))
        .collect();
    for l in &mut got {
        let k = l.iter().enumerate().min_by_key(|x| x.1).map_or(0, |x| x.0);
        l.rotate_left(k);
    }
    got.sort();
    assert_eq!(got, vec![vec![0, 1, 2, 6], vec![2, 3, 4, 5]]);
}
