//! A 3D part's silhouette along the tool axis (M2j.18; architecture §3 "Picked faces of 2.5D
//! operations": a profile's `select: all` on a 3D part is the part's outline seen along the
//! axis): the reference's own reading, from the part's triangles alone, for the tabs it rebuilds
//! ([`crate::tabs`]). Nothing here reads `strategy::outline` (D36).
//!
//! * **The union.** The silhouette is the union of the part's triangles projected along +Z.
//!   Every triangle with area seen along the axis is projected (both facings: no orientation of
//!   the mesh is assumed); a vertical or degenerate one projects onto edges of the others on a
//!   closed mesh and is left out.
//! * **The faces.** The projected triangles are arranged (`geom::arrange`): every edge split
//!   where edges meet, the plane cut into faces. A face lies wholly inside or outside each
//!   projected triangle, since every triangle's edges are edges of the arrangement.
//! * **Covered or not.** A face is covered when a point inside it lies in some projected
//!   triangle. The point is found from the face alone: the middle of its longest outer edge,
//!   moved into the face (to the edge's left) by half the distance to the nearest other edge of
//!   the face along that normal, so it keeps clear of every triangle's edge by as much as the
//!   face allows.
//! * **The outline** is the edges with a covered face on one side and an uncovered one (or the
//!   unbounded face) on the other, oriented with the covered face on the left and chained into
//!   closed loops; each loop is one closed curve, and the even-odd nesting of the curves
//!   ([`crate::select`]) gives the regions with their holes. A through-hole is a hole; a pocket
//!   or a blind hole is covered from below. A vertex where the outline touches itself (two
//!   loops pass through it) is `unsupported`, never guessed.
//!
//! Source: the planar arrangement and the faces of a subdivision (M. de Berg et al.,
//! "Computational Geometry", 3rd ed., 2008, §2.2–2.3: boolean operations as labelled faces of an
//! overlay); the union of a set's projections is its projection; a point in a triangle by the
//! signs of three orientations (elementary geometry); a ray's first crossing with a polygon's
//! edges (elementary geometry).

use crate::Error;
use crate::code;
use crate::derive::MAX_POINTS_PER_CURVE;
use pathcraft_geom::MIN_SEGMENT;
use pathcraft_geom::Vec2;
use pathcraft_geom::arrange;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// The side of a uniform grid over the projected triangles, in cells per side at most.
const GRID: usize = 256;

/// The silhouette of `mesh` along +Z as closed loops of points in the plane (each not repeating
/// its first point), the covered side on the left. `at` locates errors (the operation's
/// `geometry`).
pub fn silhouette(mesh: &Mesh, at: &str) -> Result<Vec<Vec<Vec2>>, Error> {
    let tris: Vec<[Vec2; 3]> = mesh
        .iter_triangles()
        .filter_map(|[a, b, c]| {
            let (a, b, c) = (
                Vec2::new(a.x, a.y),
                Vec2::new(b.x, b.y),
                Vec2::new(c.x, c.y),
            );
            let area = (b - a).cross(c - a);
            if area > 0.0 {
                Some([a, b, c])
            } else if area < 0.0 {
                Some([a, c, b])
            } else {
                None
            }
        })
        .collect();
    if tris.is_empty() {
        return Ok(Vec::new());
    }
    let rings: Vec<Vec<Vec2>> = tris.iter().map(|t| t.to_vec()).collect();
    let arr = arrange(&rings, MAX_POINTS_PER_CURVE).map_err(|e| {
        Error::new(
            code::TOO_LARGE,
            at,
            format!("the part's silhouette cannot be built: {e}"),
        )
    })?;
    let grid = Grid::new(&tris).ok_or_else(|| {
        Error::new(
            code::TOO_LARGE,
            at,
            format!(
                "the part's silhouette needs more than {} grid entries",
                crate::tabs::MAX_OWNER_WORK
            ),
        )
    })?;
    let pt = |i: u32| arr.vertices.get(i as usize).copied();
    let mut covered = Vec::with_capacity(arr.faces.len());
    for f in &arr.faces {
        let p = interior(&arr.vertices, &f.outer, &f.holes);
        covered.push(p.is_some_and(|p| grid.covers(&tris, p)));
    }
    let is_covered = |f: Option<u32>| f.is_some_and(|i| covered.get(i as usize) == Some(&true));
    // The outline's edges, the covered face on the left: from `a` to `b`.
    let mut next: BTreeMap<u32, u32> = BTreeMap::new();
    for e in &arr.edges {
        let (l, r) = (is_covered(e.left), is_covered(e.right));
        let (a, b) = match (l, r) {
            (true, false) => (e.a, e.b),
            (false, true) => (e.b, e.a),
            _ => continue,
        };
        if next.insert(a, b).is_some() {
            let p = pt(a).unwrap_or_default();
            return Err(Error::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "the part's silhouette touches itself at ({}, {}); such an outline is not read",
                    p.x, p.y
                ),
            ));
        }
    }
    let mut loops = Vec::new();
    while let Some((start, _)) = next.iter().next().map(|(&a, &b)| (a, b)) {
        let mut ring = Vec::new();
        let mut v = start;
        loop {
            let Some(b) = next.remove(&v) else {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    at,
                    "the part's silhouette breaks off; such an outline is not read",
                ));
            };
            if let Some(p) = pt(v)
                && ring
                    .last()
                    .is_none_or(|l: &Vec2| (p - *l).length() >= MIN_SEGMENT)
            {
                ring.push(p);
            }
            if b == start {
                break;
            }
            v = b;
        }
        while ring.len() > 1
            && let (Some(f), Some(l)) = (ring.first(), ring.last())
            && (*f - *l).length() < MIN_SEGMENT
        {
            ring.pop();
        }
        if ring.len() >= 3 {
            loops.push(ring);
        }
    }
    Ok(loops)
}

/// A point inside the face with outer boundary `outer` (counter-clockwise) and holes `holes`:
/// the middle of its longest outer edge, moved to the edge's left by half the distance to the
/// nearest other edge of the face along that normal. `None` for a face without an edge of
/// length.
fn interior(v: &[Vec2], outer: &[u32], holes: &[Vec<u32>]) -> Option<Vec2> {
    let at = |i: u32| v.get(i as usize).copied();
    let edges = |ring: &[u32]| -> Vec<(Vec2, Vec2)> {
        let n = ring.len();
        (0..n)
            .filter_map(|k| Some((at(*ring.get(k)?)?, at(*ring.get((k + 1) % n)?)?)))
            .collect()
    };
    let mut all = edges(outer);
    let (a, b) = all
        .iter()
        .copied()
        .max_by(|x, y| (x.1 - x.0).length().total_cmp(&(y.1 - y.0).length()))?;
    let len = (b - a).length();
    if len.is_nan() || len <= 0.0 {
        return None;
    }
    for h in holes {
        all.extend(edges(h));
    }
    let m = (a + b) * 0.5;
    let d = b - a;
    let n = Vec2::new(-d.y / len, d.x / len);
    // The nearest crossing of the ray m + t·n (t > 0) with another edge of the face.
    let mut t_min = f64::INFINITY;
    for &(p, q) in &all {
        if (p == a && q == b) || (p == b && q == a) {
            continue;
        }
        let e = q - p;
        let den = n.cross(e);
        if den == 0.0 {
            continue;
        }
        let w = p - m;
        let t = w.cross(e) / den;
        let s = w.cross(n) / den;
        if t > 0.0 && (0.0..=1.0).contains(&s) {
            t_min = t_min.min(t);
        }
    }
    if !t_min.is_finite() {
        return Some(m);
    }
    Some(m + n * (0.5 * t_min))
}

/// A uniform grid of the projected triangles' bounding boxes, for the point queries.
struct Grid {
    min: Vec2,
    cell: Vec2,
    n: usize,
    bins: Vec<Vec<usize>>,
}

impl Grid {
    /// The grid, or `None` when its entries would pass [`crate::tabs::MAX_OWNER_WORK`].
    fn new(tris: &[[Vec2; 3]]) -> Option<Grid> {
        let (mut lo, mut hi) = (
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for t in tris {
            for p in t {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        let n = GRID.min(((tris.len() as f64).sqrt().ceil() as usize).max(1));
        let size = hi - lo;
        let cell = Vec2::new(
            (size.x / n as f64).max(f64::MIN_POSITIVE),
            (size.y / n as f64).max(f64::MIN_POSITIVE),
        );
        let mut g = Grid {
            min: lo,
            cell,
            n,
            bins: vec![Vec::new(); n * n],
        };
        let mut work = 0u64;
        for (i, t) in tris.iter().enumerate() {
            let (x0, y0) = g.index(Vec2::new(
                t[0].x.min(t[1].x).min(t[2].x),
                t[0].y.min(t[1].y).min(t[2].y),
            ));
            let (x1, y1) = g.index(Vec2::new(
                t[0].x.max(t[1].x).max(t[2].x),
                t[0].y.max(t[1].y).max(t[2].y),
            ));
            work = work.saturating_add(((x1 - x0 + 1) * (y1 - y0 + 1)) as u64);
            if work > crate::tabs::MAX_OWNER_WORK {
                return None;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if let Some(b) = g.bins.get_mut(y * n + x) {
                        b.push(i);
                    }
                }
            }
        }
        Some(g)
    }

    /// The cell of `p`, clamped into the grid.
    fn index(&self, p: Vec2) -> (usize, usize) {
        let c = |v: f64, lo: f64, s: f64| {
            let k = ((v - lo) / s).floor();
            if k.is_nan() || k < 0.0 {
                0
            } else {
                (k as usize).min(self.n - 1)
            }
        };
        (
            c(p.x, self.min.x, self.cell.x),
            c(p.y, self.min.y, self.cell.y),
        )
    }

    /// Whether `p` lies in one of the (counter-clockwise) triangles, its boundary included.
    fn covers(&self, tris: &[[Vec2; 3]], p: Vec2) -> bool {
        let (x, y) = self.index(p);
        self.bins.get(y * self.n + x).is_some_and(|b| {
            b.iter().any(|&i| {
                tris.get(i).is_some_and(|[a, b, c]| {
                    (*b - *a).cross(p - *a) >= 0.0
                        && (*c - *b).cross(p - *b) >= 0.0
                        && (*a - *c).cross(p - *c) >= 0.0
                })
            })
        })
    }
}

#[cfg(test)]
mod tests;
