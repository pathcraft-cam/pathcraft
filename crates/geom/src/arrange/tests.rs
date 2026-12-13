use super::*;
use crate::triangulate;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
    vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]
}

fn area(a: &Arrangement, ring: &[u32]) -> f64 {
    ring_area(&a.vertices, ring)
}

fn face_area(a: &Arrangement, f: &Face) -> f64 {
    area(a, &f.outer) + f.holes.iter().map(|h| area(a, h)).sum::<f64>()
}

/// Every bounded face triangulates, and the face areas add up to `total`.
fn check(a: &Arrangement, total: f64) {
    let mut sum = 0.0;
    for f in &a.faces {
        let t = triangulate(&a.vertices, &f.outer, &f.holes).unwrap();
        let ta: f64 = t
            .iter()
            .map(|t| {
                let [p, q, r] = t.map(|i| a.vertices[i as usize]);
                (q - p).cross(r - p) / 2.0
            })
            .sum();
        assert!(
            (ta - face_area(a, f)).abs() < 1e-6,
            "{ta} vs {}",
            face_area(a, f)
        );
        sum += ta;
    }
    assert!((sum - total).abs() < 1e-6, "{sum} vs {total}");
    // An edge may have one face on both sides (a sliver ring bridging two others); it then
    // lies inside that face's boundary, traversed both ways.
    for e in &a.edges {
        if let (Some(l), Some(r)) = (e.left, e.right)
            && l == r
        {
            let f = &a.faces[l as usize];
            let n = f.outer.len();
            assert!(
                (0..n).any(|i| f.outer[i] == e.a && f.outer[(i + 1) % n] == e.b)
                    || f.holes.iter().any(|h| h.contains(&e.a)),
                "{e:?}"
            );
        }
    }
}

#[test]
fn two_overlapping_squares_make_three_faces() {
    let a = arrange(
        &[rect(0.0, 0.0, 10.0, 10.0), rect(5.0, 5.0, 15.0, 15.0)],
        1000,
    )
    .unwrap();
    assert_eq!(a.faces.len(), 3);
    // Union area 175.
    check(&a, 175.0);
}

#[test]
fn nested_rings_become_holes() {
    let a = arrange(
        &[
            rect(0.0, 0.0, 20.0, 20.0),
            rect(5.0, 5.0, 15.0, 15.0),
            rect(8.0, 8.0, 12.0, 12.0),
        ],
        1000,
    )
    .unwrap();
    assert_eq!(a.faces.len(), 3);
    let holes: Vec<usize> = a.faces.iter().map(|f| f.holes.len()).collect();
    assert_eq!(holes.iter().sum::<usize>(), 2);
    check(&a, 400.0);
}

#[test]
fn shared_edges_and_touching_corners() {
    // Two squares sharing part of an edge, one touching the first at a corner only, all inside
    // a big rectangle sharing its bottom edge.
    let a = arrange(
        &[
            rect(0.0, 0.0, 40.0, 20.0),
            rect(0.0, 0.0, 10.0, 10.0),
            rect(10.0, 5.0, 20.0, 15.0),
            rect(20.0, 15.0, 25.0, 20.0),
        ],
        1000,
    )
    .unwrap();
    check(&a, 800.0);
    // The three squares, and the rest in two faces: the chain of squares from the left edge
    // to the top cuts it, through the corner B and C share.
    assert_eq!(a.faces.len(), 5);
}

#[test]
fn circles_and_a_slot_cross() {
    let circle = |cx: f64, cy: f64, r: f64, n: usize| -> Vec<Vec2> {
        (0..n)
            .map(|i| {
                let t = 2.0 * crate::m::PI * i as f64 / n as f64;
                v(cx + r * crate::m::cos(t), cy + r * crate::m::sin(t))
            })
            .collect()
    };
    let rings = vec![
        rect(-50.0, -50.0, 50.0, 50.0),
        circle(0.0, 0.0, 20.0, 400),
        circle(15.0, 0.0, 10.0, 300),
        rect(-30.0, -2.0, 30.0, 2.0),
    ];
    let a = arrange(&rings, 100_000).unwrap();
    check(&a, 10_000.0);
}

#[test]
fn limits_and_bad_input() {
    assert!(matches!(
        arrange(&[rect(0.0, 0.0, 1.0, 1.0)], 3),
        Err(GeomError::TooComplex { .. })
    ));
    assert!(matches!(
        arrange(&[vec![v(0.0, 0.0), v(f64::NAN, 1.0), v(1.0, 0.0)]], 100),
        Err(GeomError::NonFinite { .. })
    ));
    // Degenerate rings bound nothing.
    let a = arrange(&[vec![v(0.0, 0.0), v(1.0, 0.0)], vec![]], 100).unwrap();
    assert!(a.faces.is_empty() && a.edges.is_empty());
}

/// Random rectangles and triangles: the faces always tile the union exactly.
#[test]
fn random_overlays_tile_the_union() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for case in 0..300 {
        let n = 2 + case % 6;
        let mut rings = vec![rect(0.0, 0.0, 10.0, 10.0)];
        for _ in 0..n {
            // Snap to a coarse grid half of the time: shared edges, touching corners, T-joins.
            let snap = case % 2 == 0;
            let coin = rnd();
            let mut c = || {
                let x = rnd() * 10.0;
                if snap { (x * 2.0).round() / 2.0 } else { x }
            };
            if coin < 0.5 {
                let (x0, x1, y0, y1) = (c(), c(), c(), c());
                if (x1 - x0).abs() > 0.1 && (y1 - y0).abs() > 0.1 {
                    rings.push(rect(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)));
                }
            } else {
                let tri = vec![v(c(), c()), v(c(), c()), v(c(), c())];
                rings.push(tri);
            }
        }
        let a = arrange(&rings, 100_000).unwrap();
        // Everything lies in the 10 x 10 square, so the faces tile it.
        check(&a, 100.0);
    }
}

/// Star polygons and circles with many vertices, free or snapped to a coarse grid (shared
/// vertices, collinear runs, pinches), nested and overlapping.
#[test]
fn random_stars_and_circles_tile_the_square() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let cases: usize = std::env::var("PATHCRAFT_STRESS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    for case in 0..cases {
        let snap = match case % 3 {
            0 => None,
            1 => Some(0.25),
            _ => Some(0.05),
        };
        let q = |x: f64| snap.map_or(x, |g| (x / g).round() * g);
        let mut rings = vec![rect(0.0, 0.0, 20.0, 20.0)];
        for _ in 0..1 + case % 5 {
            let (cx, cy) = (2.0 + rnd() * 16.0, 2.0 + rnd() * 16.0);
            let r = 0.5
                + rnd()
                    * 1.5_f64
                        .min(cx - 0.1)
                        .min(cy - 0.1)
                        .min(19.9 - cx)
                        .min(19.9 - cy)
                        .max(0.5);
            let n = 3 + (rnd() * 60.0) as usize;
            let star = rnd() < 0.5;
            let ring: Vec<Vec2> = (0..n)
                .map(|i| {
                    let t = 2.0 * crate::m::PI * i as f64 / n as f64;
                    let rr = if star && i % 2 == 1 {
                        r * (0.3 + 0.6 * rnd())
                    } else {
                        r * 3.0
                    };
                    let rr = rr.min(cx).min(cy).min(20.0 - cx).min(20.0 - cy);
                    v(q(cx + rr * crate::m::cos(t)), q(cy + rr * crate::m::sin(t)))
                })
                .collect();
            rings.push(ring);
        }
        let a = match arrange(&rings, 100_000) {
            Ok(a) => a,
            Err(e) => panic!("case {case}: {e}"),
        };
        let mut sum = 0.0;
        for f in &a.faces {
            let t = match triangulate(&a.vertices, &f.outer, &f.holes) {
                Ok(t) => t,
                Err(e) => panic!("case {case}: {e}"),
            };
            sum += t
                .iter()
                .map(|t| {
                    let [p, q, r] = t.map(|i| a.vertices[i as usize]);
                    (q - p).cross(r - p) / 2.0
                })
                .sum::<f64>();
        }
        assert!((sum - 400.0).abs() < 1e-6, "case {case}: {sum}");
    }
}

/// The cancellable arrangement checks its token while it intersects the segments, looks for
/// the segments each vertex lies on and merges their split points: a cancel at any of its
/// checkpoints stops it there, and an unset token gives what `arrange` gives.
#[test]
fn a_cancel_stops_the_arrangement_at_its_checkpoint() {
    // A grid of overlapping squares: enough segments for several checkpoints in both steps.
    let rings: Vec<Vec<Vec2>> = (0..20)
        .flat_map(|i| {
            (0..20).map(move |j| {
                let (x, y) = (i as f64 * 0.7, j as f64 * 0.7);
                rect(x, y, x + 1.0, y + 1.0)
            })
        })
        .collect();
    let plain = arrange(&rings, 1_000_000).unwrap();
    let counter = Cancel::new();
    assert_eq!(
        arrange_cancellable(&rings, 1_000_000, &counter).unwrap(),
        plain
    );
    // Two steps check every SEGMENTS_PER_CHECK segments and one every SEGMENTS_PER_CHECK
    // vertices, from the first.
    let n = counter.checks();
    let segments = 4 * rings.len();
    assert_eq!(
        n as usize,
        2 * segments.div_ceil(SEGMENTS_PER_CHECK)
            + plain.vertices.len().div_ceil(SEGMENTS_PER_CHECK),
        "{n}"
    );
    for k in 0..n {
        let c = Cancel::after(k);
        assert_eq!(
            arrange_cancellable(&rings, 1_000_000, &c),
            Err(ArrangeError::Cancelled),
            "at checkpoint {k}"
        );
        assert_eq!(c.checks(), k + 1, "at checkpoint {k}");
    }
    let c = Cancel::after(n);
    assert_eq!(arrange_cancellable(&rings, 1_000_000, &c).unwrap(), plain);
    // Errors other than a cancel are the plain arrangement's.
    assert_eq!(
        arrange_cancellable(&[rect(0.0, 0.0, 1.0, 1.0)], 3, &Cancel::new()),
        Err(ArrangeError::Geom(GeomError::TooComplex { limit: 3 }))
    );
}

/// No edge of `a` has one face on both sides, and no boundary visits a vertex twice.
fn simple_faces(a: &Arrangement) {
    for e in &a.edges {
        assert!(e.left != e.right, "{e:?}");
    }
    for f in &a.faces {
        for ring in std::iter::once(&f.outer).chain(&f.holes) {
            let mut seen = ring.clone();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), ring.len(), "{ring:?}");
        }
    }
}

#[test]
fn a_vertex_beside_an_edge_whose_end_was_merged_splits_it() {
    // Z-level roughing of a part whose vertical cylinder wall runs tangentially into a tapered
    // skirt: next to their common edge the sections of successive levels differ by a sliver
    // that starts with no width, so the rings of a level's material meet at shallow angles
    // (about 1e-3 rad) and run along each other. There a ring's corner `b` lay 1.5e-9 mm
    // beside another ring's edge, ending just short of it, so no crossing was found; the edge's
    // far end had been merged with a point 5e-8 mm away, which put the edge as drawn on the
    // other side of the corner. The two edges into the corner crossed the drawn edge without a
    // vertex, the faces' boundaries ran back and forth along each other, and offsetting such a
    // boundary failed to close a curve.
    let b = v(4.0, -2e-9);
    let sliver = vec![v(0.0, -0.005), b, v(10.0, -5e-8)];
    let triangle = vec![v(0.0, 0.0), v(10.0, 0.0), v(5.0, 5.0)];
    for rings in [
        [sliver.clone(), triangle.clone()],
        [triangle.clone(), sliver.clone()],
    ] {
        let a = arrange(&rings, 1000).unwrap();
        assert_eq!(a.faces.len(), 2);
        check(&a, 25.0 + 0.015);
        simple_faces(&a);
        // The corner is a vertex of both faces: the triangle's edge runs through it.
        let at_b = a
            .vertices
            .iter()
            .position(|p| (*p - b).length() < 1e-12)
            .unwrap() as u32;
        assert!(a.faces.iter().all(|f| f.outer.contains(&at_b)));
    }
}

#[test]
fn a_vertex_within_the_tolerance_of_an_edge_splits_it_wherever_it_lies() {
    // The corner of the sliver at every offset from the triangle's edge up to the merging
    // tolerance, on either side, and at shallow and steep angles of the edge that ends there.
    for dy in [
        -9e-8, -2e-8, -1.5e-9, -1e-12, 0.0, 1e-12, 1.5e-9, 2e-8, 9e-8,
    ] {
        for depth in [0.005, 0.5, 3.0] {
            for end in [-5e-8, 0.0, 5e-8] {
                let b = v(4.0, dy);
                let sliver = vec![v(0.0, -depth), b, v(10.0, end)];
                let triangle = vec![v(0.0, 0.0), v(10.0, 0.0), v(5.0, 5.0)];
                let a = arrange(&[sliver, triangle], 1000).unwrap();
                assert_eq!(a.faces.len(), 2, "{dy} {depth} {end}");
                check(&a, 25.0 + 3.0 * depth);
                simple_faces(&a);
            }
        }
    }
}

#[test]
fn a_vertex_across_a_grid_cell_edge_from_a_segment_splits_it() {
    // Unit squares only, so the grid over the segments' boxes has unit cells and the first
    // square's sides lie on cell edges. A second square's corner lies 1e-9 mm outside the
    // middle of one of those sides, in the next cell, on every side in turn and at several
    // places of the grid.
    for k in [-3.0, 0.0, 1.0, 64.0] {
        for (dx, dy) in [(-1.0f64, 0.0f64), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            let a = rect(k, k, k + 1.0, k + 1.0);
            // Half a side along the shared side, a side and 1e-9 mm away across it.
            let (sx, sy): (f64, f64) = (
                dx * (1.0 + 1e-9) + dy.abs() * 0.5,
                dy * (1.0 + 1e-9) + dx.abs() * 0.5,
            );
            let b = rect(k + sx, k + sy, k + sx + 1.0, k + sy + 1.0);
            for rings in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
                let arr = arrange(&rings, 1000).unwrap();
                assert_eq!(arr.faces.len(), 2, "{k} {dx} {dy}");
                check(&arr, 2.0);
                simple_faces(&arr);
                // Each square's corner on the shared side is a vertex of both faces.
                let shared = arr
                    .vertices
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| arr.faces.iter().all(|f| f.outer.contains(&(*i as u32))))
                    .count();
                assert_eq!(shared, 2, "{k} {dx} {dy}");
            }
        }
    }
}
