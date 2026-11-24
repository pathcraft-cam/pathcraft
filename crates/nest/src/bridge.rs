//! Several disjoint polygons joined into one simple polygon by thin bridges.
//!
//! Source: the polygons are the nodes of a minimum spanning tree grown from the first one by
//! Prim's algorithm (R. C. Prim, "Shortest connection networks and some generalizations", Bell
//! System Technical Journal 36(6), 1957; T. H. Cormen et al., "Introduction to Algorithms",
//! 3rd ed., §23.2), the weight of an edge being the least distance between two polygons (the
//! least distance between their edges, M. de Berg et al., "Computational Geometry: Algorithms
//! and Applications", 3rd ed., §2.1). A tree edge becomes a bridge the way an island is joined
//! to its surrounding boundary before triangulation (M. Held, "FIST: Fast industrial-strength
//! triangulation of polygons", Algorithmica 30(4), 2001, §2.2), but with a width, so that the
//! result is a simple polygon and not a weakly simple one.
//!
//! **A bridge.** Let a and b be the closest points of the merged polygon P and the nearest
//! polygon R not merged yet. On the edge of P that holds a, a *mouth* is cut: the stretch of
//! `width` around a (the whole edge when it is shorter), from `a_lo` to `a_hi` in the edge's
//! direction; R's edge at b gets one likewise. (At a corner the mouth goes on the adjoining edge
//! that faces the other polygon more squarely.) Both polygons run counter-clockwise, so
//!
//! ```text
//! … P up to a_lo → b_hi … all of R … b_lo → a_hi … the rest of P
//! ```
//!
//! is one counter-clockwise loop: P, R and the quadrilateral `a_lo b_hi b_lo a_hi` between the
//! mouths. Nothing of P or R is cut away (a mouth is a straight stretch of an edge, and it lies
//! inside the result), so **the result holds every polygon it was made from**, provided it is
//! simple: the two new edges are checked against every edge of the result and of the polygons
//! still to come, and any touch gives up ([`bridged`] returns `None`, and the caller packs the
//! convex hull instead). The segment ab itself crosses nothing (anything it crossed would be
//! nearer than R, or nearer to b than a), so only a neighbour within the bridge's width, or a
//! corner too sharp for a mouth, makes a bridge fail.
//!
//! **Polygons inside others.** The caller fills holes, so a polygon inside another one (an
//! island in a hole) adds nothing and is dropped first: one whose first point lies inside the
//! other and whose boundary keeps clear of the other's. A polygon that crosses or touches
//! another is not inside it and takes no bridge to it, so [`bridged`] gives up.
//!
//! The work is bounded: each pair of polygons is measured once, edges whose boxes lie farther
//! apart than the best distance so far are skipped, and each bridge is checked in one pass over
//! the edges.

use pathcraft_geom::Vec2;

/// Polygons closer than this (mm) count as touching: no bridge fits between them.
const MIN_LENGTH: f64 = 1e-6;
/// A new edge closer than this (mm) to an edge it does not adjoin touches it.
const TOUCH: f64 = 1e-7;
/// The shortest edge that takes a mouth, as a fraction of the bridge's width.
const MIN_MOUTH: f64 = 0.125;

/// `rings` (simple polygons that neither touch nor cross, in any direction, without a repeated
/// first point) as one simple counter-clockwise polygon that holds them all: the rings joined
/// by bridges `width` mm wide (module docs). `None` when no such polygon is found: fewer than
/// one ring, a ring without area, rings that touch or cross, a bridge that would touch
/// something, or more than `max_vertices` vertices in the result (or twice that in `rings`).
pub fn bridged(rings: &[Vec<Vec2>], width: f64, max_vertices: usize) -> Option<Vec<Vec2>> {
    if !(width.is_finite() && width > 0.0) || rings.is_empty() {
        return None;
    }
    // Every ring has at least 3 vertices, so more rings than this cannot fit.
    if rings.len() > max_vertices / 3 {
        return None;
    }
    let mut ccw: Vec<Vec<Vec2>> = Vec::with_capacity(rings.len());
    let mut boxes = Vec::with_capacity(rings.len());
    for r in rings {
        if r.len() < 3 || r.iter().any(|p| !p.is_finite()) {
            return None;
        }
        let a = area2(r);
        if a == 0.0 || !a.is_finite() {
            return None;
        }
        let mut r = r.clone();
        if a < 0.0 {
            r.reverse();
        }
        boxes.push(crate::shape::bounds(&r));
        ccw.push(r);
    }
    // The work below is bounded by the vertices of all rings, dropped ones included.
    let all = ccw.iter().map(Vec::len).fold(0usize, usize::saturating_add);
    if all > max_vertices.saturating_mul(2) {
        return None;
    }
    // A ring inside another one adds nothing. One point inside says so only when the two
    // boundaries stay apart: a ring that crosses or touches the other is not held by it, and
    // no bridge joins the two either.
    let mut outer: Vec<usize> = Vec::with_capacity(ccw.len());
    for i in 0..ccw.len() {
        let (Some(a), Some(ri)) = (boxes.get(i), ccw.get(i)) else {
            return None;
        };
        let mut held = false;
        for j in 0..ccw.len() {
            let (Some(b), Some(rj)) = (boxes.get(j), ccw.get(j)) else {
                return None;
            };
            // Of two equal boxes the earlier ring stays.
            let within = b.0.x <= a.0.x && b.0.y <= a.0.y && b.1.x >= a.1.x && b.1.y >= a.1.y;
            if j == i || !within || (a == b && j > i) || !ri.first().is_some_and(|&p| inside(rj, p))
            {
                continue;
            }
            let mut link = Link::none();
            measure(rj, *b, ri, *a, &mut link);
            if !(link.d > MIN_LENGTH && link.d.is_finite()) {
                return None;
            }
            held = true;
            break;
        }
        if !held {
            outer.push(i);
        }
    }
    let total: usize = outer
        .iter()
        .filter_map(|&i| ccw.get(i))
        .map(Vec::len)
        .fold(0usize, usize::saturating_add);
    // A bridge adds at most 4 vertices.
    let bridges = outer.len().saturating_sub(1);
    if total.saturating_add(bridges.saturating_mul(4)) > max_vertices {
        return None;
    }
    let (&first, rest) = outer.split_first()?;
    let mut merged = ccw.get(first)?.clone();
    let mut left: Vec<usize> = rest.to_vec();
    let mut links: Vec<Link> = Vec::with_capacity(left.len());
    for &r in &left {
        let mut link = Link::none();
        measure(
            ccw.get(first)?,
            *boxes.get(first)?,
            ccw.get(r)?,
            *boxes.get(r)?,
            &mut link,
        );
        links.push(link);
    }
    while !left.is_empty() {
        // The nearest ring, the first of equals.
        let mut k = 0;
        for (i, l) in links.iter().enumerate() {
            if l.d < links.get(k)?.d {
                k = i;
            }
        }
        let link = links.remove(k);
        let r = left.remove(k);
        if !(link.d > MIN_LENGTH && link.d.is_finite()) {
            return None;
        }
        let ring = ccw.get(r)?;
        let (joined, new_edges) = join(&merged, ring, &link, width)?;
        for e in new_edges {
            if !clear(&joined, e, left.iter().filter_map(|&i| ccw.get(i))) {
                return None;
            }
        }
        merged = joined;
        for (l, &other) in links.iter_mut().zip(&left) {
            measure(ring, *boxes.get(r)?, ccw.get(other)?, *boxes.get(other)?, l);
        }
    }
    (merged.len() <= max_vertices && area2(&merged) > 0.0).then_some(merged)
}

/// Twice the signed area of `p` (positive counter-clockwise), summed about its first point.
pub(crate) fn area2(p: &[Vec2]) -> f64 {
    let Some(&o) = p.first() else { return 0.0 };
    p.iter()
        .zip(p.iter().skip(1))
        .map(|(&a, &b)| (a - o).cross(b - o))
        .sum()
}

/// Crossing-number test: `p` inside the closed polygon `ring` (J. O'Rourke, "Computational
/// Geometry in C", 2nd ed., §7.4).
fn inside(ring: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    for (a, b) in edges(ring) {
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                odd = !odd;
            }
        }
    }
    odd
}

/// The edges of the closed polygon `ring`.
fn edges(ring: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(&a, &b)| (a, b))
}

/// The closest points found between the merged polygon and a ring: their distance, the point
/// on the merged side and the point on the ring.
#[derive(Debug, Clone, Copy)]
struct Link {
    d: f64,
    on_merged: Vec2,
    on_ring: Vec2,
}

impl Link {
    fn none() -> Self {
        let zero = Vec2::new(0.0, 0.0);
        Link {
            d: f64::INFINITY,
            on_merged: zero,
            on_ring: zero,
        }
    }
}

/// The distance between two boxes (0 when they touch or overlap).
fn box_gap(a: (Vec2, Vec2), b: (Vec2, Vec2)) -> f64 {
    let dx = (b.0.x - a.1.x).max(a.0.x - b.1.x).max(0.0);
    let dy = (b.0.y - a.1.y).max(a.0.y - b.1.y).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// Lowers `link` to the closest points of ring `a` (a part of the merged polygon) and `ring`
/// when they are nearer than what it holds; edges that cross give the distance 0.
fn measure(
    a: &[Vec2],
    a_box: (Vec2, Vec2),
    ring: &[Vec2],
    ring_box: (Vec2, Vec2),
    link: &mut Link,
) {
    if box_gap(a_box, ring_box) >= link.d {
        return;
    }
    for (p, q) in edges(a) {
        let pq = (p.min(q), p.max(q));
        if box_gap(pq, ring_box) >= link.d {
            continue;
        }
        for (r, s) in edges(ring) {
            if box_gap(pq, (r.min(s), r.max(s))) >= link.d {
                continue;
            }
            if crosses(p, q, r, s) {
                *link = Link {
                    d: 0.0,
                    on_merged: p,
                    on_ring: r,
                };
                return;
            }
            // The least distance of two segments that do not cross is at an end of one.
            for (on_merged, on_ring) in [
                (p, closest(p, r, s)),
                (q, closest(q, r, s)),
                (closest(r, p, q), r),
                (closest(s, p, q), s),
            ] {
                let d = (on_merged - on_ring).length();
                if d < link.d {
                    *link = Link {
                        d,
                        on_merged,
                        on_ring,
                    };
                }
            }
        }
    }
}

/// Whether segments pq and rs cross properly (each strictly separates the other's ends).
fn crosses(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> bool {
    let d1 = (q - p).cross(r - p);
    let d2 = (q - p).cross(s - p);
    let d3 = (s - r).cross(p - r);
    let d4 = (s - r).cross(q - r);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// The point of segment ab closest to `x`.
fn closest(x: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((x - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    a + d * t
}

/// A mouth on the edge of the counter-clockwise `poly` nearest to `near`: the edge's index and
/// the mouth's two ends in the edge's direction, each `None` where it is the edge's own end.
/// Where `near` is a corner, two edges are equally near: the mouth goes on the one that faces
/// `toward` (the other end of the bridge) more squarely, so the bridge never runs along it.
fn mouth(
    poly: &[Vec2],
    near: Vec2,
    toward: Vec2,
    width: f64,
) -> Option<(usize, Option<Vec2>, Option<Vec2>)> {
    let least = edges(poly)
        .map(|(u, v)| (near - closest(near, u, v)).length())
        .fold(f64::INFINITY, f64::min);
    let mut best: Option<(f64, usize, Vec2)> = None;
    for (i, (u, v)) in edges(poly).enumerate() {
        let c = closest(near, u, v);
        let d = v - u;
        let len = d.length();
        if (near - c).length() > least + TOUCH || len == 0.0 || !len.is_finite() {
            continue;
        }
        // The cosine between the edge's outward normal and the bridge.
        let facing = Vec2::new(d.y, -d.x).dot(toward - near) / len;
        if best.is_none_or(|b| facing > b.0) {
            best = Some((facing, i, c));
        }
    }
    let (_, i, c) = best?;
    let u = *poly.get(i)?;
    let v = *poly.get((i + 1) % poly.len())?;
    let len = (v - u).length();
    if len < width * MIN_MOUTH {
        return None;
    }
    if len <= width {
        return Some((i, None, None));
    }
    let lo = ((c - u).length() - width / 2.0).clamp(0.0, len - width);
    let hi = lo + width;
    let at = |s: f64| u + (v - u) * (s / len);
    Some((i, (lo > 0.0).then(|| at(lo)), (hi < len).then(|| at(hi))))
}

/// `merged` and `ring` (both counter-clockwise) joined by a bridge at `link` (module docs): the
/// polygon and the indices of its two new edges (an edge runs from its index to the next).
fn join(
    merged: &[Vec2],
    ring: &[Vec2],
    link: &Link,
    width: f64,
) -> Option<(Vec<Vec2>, [usize; 2])> {
    let (ia, a_lo, a_hi) = mouth(merged, link.on_merged, link.on_ring, width)?;
    let (ib, b_lo, b_hi) = mouth(ring, link.on_ring, link.on_merged, width)?;
    let mut out = Vec::with_capacity(merged.len().saturating_add(ring.len()).saturating_add(4));
    // From the end of the mouth's edge around to its start.
    out.extend(merged.iter().cycle().skip(ia + 1).take(merged.len()));
    out.extend(a_lo);
    let first = out.len().checked_sub(1)?;
    out.extend(b_hi);
    out.extend(ring.iter().cycle().skip(ib + 1).take(ring.len()));
    out.extend(b_lo);
    let second = out.len().checked_sub(1)?;
    out.extend(a_hi);
    Some((out, [first, second]))
}

/// Whether edge `e` of `poly` keeps clear of every edge of `poly` it does not adjoin and of
/// every edge of `others`.
fn clear<'a>(poly: &[Vec2], e: usize, others: impl Iterator<Item = &'a Vec<Vec2>>) -> bool {
    let n = poly.len();
    let (Some(&a), Some(&b)) = (poly.get(e), poly.get((e + 1) % n)) else {
        return false;
    };
    let touches = |c: Vec2, d: Vec2| {
        crosses(a, b, c, d)
            || [
                (a, closest(a, c, d)),
                (b, closest(b, c, d)),
                (closest(c, a, b), c),
                (closest(d, a, b), d),
            ]
            .iter()
            .any(|(x, y)| (*x - *y).length() < TOUCH)
    };
    for (f, (c, d)) in edges(poly).enumerate() {
        let adjoins = f == e || (f + 1) % n == e || (e + 1) % n == f;
        if !adjoins && touches(c, d) {
            return false;
        }
    }
    for ring in others {
        if edges(ring).any(|(c, d)| touches(c, d)) {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
