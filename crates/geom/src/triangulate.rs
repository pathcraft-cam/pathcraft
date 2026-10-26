//! Triangulation of a polygon with holes by ear clipping.
//!
//! Source: D. Eberly, "Triangulation by Ear Clipping" (Geometric Tools, 2002, rev. 2015): holes
//! are joined to the outer boundary in decreasing order of their rightmost vertex by a bridge
//! to a mutually visible vertex, and the resulting weakly simple polygon is cut into ears. An
//! ear is a convex vertex whose triangle holds no other non-convex vertex (Meisters' two-ears
//! theorem). Visibility is tested directly here (nearest vertex whose segment stays inside the
//! wedges at both ends and meets no edge) rather than by Eberly's ray construction, which is
//! fragile on collinear and repeated vertices; next to a repeated vertex (bridge end, pinch) an
//! ear's diagonal gets the same test.

use std::collections::BTreeSet;

use crate::GeomError;
use crate::Vec2;

/// Relative tolerance of the orientation tests.
const EPS: f64 = 1e-12;

fn orient(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    (b - a).cross(c - a)
}

/// Whether `c` turns left of `a → b` by more than rounding.
fn left(a: Vec2, b: Vec2, c: Vec2) -> bool {
    orient(a, b, c) > EPS * (b - a).length() * (c - b).length()
}

/// Whether `p` lies in the closed triangle `a, b, c` (counter-clockwise).
fn in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let tol = |u: Vec2, v: Vec2| -EPS * (v - u).length() * (p - u).length().max(1.0);
    orient(a, b, p) >= tol(a, b) && orient(b, c, p) >= tol(b, c) && orient(c, a, p) >= tol(c, a)
}

/// Triangles (indices into `pts`, counter-clockwise) covering the polygon with the
/// counter-clockwise boundary `outer` and the clockwise `holes`, which lie inside it and touch
/// neither it nor each other. Fails with `Planar` when no ear can be found (degenerate input).
pub fn triangulate(
    pts: &[Vec2],
    outer: &[u32],
    holes: &[Vec<u32>],
) -> Result<Vec<[u32; 3]>, GeomError> {
    let at = |i: u32| pts.get(i as usize).copied();
    let p = |i: u32| at(i).unwrap_or_default();
    if outer
        .iter()
        .chain(holes.iter().flatten())
        .any(|&i| at(i).is_none())
    {
        return Err(GeomError::Planar {
            at: Vec2::default(),
        });
    }
    let mut poly: Vec<u32> = outer.to_vec();

    // Bridges, rightmost hole first.
    let mut order: Vec<(f64, f64, usize, usize)> = holes
        .iter()
        .enumerate()
        .filter_map(|(h, ring)| {
            let (k, &v) = ring.iter().enumerate().max_by(|x, y| {
                let (a, b) = (p(*x.1), p(*y.1));
                a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
            })?;
            Some((p(v).x, p(v).y, h, k))
        })
        .collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
    for (step, &(_, _, h, k)) in order.iter().enumerate() {
        let Some(ring) = holes.get(h) else { continue };
        let Some(&m) = ring.get(k) else { continue };
        let mp = p(m);
        let later: Vec<Vec<u32>> = order
            .get(step + 1..)
            .unwrap_or(&[])
            .iter()
            .filter_map(|o| holes.get(o.2).cloned())
            .collect();
        let (k_out, k) =
            bridge(pts, &poly, ring, &later, mp).ok_or(GeomError::Planar { at: mp })?;
        let n = ring.len();
        let mut spliced = Vec::with_capacity(poly.len() + n + 2);
        spliced.extend_from_slice(poly.get(..=k_out).unwrap_or(&[]));
        for j in 0..=n {
            if let Some(&v) = ring.get((k + j) % n) {
                spliced.push(v);
            }
        }
        if let Some(&pv) = poly.get(k_out) {
            spliced.push(pv);
        }
        spliced.extend_from_slice(poly.get(k_out + 1..).unwrap_or(&[]));
        poly = spliced;
    }

    clip(pts, &poly)
}

/// A bridge from the hole `ring` (from one of the visits of its point `m`) to `poly`: the
/// positions in `poly` and in `ring` of the nearest vertex pair that see each other. Seeing
/// means the segment lies inside the wedges at both ends and meets no edge of `poly`, `ring` or
/// the holes `others` still to merge, except at its ends.
fn bridge(
    pts: &[Vec2],
    poly: &[u32],
    ring: &[u32],
    others: &[Vec<u32>],
    m: Vec2,
) -> Option<(usize, usize)> {
    let p = |i: u32| pts.get(i as usize).copied().unwrap_or_default();
    let (n, h) = (poly.len(), ring.len());
    let mut cand: Vec<(f64, usize)> = (0..n)
        .filter_map(|j| Some(((p(*poly.get(j)?) - m).length(), j)))
        .collect();
    cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let edges = |list: &[u32]| -> Vec<(Vec2, Vec2)> {
        let n = list.len();
        (0..n)
            .filter_map(|i| Some((p(*list.get(i)?), p(*list.get((i + 1) % n)?))))
            .collect()
    };
    // The holes not merged yet block too (a merged one is part of `poly`).
    let mut blockers = edges(poly);
    blockers.extend(edges(ring));
    for o in others {
        blockers.extend(edges(o));
    }
    for (_, j) in cand {
        let q = p(*poly.get(j)?);
        let prev = p(*poly.get((j + n - 1) % n)?);
        let next = p(*poly.get((j + 1) % n)?);
        if !in_wedge(prev, q, next, m - q) {
            continue;
        }
        let Some(k) = (0..h).find(|&k| {
            ring.get(k).is_some_and(|&v| p(v) == m) && {
                let hp = p(ring.get((k + h - 1) % h).copied().unwrap_or(0));
                let hn = p(ring.get((k + 1) % h).copied().unwrap_or(0));
                in_wedge(hp, m, hn, q - m)
            }
        }) else {
            continue;
        };
        let blocked = blockers
            .iter()
            .any(|&(a, b)| a != q && b != q && a != m && b != m && crosses(m, q, a, b));
        if !blocked {
            return Some((j, k));
        }
    }
    None
}

/// Whether the segments `a b` and `c d` meet (touching included).
fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (o1, o2) = (orient(a, b, c), orient(a, b, d));
    let (o3, o4) = (orient(c, d, a), orient(c, d, b));
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        return true;
    }
    let on = |p: Vec2, q: Vec2, r: Vec2, o: f64| {
        o == 0.0
            && r.x >= p.x.min(q.x)
            && r.x <= p.x.max(q.x)
            && r.y >= p.y.min(q.y)
            && r.y <= p.y.max(q.y)
    };
    on(a, b, c, o1) || on(a, b, d, o2) || on(c, d, a, o3) || on(c, d, b, o4)
}

/// Whether direction `dir` from `v` points into the polygon's interior wedge at `v` (on the
/// left of the boundary `prev → v → next`: counter-clockwise from `next − v` to `prev − v`).
fn in_wedge(prev: Vec2, v: Vec2, next: Vec2, dir: Vec2) -> bool {
    let (to_next, to_prev) = (next - v, prev - v);
    let after_next = to_next.cross(dir) > 0.0;
    let before_prev = dir.cross(to_prev) > 0.0;
    if to_next.cross(to_prev) > 0.0 {
        after_next && before_prev
    } else {
        after_next || before_prev
    }
}

/// Ear clipping of a weakly simple counter-clockwise polygon.
fn clip(pts: &[Vec2], poly: &[u32]) -> Result<Vec<[u32; 3]>, GeomError> {
    let n = poly.len();
    let p = |k: usize| {
        poly.get(k)
            .and_then(|&i| pts.get(i as usize))
            .copied()
            .unwrap_or_default()
    };
    let mut out = Vec::with_capacity(n.saturating_sub(2));
    if n < 3 {
        return Ok(out);
    }
    let mut prev: Vec<usize> = (0..n).map(|k| (k + n - 1) % n).collect();
    let mut next: Vec<usize> = (0..n).map(|k| (k + 1) % n).collect();
    let mut alive = vec![true; n];
    let nb = |v: &[usize], k: usize| v.get(k).copied().unwrap_or(k);
    let convex =
        |prev: &[usize], next: &[usize], k: usize| left(p(nb(prev, k)), p(k), p(nb(next, k)));
    let mut is_convex: Vec<bool> = (0..n).map(|k| convex(&prev, &next, k)).collect();
    // The alive vertices that are not convex: the only ones that can block an ear.
    let mut reflex: BTreeSet<usize> = (0..n)
        .filter(|&k| !is_convex.get(k).copied().unwrap_or(false))
        .collect();
    // Vertices whose position occurs more than once (pinches, bridge ends): next to them the
    // triangle test alone cannot see which side of the pinch a diagonal passes.
    let mut by_pos: Vec<usize> = (0..n).collect();
    by_pos.sort_by(|&x, &y| {
        let (a, b) = (p(x), p(y));
        a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
    });
    let mut pinch = vec![false; n];
    for w in by_pos.windows(2) {
        if let [x, y] = *w
            && p(x) == p(y)
        {
            for i in [x, y] {
                if let Some(f) = pinch.get_mut(i) {
                    *f = true;
                }
            }
        }
    }
    let is_ear = |prev: &[usize],
                  next: &[usize],
                  is_convex: &[bool],
                  reflex: &BTreeSet<usize>,
                  alive: &[bool],
                  k: usize| {
        if !is_convex.get(k).copied().unwrap_or(false) {
            return false;
        }
        let (ia, ic) = (nb(prev, k), nb(next, k));
        let (a, b, c) = (p(ia), p(k), p(ic));
        let clear = reflex.iter().all(|&j| {
            let q = p(j);
            q == a || q == b || q == c || !in_triangle(q, a, b, c)
        });
        if !clear {
            return false;
        }
        if ![ia, k, ic]
            .iter()
            .any(|&i| pinch.get(i).copied().unwrap_or(false))
        {
            return true;
        }
        // The diagonal a → c: inside the wedges at both ends, crossing no edge.
        in_wedge(p(nb(prev, ia)), a, b, c - a)
            && in_wedge(b, c, p(nb(next, ic)), a - c)
            && (0..n).all(|j| {
                if !alive.get(j).copied().unwrap_or(false) {
                    return true;
                }
                let (q, r) = (p(j), p(nb(next, j)));
                q == a || q == c || r == a || r == c || !crosses(a, c, q, r)
            })
    };
    let update = |prev: &[usize],
                  next: &[usize],
                  is_convex: &mut Vec<bool>,
                  reflex: &mut BTreeSet<usize>,
                  v: usize| {
        let cv = convex(prev, next, v);
        if let Some(x) = is_convex.get_mut(v) {
            *x = cv;
        }
        if cv {
            reflex.remove(&v);
        } else {
            reflex.insert(v);
        }
    };
    let mut left_count = n;
    let mut k = 0usize;
    let mut misses = 0usize;
    while left_count > 3 {
        if is_ear(&prev, &next, &is_convex, &reflex, &alive, k) {
            let (a, c) = (nb(&prev, k), nb(&next, k));
            if let (Some(&ia), Some(&ib), Some(&ic)) = (poly.get(a), poly.get(k), poly.get(c)) {
                out.push([ia, ib, ic]);
            }
            if let Some(x) = next.get_mut(a) {
                *x = c;
            }
            if let Some(x) = prev.get_mut(c) {
                *x = a;
            }
            if let Some(x) = alive.get_mut(k) {
                *x = false;
            }
            reflex.remove(&k);
            left_count -= 1;
            for v in [a, c] {
                update(&prev, &next, &mut is_convex, &mut reflex, v);
            }
            k = a;
            misses = 0;
        } else {
            k = nb(&next, k);
            misses += 1;
            if misses > left_count {
                // No ear: drop a vertex where the boundary folds back on itself (zero area),
                // if there is one; otherwise the input is too degenerate.
                let fold = (0..n).find(|&j| {
                    alive.get(j).copied().unwrap_or(false) && {
                        let (a, b, c) = (p(nb(&prev, j)), p(j), p(nb(&next, j)));
                        a == c
                            || orient(a, b, c).abs() <= EPS * (b - a).length() * (c - b).length()
                                && (b - a).dot(c - b) < 0.0
                    }
                });
                let Some(j) = fold else {
                    return Err(GeomError::Planar { at: p(k) });
                };
                let (a, c) = (nb(&prev, j), nb(&next, j));
                if let Some(x) = next.get_mut(a) {
                    *x = c;
                }
                if let Some(x) = prev.get_mut(c) {
                    *x = a;
                }
                if let Some(x) = alive.get_mut(j) {
                    *x = false;
                }
                reflex.remove(&j);
                left_count -= 1;
                for v in [a, c] {
                    update(&prev, &next, &mut is_convex, &mut reflex, v);
                }
                k = a;
                misses = 0;
            }
        }
    }
    // The last three.
    if let Some(k0) = (0..n).find(|&j| alive.get(j).copied().unwrap_or(false)) {
        let (a, c) = (nb(&prev, k0), nb(&next, k0));
        if left(p(a), p(k0), p(c))
            && let (Some(&ia), Some(&ib), Some(&ic)) = (poly.get(a), poly.get(k0), poly.get(c))
        {
            out.push([ia, ib, ic]);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn area(pts: &[Vec2], tris: &[[u32; 3]]) -> f64 {
        tris.iter()
            .map(|t| orient(pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]) / 2.0)
            .sum()
    }

    #[test]
    fn a_square_with_a_hole() {
        let pts = vec![
            v(0.0, 0.0),
            v(10.0, 0.0),
            v(10.0, 10.0),
            v(0.0, 10.0),
            v(3.0, 3.0),
            v(3.0, 7.0),
            v(7.0, 7.0),
            v(7.0, 3.0),
        ];
        let t = triangulate(&pts, &[0, 1, 2, 3], &[vec![4, 5, 6, 7]]).unwrap();
        assert_eq!(t.len(), 8);
        assert!((area(&pts, &t) - 84.0).abs() < 1e-9);
        assert!(t.iter().all(|t| orient(
            pts[t[0] as usize],
            pts[t[1] as usize],
            pts[t[2] as usize]
        ) > 0.0));
    }

    #[test]
    fn collinear_points_and_many_holes() {
        // A 20 x 10 rectangle with extra points on its edges and nine small square holes.
        let mut pts = vec![];
        let mut outer = vec![];
        for i in 0..=20 {
            outer.push(pts.len() as u32);
            pts.push(v(i as f64, 0.0));
        }
        for i in 1..=10 {
            outer.push(pts.len() as u32);
            pts.push(v(20.0, i as f64));
        }
        for i in (0..20).rev() {
            outer.push(pts.len() as u32);
            pts.push(v(i as f64, 10.0));
        }
        for i in (1..10).rev() {
            outer.push(pts.len() as u32);
            pts.push(v(0.0, i as f64));
        }
        let mut holes = vec![];
        for hx in 0..3 {
            for hy in 0..3 {
                let (x, y) = (2.0 + 6.0 * hx as f64, 1.5 + 3.0 * hy as f64);
                let base = pts.len() as u32;
                pts.extend([v(x, y), v(x, y + 1.0), v(x + 1.0, y + 1.0), v(x + 1.0, y)]);
                holes.push(vec![base, base + 1, base + 2, base + 3]);
            }
        }
        let t = triangulate(&pts, &outer, &holes).unwrap();
        assert!((area(&pts, &t) - (200.0 - 9.0)).abs() < 1e-9);
        assert!(t.iter().all(|t| orient(
            pts[t[0] as usize],
            pts[t[1] as usize],
            pts[t[2] as usize]
        ) > 0.0));
    }

    #[test]
    fn holes_side_by_side_at_one_height() {
        // Rightmost vertices of both holes at the same y: the second bridge must not cross the
        // first.
        let pts = vec![
            v(0.0, 0.0),
            v(30.0, 0.0),
            v(30.0, 10.0),
            v(0.0, 10.0),
            v(2.0, 4.0),
            v(2.0, 6.0),
            v(8.0, 5.0),
            v(12.0, 4.0),
            v(12.0, 6.0),
            v(18.0, 5.0),
        ];
        let t = triangulate(&pts, &[0, 1, 2, 3], &[vec![4, 5, 6], vec![7, 8, 9]]).unwrap();
        assert!((area(&pts, &t) - (300.0 - 12.0)).abs() < 1e-9);
    }
}
