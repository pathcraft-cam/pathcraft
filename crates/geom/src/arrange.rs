//! The planar arrangement of polygons: every ring split where rings meet, the faces of the plane
//! they bound (outer boundary and holes), and the faces on either side of each edge.
//!
//! Source: the doubly connected edge list and the faces of a subdivision, M. de Berg,
//! O. Cheong, M. van Kreveld, M. Overmars, "Computational Geometry: Algorithms and
//! Applications", 3rd ed., Springer 2008, §2.2–2.3: boundary cycles traced with the face on the
//! left (next edge = the one clockwise after the twin), counter-clockwise cycles bound faces,
//! clockwise ones are outer boundaries of components that lie in a face. That face is found
//! here by containment (the smallest enclosing counter-clockwise cycle of another component)
//! instead of the book's sweep; pair intersections come from `isect` over a grid.
//!
//! Points within `POINT_EPS` of each other are one vertex, at the position of the first, so
//! an edge is drawn up to that far from its segment, and a vertex that close to a segment may
//! lie on either side of the edge as drawn: where it is the corner of a ring that ends just
//! short of the segment, no crossing says so, and the edges into the corner would cross the
//! drawn edge without a vertex. So every vertex within `POINT_EPS` of a segment that it is
//! not an end of splits that segment as well, as snap rounding passes every segment that
//! enters a vertex's tolerance square through the vertex (J. D. Hobby, "Practical segment
//! intersection with finite precision output", Computational Geometry 13 (1999) 199–214, §2,
//! hot pixels). No vertex is added by it, so one pass over the vertices is enough.
//!
//! [`arrange_cancellable`] is the same arrangement checking a command's cancellation token
//! (`geom::cancel`) every `SEGMENTS_PER_CHECK` segments while it intersects them and while it
//! merges their split points, and every `SEGMENTS_PER_CHECK` vertices while it looks for the
//! segments each lies on, the steps that take long on large input; a check only reads the
//! token, so the arrangement is the same with or without it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::Cancel;
use crate::GeomError;
use crate::Segment;
use crate::Vec2;
use crate::isect::Grid;
use crate::isect::POINT_EPS;
use crate::isect::Seg;
use crate::isect::intersections;
use crate::vec2::Aabb2;

/// A face of the arrangement: its counter-clockwise outer boundary and its clockwise holes, as
/// vertex indices (a boundary may visit a vertex twice where it touches itself).
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub outer: Vec<u32>,
    pub holes: Vec<Vec<u32>>,
}

/// An edge between two vertices and the faces to its left and right (looking from `a` to `b`);
/// `None` is the unbounded face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub a: u32,
    pub b: u32,
    pub left: Option<u32>,
    pub right: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arrangement {
    pub vertices: Vec<Vec2>,
    pub edges: Vec<Edge>,
    /// The bounded faces.
    pub faces: Vec<Face>,
}

/// Segments intersected, or whose split points are merged, or vertices tried against the
/// segments beside them, between two checks of the cancellation token
/// ([`arrange_cancellable`]).
const SEGMENTS_PER_CHECK: usize = 64;

/// Why [`arrange_cancellable`] returned no arrangement.
#[derive(Debug, Clone, PartialEq)]
pub enum ArrangeError {
    /// What [`arrange`] returns.
    Geom(GeomError),
    /// The cancellation token was set.
    Cancelled,
}

impl From<GeomError> for ArrangeError {
    fn from(e: GeomError) -> Self {
        ArrangeError::Geom(e)
    }
}

/// Merges points closer than [`POINT_EPS`]; deterministic (first come keeps its position).
struct Points {
    cell: f64,
    cells: BTreeMap<(i64, i64), Vec<u32>>,
    pts: Vec<Vec2>,
}

impl Points {
    fn new() -> Self {
        Points {
            cell: 4.0 * POINT_EPS,
            cells: BTreeMap::new(),
            pts: Vec::new(),
        }
    }

    fn key(&self, p: Vec2) -> (i64, i64) {
        (
            (p.x / self.cell).floor() as i64,
            (p.y / self.cell).floor() as i64,
        )
    }

    fn id(&mut self, p: Vec2) -> u32 {
        let (kx, ky) = self.key(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let k = (kx.saturating_add(dx), ky.saturating_add(dy));
                if let Some(ids) = self.cells.get(&k) {
                    for &i in ids {
                        if self
                            .pts
                            .get(i as usize)
                            .is_some_and(|q| (*q - p).length() <= POINT_EPS)
                        {
                            return i;
                        }
                    }
                }
            }
        }
        let i = self.pts.len() as u32;
        self.pts.push(p);
        self.cells.entry((kx, ky)).or_default().push(i);
        i
    }
}

/// Orders directions counter-clockwise from +x without trigonometry (exact for the order).
fn angle_cmp(u: Vec2, v: Vec2) -> std::cmp::Ordering {
    let half = |d: Vec2| u8::from(!(d.y > 0.0 || (d.y == 0.0 && d.x > 0.0)));
    half(u).cmp(&half(v)).then_with(|| {
        0.0f64
            .partial_cmp(&u.cross(v))
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

fn find(parent: &mut [u32], mut i: u32) -> u32 {
    // Iterative with path halving; bounded by the vertex count.
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(i as usize) else {
            return i;
        };
        if p == i {
            return i;
        }
        let gp = parent.get(p as usize).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(i as usize) {
            *slot = gp;
        }
        i = gp;
    }
    i
}

/// Crossing-number containment of `p` in the ring through `pts[ring[..]]`.
pub(crate) fn ring_contains(pts: &[Vec2], ring: &[u32], p: Vec2) -> bool {
    let n = ring.len();
    let mut inside = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (
            ring.get(i).and_then(|&k| pts.get(k as usize)),
            ring.get((i + 1) % n).and_then(|&k| pts.get(k as usize)),
        ) else {
            continue;
        };
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > p.x {
                inside = !inside;
            }
        }
    }
    inside
}

fn ring_area(pts: &[Vec2], ring: &[u32]) -> f64 {
    let n = ring.len();
    let mut s = 0.0;
    for i in 0..n {
        if let (Some(a), Some(b)) = (
            ring.get(i).and_then(|&k| pts.get(k as usize)),
            ring.get((i + 1) % n).and_then(|&k| pts.get(k as usize)),
        ) {
            s += a.cross(*b);
        }
    }
    s / 2.0
}

/// The arrangement of the closed rings `rings` (each a list of points, closed back to its
/// first). `limit` caps the segments and the intersections (`TooComplex`).
pub fn arrange(rings: &[Vec<Vec2>], limit: usize) -> Result<Arrangement, GeomError> {
    build(rings, limit, &mut || Ok(()))
}

/// [`arrange`], checking `cancel` every [`SEGMENTS_PER_CHECK`] segments while the segments are
/// intersected and while their split points are merged, and every [`SEGMENTS_PER_CHECK`]
/// vertices while the segments each lies on are looked for, from the first.
pub fn arrange_cancellable(
    rings: &[Vec<Vec2>],
    limit: usize,
    cancel: &Cancel,
) -> Result<Arrangement, ArrangeError> {
    build(rings, limit, &mut || {
        cancel.check().map_err(|_| ArrangeError::Cancelled)
    })
}

/// The arrangement, calling `check` at the checkpoints [`arrange_cancellable`] names and
/// stopping with its error.
fn build<E: From<GeomError>>(
    rings: &[Vec<Vec2>],
    limit: usize,
    check: &mut dyn FnMut() -> Result<(), E>,
) -> Result<Arrangement, E> {
    // 1. Segments.
    let mut segs: Vec<Seg> = Vec::new();
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                continue;
            };
            if !a.is_finite() || !b.is_finite() {
                return Err(GeomError::NonFinite { vertex: i }.into());
            }
            if (b - a).length() <= POINT_EPS {
                continue;
            }
            if segs.len() >= limit {
                return Err(GeomError::TooComplex { limit }.into());
            }
            segs.push(Seg::new(Segment { a, b, bulge: 0.0 }));
        }
    }

    // 2. Split points of every segment: its ends and where others meet it.
    let boxes: Vec<Aabb2> = segs.iter().map(Seg::bbox).collect();
    let grid = Grid::new(&boxes, POINT_EPS, 0.0);
    let mut splits: Vec<Vec<(f64, Vec2)>> =
        segs.iter().map(|s| vec![(0.0, s.a), (1.0, s.b)]).collect();
    let mut found = 0usize;
    let cap = limit.saturating_mul(8);
    let pad = Vec2::new(POINT_EPS, POINT_EPS);
    for (i, s) in segs.iter().enumerate() {
        if i.is_multiple_of(SEGMENTS_PER_CHECK) {
            check()?;
        }
        let Some(b) = boxes.get(i) else { continue };
        for j in grid.query(Aabb2 {
            min: b.min - pad,
            max: b.max + pad,
        }) {
            let j = j as usize;
            if j <= i {
                continue;
            }
            let Some(t) = segs.get(j) else { continue };
            for (p, u, v) in intersections(s, t) {
                found = found.saturating_add(1);
                if found > cap {
                    return Err(GeomError::TooComplex { limit: cap }.into());
                }
                if let Some(v_i) = splits.get_mut(i) {
                    v_i.push((u, p));
                }
                if let Some(v_j) = splits.get_mut(j) {
                    v_j.push((v, p));
                }
            }
        }
    }

    // 3. The segments each vertex lies on without being an end of them or a crossing found on
    // them (the module note). The vertices are numbered in the next step, in the order of the
    // sorted split points; here only their places count.
    let mut places = Points::new();
    for sp in &splits {
        for &(_, p) in sp {
            places.id(p);
        }
    }
    for (k, &p) in places.pts.iter().enumerate() {
        if k.is_multiple_of(SEGMENTS_PER_CHECK) {
            check()?;
        }
        // Padded like the intersection step's query, although the grid holds every box
        // padded already: a point on a cell's edge finds the segments on either side.
        for j in grid.query(Aabb2 {
            min: p - pad,
            max: p + pad,
        }) {
            let j = j as usize;
            let Some(t) = segs.get(j) else { continue };
            if (p - t.a).length() <= POINT_EPS
                || (p - t.b).length() <= POINT_EPS
                || t.distance(p) > POINT_EPS
            {
                continue;
            }
            if let (Some(u), Some(sp)) = (t.param(p), splits.get_mut(j)) {
                sp.push((u, p));
            }
        }
    }

    // 4. Vertices (merged) and undirected edges between consecutive split points.
    let mut points = Points::new();
    let mut edge_set: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (i, sp) in splits.iter_mut().enumerate() {
        if i.is_multiple_of(SEGMENTS_PER_CHECK) {
            check()?;
        }
        sp.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut prev: Option<u32> = None;
        for &(_, p) in sp.iter() {
            let id = points.id(p);
            if let Some(q) = prev
                && q != id
            {
                edge_set.insert((q.min(id), q.max(id)));
            }
            prev = Some(id);
        }
    }
    let pts = points.pts;
    let nv = pts.len();

    // 5. Prune dangling edges (vertices of degree 1), which bound no face.
    let mut degree = vec![0u32; nv];
    for &(a, b) in &edge_set {
        for v in [a, b] {
            if let Some(d) = degree.get_mut(v as usize) {
                *d += 1;
            }
        }
    }
    loop {
        let dangling: Vec<(u32, u32)> = edge_set
            .iter()
            .copied()
            .filter(|&(a, b)| {
                degree.get(a as usize).is_some_and(|&d| d < 2)
                    || degree.get(b as usize).is_some_and(|&d| d < 2)
            })
            .collect();
        if dangling.is_empty() {
            break;
        }
        for e in dangling {
            edge_set.remove(&e);
            for v in [e.0, e.1] {
                if let Some(d) = degree.get_mut(v as usize) {
                    *d = d.saturating_sub(1);
                }
            }
        }
    }
    let edges: Vec<(u32, u32)> = edge_set.into_iter().collect();
    let ne = edges.len();

    // 6. Outgoing half-edges around each vertex, counter-clockwise. Half-edge 2e runs a → b,
    // 2e + 1 runs b → a.
    let origin = |h: usize| -> u32 {
        let (a, b) = edges.get(h / 2).copied().unwrap_or((0, 0));
        if h.is_multiple_of(2) { a } else { b }
    };
    let target = |h: usize| -> u32 {
        let (a, b) = edges.get(h / 2).copied().unwrap_or((0, 0));
        if h.is_multiple_of(2) { b } else { a }
    };
    let pos = |v: u32| pts.get(v as usize).copied().unwrap_or_default();
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for h in 0..2 * ne {
        if let Some(list) = around.get_mut(origin(h) as usize) {
            list.push(h);
        }
    }
    // Position of each half-edge in its origin's list.
    let mut slot = vec![0usize; 2 * ne];
    for (v, list) in around.iter_mut().enumerate() {
        let p = pos(v as u32);
        list.sort_by(|&x, &y| angle_cmp(pos(target(x)) - p, pos(target(y)) - p));
        for (k, &h) in list.iter().enumerate() {
            if let Some(s) = slot.get_mut(h) {
                *s = k;
            }
        }
    }
    let next = |h: usize| -> Option<usize> {
        let twin = h ^ 1;
        let list = around.get(origin(twin) as usize)?;
        let k = *slot.get(twin)?;
        let n = list.len();
        list.get((k + n - 1) % n).copied()
    };

    // 7. Boundary cycles.
    let mut cycle_of = vec![usize::MAX; 2 * ne];
    let mut cycles: Vec<Vec<u32>> = Vec::new();
    for start in 0..2 * ne {
        if cycle_of.get(start) != Some(&usize::MAX) {
            continue;
        }
        let c = cycles.len();
        let mut ring = Vec::new();
        let mut h = start;
        let mut closed = false;
        for _ in 0..=2 * ne {
            match cycle_of.get_mut(h) {
                Some(s) if *s == usize::MAX => *s = c,
                Some(_) => {
                    closed = h == start;
                    break;
                }
                None => break,
            }
            ring.push(origin(h));
            match next(h) {
                Some(n) => h = n,
                None => break,
            }
        }
        if !closed {
            return Err(GeomError::Planar { at: pos(origin(h)) }.into());
        }
        cycles.push(ring);
    }

    // 8. Components, faces, and the face each clockwise cycle lies in.
    let mut parent: Vec<u32> = (0..nv as u32).collect();
    for &(a, b) in &edges {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if let Some(p) = parent.get_mut(ra.max(rb) as usize) {
            *p = ra.min(rb);
        }
    }
    let areas: Vec<f64> = cycles.iter().map(|c| ring_area(&pts, c)).collect();
    let comp: Vec<u32> = cycles
        .iter()
        .map(|c| find(&mut parent, c.first().copied().unwrap_or(0)))
        .collect();
    let mut face_of_cycle: Vec<Option<u32>> = vec![None; cycles.len()];
    let mut faces: Vec<Face> = Vec::new();
    for (c, ring) in cycles.iter().enumerate() {
        if areas.get(c).is_some_and(|&a| a > 0.0) {
            if let Some(f) = face_of_cycle.get_mut(c) {
                *f = Some(faces.len() as u32);
            }
            faces.push(Face {
                outer: ring.clone(),
                holes: Vec::new(),
            });
        }
    }
    for (c, ring) in cycles.iter().enumerate() {
        if areas.get(c).is_some_and(|&a| a > 0.0) {
            continue;
        }
        let Some(&probe) = ring.first() else { continue };
        let p = pos(probe);
        let mut best: Option<(f64, u32)> = None;
        for (d, other) in cycles.iter().enumerate() {
            let (Some(&area), Some(&f)) = (areas.get(d), face_of_cycle.get(d)) else {
                continue;
            };
            let Some(f) = f else { continue };
            if area <= 0.0 || comp.get(d) == comp.get(c) || best.is_some_and(|b| b.0 <= area) {
                continue;
            }
            if ring_contains(&pts, other, p) {
                best = Some((area, f));
            }
        }
        if let Some((_, f)) = best {
            if let Some(face) = faces.get_mut(f as usize) {
                face.holes.push(ring.clone());
            }
            if let Some(slot) = face_of_cycle.get_mut(c) {
                *slot = Some(f);
            }
        }
    }

    let face_of = |h: usize| -> Option<u32> {
        cycle_of
            .get(h)
            .and_then(|&c| face_of_cycle.get(c))
            .copied()
            .flatten()
    };
    let out_edges = edges
        .iter()
        .enumerate()
        .map(|(e, &(a, b))| Edge {
            a,
            b,
            left: face_of(2 * e),
            right: face_of(2 * e + 1),
        })
        .collect();
    Ok(Arrangement {
        vertices: pts,
        edges: out_edges,
        faces,
    })
}

#[cfg(test)]
mod tests;
