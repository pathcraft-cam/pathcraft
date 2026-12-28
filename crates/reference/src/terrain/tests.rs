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

/// Two copies of one corner a float step apart, on either side of a pixel's border (an odd
/// multiple of half of [`SNAP`]). Welded first, they snap to one pixel; snapped apart, the edges
/// from them did not match ("gap").
#[test]
fn copies_of_a_corner_across_a_pixel_border_are_one() {
    let y: f64 = 4.464_843_75 + 0.5 * SNAP;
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

/// Review of #246: a T-junction one float step across a pixel's border. The bottom cell's edge
/// runs one step below the border, the top cells' middle corner sits on it. The edge must still
/// pass the corner's pixel, or the two sides of it do not match ("gap"). With the 1e-7 mm grid
/// the review's 4.46484375, an odd multiple of 1/256 mm, lay on a border; on the 2⁻²³ grid
/// (D170) it lies inside a pixel and the cells make a closed solid. On a border of that grid
/// itself it is the limit the module states: refused, never repaired.
#[test]
fn a_t_junction_a_float_step_across_a_pixel_border_matches() {
    t_junction_at(4.464_843_75).unwrap();
    let e = t_junction_at(4.464_843_75 + 0.5 * SNAP).unwrap_err();
    assert!(e.contains("gap"), "{e}");
}

fn t_junction_at(y: f64) -> Result<(), String> {
    let below = f64::from_bits(y.to_bits() - 1);
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, below), v(0.0, below)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(0.0, below), v(5.0, y), v(5.0, 10.0), v(0.0, 10.0)],
            Affine::constant(-2.0),
        ),
        cell(
            vec![v(5.0, y), v(10.0, below), v(10.0, 10.0), v(5.0, 10.0)],
            Affine::constant(-3.0),
        ),
    ];
    let mesh = terrain(stock(), &cells)?;
    let want = 10.0 * y * 4.0 + 5.0 * (10.0 - y) * 3.0 + 5.0 * (10.0 - y) * 2.0;
    assert!((volume(&mesh) - want).abs() < 1e-6, "{}", volume(&mesh));
    Ok(())
}

/// Partitions of the stock into a grid of quadrilaterals whose corners each cell computes on
/// its own, apart by up to `2 · jitter` (mm): how many [`terrain`] refuses, of `n`.
fn jittered_refusals(n: u64, jitter: f64) -> usize {
    // A small linear congruential generator: the same partitions on every run.
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut refused = 0;
    for _ in 0..n {
        // Grid lines: the stock's sides and three inner lines each way, anywhere.
        let mut xs = vec![0.0, 10.0];
        let mut ys = vec![0.0, 10.0];
        for _ in 0..3 {
            xs.push(1.0 + 8.0 * next());
            ys.push(1.0 + 8.0 * next());
        }
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        let mut cells = Vec::new();
        for i in 0..4 {
            for j in 0..4 {
                // Corners off the stock's rim move freely; on it they stay on it.
                let mut jit = |x: f64, rim: bool| {
                    if rim {
                        x
                    } else {
                        x + jitter * (2.0 * next() - 1.0)
                    }
                };
                let mut p = |a: usize, b: usize| {
                    let (x, y) = (xs[a], ys[b]);
                    v(jit(x, a == 0 || a == 4), jit(y, b == 0 || b == 4))
                };
                let poly = vec![p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
                let z = -1.0 - (i * 4 + j) as f64 * 0.1;
                cells.push(cell(poly, Affine::constant(z)));
            }
        }
        if terrain(stock(), &cells).is_err() {
            refused += 1;
        }
    }
    refused
}

/// Review of #246: cells that compute their shared corners apart by less than [`WELD`] (here
/// up to 6e-10 mm) make a closed solid every time. Copies farther apart than that are the
/// limit the module states: snap rounding keeps the input's topology, so a corner left off its
/// neighbour's edge across a pixel's border stays off it (at ±6e-9 mm, 174 of these 400 are
/// refused).
#[test]
fn partitions_whose_cells_compute_their_corners_within_the_weld_make_closed_solids() {
    assert_eq!(jittered_refusals(400, 3e-10), 0);
}

/// Review of #246 (AGENTS.md rule 3): an edge across a stock of 1e9 mm would file 2e10 grid
/// columns to look for crossings; past [`MAX_CELLS`] entries it is an error, not a hang.
#[test]
fn an_edge_too_long_to_file_is_an_error() {
    let stock = Aabb3 {
        min: Vec3::new(0.0, 0.0, -5.0),
        max: Vec3::new(1e9, 10.0, 0.0),
    };
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(5e8, 0.0), v(5e8, 10.0), v(0.0, 10.0)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(5e8, 0.0), v(1e9, 0.0), v(1e9, 10.0), v(5e8, 10.0)],
            Affine::constant(-2.0),
        ),
    ];
    let e = terrain(stock, &cells).unwrap_err();
    assert!(e.contains("more than"), "{e}");
}

/// The heights of two flat cells at the corners of their common edge (x = 5): one corner per
/// height there, top and bottom.
fn heights_on_the_common_edge(step: f64) -> usize {
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(5.0, 0.0), v(5.0, 10.0), v(0.0, 10.0)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(5.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(5.0, 10.0)],
            Affine::constant(-1.0 - step),
        ),
    ];
    let mesh = terrain(stock(), &cells).unwrap();
    let vol = volume(&mesh);
    // 100 mm² at 4 mm above the bottom, less the step at most.
    assert!(vol <= 400.0 && vol > 400.0 - 100.0 * step, "{vol}");
    let mut zs: Vec<f64> = mesh
        .iter_triangles()
        .flatten()
        .filter(|p| p.x == 5.0 && p.y == 0.0)
        .map(|p| p.z)
        .collect();
    zs.sort_by(f64::total_cmp);
    zs.dedup();
    zs.len()
}

/// SAME_HEIGHT (2e-7 mm, D170): heights at a corner closer than it are one, so two flat cells
/// a step just under it apart meet without a wall; a step just past it keeps both heights,
/// joined by a wall.
#[test]
fn heights_within_same_height_merge_and_ones_past_it_keep_a_wall() {
    // The bottom and one top height.
    assert_eq!(heights_on_the_common_edge(1.9e-7), 2);
    // The bottom and two top heights.
    assert_eq!(heights_on_the_common_edge(2.1e-7), 3);
    assert_eq!(heights_on_the_common_edge(3e-7), 3);
}
