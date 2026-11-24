//! Bridged unions: one simple counter-clockwise polygon that holds every ring, hardly larger
//! than the rings together, and `None` where no bridge fits.

use super::*;
use crate::MAX_VERTICES;
use crate::shape::convex_hull;

const W: f64 = 0.1;

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
    vec![
        Vec2::new(x0, y0),
        Vec2::new(x1, y0),
        Vec2::new(x1, y1),
        Vec2::new(x0, y1),
    ]
}

/// A regular polygon of `n` corners about (`cx`, `cy`), the first at `phase` turns.
fn disc(cx: f64, cy: f64, r: f64, n: usize, phase: f64) -> Vec<Vec2> {
    (0..n)
        .map(|k| {
            let (sin, cos) = pathcraft_geom::m::sin_cos_deg(360.0 * (k as f64 / n as f64 + phase));
            Vec2::new(cx + r * cos, cy + r * sin)
        })
        .collect()
}

fn area(p: &[Vec2]) -> f64 {
    area2(p) / 2.0
}

/// No two edges that do not adjoin touch (every pair compared).
fn is_simple(p: &[Vec2]) -> bool {
    (0..p.len()).all(|e| clear(p, e, std::iter::empty()))
}

/// `q` inside `p` or on its boundary.
fn holds(p: &[Vec2], q: Vec2) -> bool {
    inside(p, q) || edges(p).any(|(a, b)| (q - closest(q, a, b)).length() < 1e-9)
}

/// The union is simple, counter-clockwise and holds every ring's corners and edge midpoints
/// (with a simple boundary that crosses no ring, that is the whole ring).
fn assert_union(rings: &[Vec<Vec2>], u: &[Vec2]) {
    assert!(is_simple(u), "not simple: {u:?}");
    assert!(area(u) > 0.0);
    for (k, r) in rings.iter().enumerate() {
        for (a, b) in edges(r) {
            assert!(holds(u, a), "ring {k}: {a} is outside");
            assert!(holds(u, (a + b) * 0.5), "ring {k}: an edge leaves");
        }
    }
}

#[test]
fn two_rectangles_are_joined_by_a_strip() {
    let rings = [rect(0.0, 0.0, 10.0, 10.0), rect(20.0, 0.0, 30.0, 5.0)];
    let u = bridged(&rings, W, MAX_VERTICES).unwrap();
    assert_union(&rings, &u);
    // The two rectangles and a bridge 10 long and 0.1 wide; their hull is 250 mm².
    assert!((area(&u) - 151.0).abs() < 1e-9, "{}", area(&u));
    let all: Vec<Vec2> = rings.iter().flatten().copied().collect();
    assert!((area(&convex_hull(&all)) - 250.0).abs() < 1e-9);
    // The mouths lie at corners, so each adds one vertex.
    assert_eq!(u.len(), 10);
    // The order and direction of the rings do not matter to what is held.
    let mut cw = rings[1].clone();
    cw.reverse();
    let v = bridged(&[cw, rings[0].clone()], W, MAX_VERTICES).unwrap();
    assert_union(&rings, &v);
    assert!((area(&v) - 151.0).abs() < 1e-9);
    // One ring alone stays itself.
    assert_eq!(bridged(&rings[..1], W, MAX_VERTICES).unwrap(), rings[0]);
}

/// A mouth in the middle of an edge adds two vertices; a wide bridge takes a short edge whole.
#[test]
fn a_mouth_is_cut_where_the_rings_are_nearest() {
    // A triangle pointing at the middle of a wall.
    let wall = rect(0.0, 0.0, 2.0, 40.0);
    let tip = vec![
        Vec2::new(5.0, 20.0),
        Vec2::new(15.0, 15.0),
        Vec2::new(15.0, 25.0),
    ];
    let rings = [wall, tip];
    let u = bridged(&rings, W, MAX_VERTICES).unwrap();
    assert_union(&rings, &u);
    assert_eq!(u.len(), 4 + 3 + 3);
    assert!(area(&u) < 80.0 + 50.0 + 3.0 * W + 1e-9);
    assert!(u.iter().any(|p| p.x == 2.0 && (p.y - 19.95).abs() < 1e-9));
    assert!(u.iter().any(|p| p.x == 2.0 && (p.y - 20.05).abs() < 1e-9));
    // Two 1 mm squares and a bridge 4 mm wide: the facing edges are the mouths.
    let rings = [rect(0.0, 0.0, 1.0, 1.0), rect(3.0, 0.0, 4.0, 1.0)];
    let u = bridged(&rings, 4.0, MAX_VERTICES).unwrap();
    assert_union(&rings, &u);
    assert_eq!(u.len(), 8);
    assert!((area(&u) - 4.0).abs() < 1e-9);
}

/// Pieces in a row, around a corner and round ones: one polygon far smaller than the hull.
#[test]
fn many_pieces_are_one_polygon() {
    let rings = vec![
        // An L whose arms embrace a disc, and pieces off its ends.
        vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(60.0, 0.0),
            Vec2::new(60.0, 8.0),
            Vec2::new(8.0, 8.0),
            Vec2::new(8.0, 60.0),
            Vec2::new(0.0, 60.0),
        ],
        disc(30.0, 30.0, 12.0, 48, 0.013),
        rect(70.0, 0.0, 90.0, 8.0),
        disc(4.0, 75.0, 6.0, 31, 0.3),
        rect(64.0, 40.0, 70.0, 46.0),
        disc(80.0, 80.0, 3.0, 12, 0.0),
    ];
    let u = bridged(&rings, W, MAX_VERTICES).unwrap();
    assert_union(&rings, &u);
    let sum: f64 = rings.iter().map(|r| area(r)).sum();
    let all: Vec<Vec2> = rings.iter().flatten().copied().collect();
    let hull = area(&convex_hull(&all));
    // Five bridges, none longer than 60 mm.
    assert!(
        area(&u) >= sum && area(&u) < sum + 5.0 * 60.0 * W,
        "{}",
        area(&u)
    );
    assert!(area(&u) < 0.4 * hull, "{} of {hull}", area(&u));
    let n: usize = rings.iter().map(Vec::len).sum();
    assert!(u.len() >= n && u.len() <= n + 4 * 5);
    // The same rings give the same polygon bit for bit.
    assert_eq!(bridged(&rings, W, MAX_VERTICES).unwrap(), u);
}

/// Convex pieces scattered over a grid, one per cell: every union is simple, holds its pieces
/// and adds only the bridges' area.
#[test]
fn scattered_pieces_always_give_a_union_that_holds_them() {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        // xorshift64 (G. Marsaglia, "Xorshift RNGs", 2003).
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut joined = 0;
    for case in 0..60 {
        let cells = 2 + case % 4;
        let mut rings = Vec::new();
        for i in 0..cells {
            for j in 0..cells {
                if next() < 0.25 {
                    continue;
                }
                let r = 1.0 + 7.0 * next();
                let cx = 20.0 * i as f64 + 10.0 + (9.0 - r) * (2.0 * next() - 1.0);
                let cy = 20.0 * j as f64 + 10.0 + (9.0 - r) * (2.0 * next() - 1.0);
                let n = 3 + (next() * 9.0) as usize;
                rings.push(disc(cx, cy, r, n, next()));
            }
        }
        if rings.len() < 2 {
            continue;
        }
        let Some(u) = bridged(&rings, W, MAX_VERTICES) else {
            continue;
        };
        joined += 1;
        assert_union(&rings, &u);
        let sum: f64 = rings.iter().map(|r| area(r)).sum();
        let span = 20.0 * cells as f64 * std::f64::consts::SQRT_2;
        let most = sum + rings.len() as f64 * span * W;
        assert!(area(&u) >= sum - 1e-9 && area(&u) < most, "case {case}");
    }
    // A bridge fails only by chance (a neighbour within its width): hardly ever here.
    assert!(joined >= 55, "{joined}");
}

#[test]
fn a_ring_inside_another_is_dropped() {
    let outer = rect(0.0, 0.0, 30.0, 30.0);
    let island = rect(10.0, 10.0, 20.0, 20.0);
    let far = rect(40.0, 0.0, 50.0, 10.0);
    let u = bridged(&[island.clone(), outer.clone()], W, MAX_VERTICES).unwrap();
    assert_eq!(u, outer);
    let rings = [outer, island, far];
    let u = bridged(&rings, W, MAX_VERTICES).unwrap();
    assert_union(&rings, &u);
    assert!((area(&u) - (900.0 + 100.0 + 10.0 * W)).abs() < 1e-9);
}

/// A piece in the mouth of a U whose corner reaches into the U's polygon: its first point is
/// inside the U, but it is not held by it, so it is not dropped as an island (the union would
/// not hold it); the caller packs the hull.
#[test]
fn a_ring_that_crosses_another_is_not_dropped_as_inside() {
    let u = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(30.0, 0.0),
        Vec2::new(30.0, 30.0),
        Vec2::new(20.0, 30.0),
        Vec2::new(20.0, 10.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(10.0, 30.0),
        Vec2::new(0.0, 30.0),
    ];
    // Its first corner 0.005 mm inside the U's floor, the rest in the mouth.
    let piece = vec![
        Vec2::new(15.0, 9.995),
        Vec2::new(18.0, 14.0),
        Vec2::new(15.0, 25.0),
        Vec2::new(12.0, 14.0),
    ];
    assert!(inside(&u, piece[0]) && !inside(&u, piece[2]));
    assert_eq!(bridged(&[u.clone(), piece.clone()], W, MAX_VERTICES), None);
    assert_eq!(bridged(&[piece.clone(), u.clone()], W, MAX_VERTICES), None);
    // Touching the floor from outside is no bridge either; clear of it, the piece is bridged.
    let mut touching = piece.clone();
    touching[0].y = 10.0;
    assert_eq!(bridged(&[u.clone(), touching], W, MAX_VERTICES), None);
    let mut clear_of_it = piece.clone();
    clear_of_it[0].y = 10.02;
    let rings = [u.clone(), clear_of_it];
    let joined = bridged(&rings, W, MAX_VERTICES).unwrap();
    assert_union(&rings, &joined);
    // Through `shape`: the hull, which holds both.
    let region = |pts: &[Vec2]| {
        let line = pts
            .iter()
            .map(|&p| pathcraft_geom::Vertex::line(p))
            .collect();
        let outer = pathcraft_geom::Polyline::new(line, true).unwrap();
        pathcraft_geom::Region::new(outer, vec![]).unwrap()
    };
    let s = crate::shape::shape(&[region(&u), region(&piece)], 0).unwrap();
    assert_eq!(s.points, s.hull);
    // More vertices in all the rings than twice the limit: no work is done on them.
    assert_eq!(
        bridged(&[u.clone(), rect(40.0, 0.0, 50.0, 10.0)], W, 5),
        None
    );
}

#[test]
fn rings_without_a_bridge_give_none() {
    let a = rect(0.0, 0.0, 10.0, 10.0);
    // Touching, overlapping and crossing rings.
    for b in [
        rect(10.0, 0.0, 20.0, 10.0),
        rect(5.0, 5.0, 20.0, 20.0),
        rect(-5.0, 4.0, 15.0, 6.0),
    ] {
        assert_eq!(bridged(&[a.clone(), b], W, MAX_VERTICES), None);
    }
    let b = rect(20.0, 0.0, 30.0, 10.0);
    // Hostile input: nothing, no area, not finite, no width, too many vertices.
    assert_eq!(bridged(&[], W, MAX_VERTICES), None);
    let flat = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(2.0, 0.0),
    ];
    assert_eq!(bridged(&[a.clone(), flat], W, MAX_VERTICES), None);
    let nan = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(f64::NAN, 0.0),
        Vec2::new(2.0, 3.0),
    ];
    assert_eq!(bridged(&[a.clone(), nan], W, MAX_VERTICES), None);
    assert_eq!(bridged(&[a.clone(), b.clone()], 0.0, MAX_VERTICES), None);
    assert_eq!(
        bridged(&[a.clone(), b.clone()], f64::NAN, MAX_VERTICES),
        None
    );
    // (Counted before the bridges are built: 4 vertices each.)
    assert_eq!(bridged(&[a.clone(), b.clone()], W, 11), None);
    assert!(bridged(&[a.clone(), b.clone()], W, 12).is_some());
    // An edge at the nearest point too short for a mouth: a chamfer 0.005 mm long.
    let chamfered = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 5.0),
        Vec2::new(10.0 - 0.004, 5.003),
        Vec2::new(0.0, 0.5),
    ];
    let above = rect(9.9, 5.2, 10.1, 6.0);
    assert!(bridged(&[chamfered.clone(), above.clone()], W, MAX_VERTICES).is_some());
    let needle = vec![
        Vec2::new(9.9995, 5.1),
        Vec2::new(10.0005, 5.1),
        Vec2::new(10.0, 6.0),
    ];
    assert_eq!(bridged(&[chamfered, needle], W, MAX_VERTICES), None);
}

/// A new edge that touches or crosses another edge is found.
#[test]
fn an_edge_that_touches_another_is_not_clear() {
    // A bow tie: edges 0 and 2 cross.
    let bow = [
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(0.0, 10.0),
    ];
    assert!(!clear(&bow, 0, std::iter::empty()));
    assert!(!is_simple(&bow));
    let square = rect(0.0, 0.0, 10.0, 10.0);
    assert!(is_simple(&square));
    // Another ring across the edge, and one that only touches it.
    let across = rect(4.0, -1.0, 6.0, 1.0);
    let touching = rect(4.0, -2.0, 6.0, 0.0);
    let apart = rect(4.0, -2.0, 6.0, -1.0);
    assert!(!clear(&square, 0, [&across].into_iter()));
    assert!(!clear(&square, 0, [&touching].into_iter()));
    assert!(clear(&square, 0, [&apart].into_iter()));
    assert!(clear(&square, 1, [&across].into_iter()));
}
