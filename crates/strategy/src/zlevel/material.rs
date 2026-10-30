//! The material a Z-level pass may clear: the stock outline minus everything of the part above
//! the pass's height, as planar regions.
//!
//! Source: the projection of a solid. For a closed mesh, the part's points above a height h
//! project onto the same set as its surface above h (the vertical ray up from a point of the
//! solid leaves it through the surface, higher up), so the region a +Z tool must keep out of at
//! h is the union of the projections of the triangles clipped to z ≥ h, whichever way they face.
//! The union and the difference are face labels of the planar arrangement of all the rings
//! (M. de Berg, O. Cheong, M. van Kreveld, M. Overmars, "Computational Geometry: Algorithms and
//! Applications", 3rd ed., Springer 2008, §2.3, the overlay of subdivisions and boolean
//! operations as labelled faces), built by `geom::arrange`. Levels are worked top-down and each
//! starts from the previous one's material, so a level only adds the triangles of its slab
//! (between its height and the previous one) and the section at its height (`slice`), which
//! the slab's triangles cover already in exact arithmetic and which is kept as a second,
//! orientation-independent cover of the part's cross-section.
//!
//! A face is labelled at one point inside it: from the middle of a boundary edge along the
//! normal into the face, halfway to the nearest boundary crossing. Where a face's boundaries
//! meet themselves or each other at a vertex, each copy of the vertex moves `PINCH` into the
//! face, which keeps the regions valid and only ever makes the material smaller.

use super::slice;
use pathcraft_geom::Aabb2;
use pathcraft_geom::GeomError;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::arrange;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// How far (mm) the copies of a vertex where boundaries meet move into their face.
const PINCH: f64 = 1e-6;
/// Faces and rings with less area (mm²) are dropped.
const MIN_FACE_AREA: f64 = 1e-9;
/// Boundary edges tried when looking for a point inside a face.
const PROBE_EDGES: usize = 8;

/// The convex polygons of the triangles of `mesh` between heights `h` and `h_prev` (the parts
/// with h ≤ z ≤ h_prev), projected onto the plane; slivers without area are left out.
pub(crate) fn slab(mesh: &Mesh, h: f64, h_prev: f64) -> Vec<Vec<Vec2>> {
    let mut out = Vec::new();
    for c in mesh.iter_triangles() {
        let zmax = c.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
        let zmin = c.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
        if !slice::above(zmax, h) || zmin >= h_prev {
            continue;
        }
        let mut poly: Vec<Vec3> = c.to_vec();
        if zmin <= h {
            poly = clip(&poly, h, true);
        }
        if zmax > h_prev {
            poly = clip(&poly, h_prev, false);
        }
        let ring: Vec<Vec2> = poly.iter().map(|p| p.xy()).collect();
        if slice::ring_area(&ring).abs() > MIN_FACE_AREA {
            out.push(ring);
        }
    }
    out
}

/// The part of the convex polygon `poly` above the plane at `h` (`keep_above`; a point exactly
/// on it is dropped, the crossing points keep the boundary) or at and below it.
fn clip(poly: &[Vec3], h: f64, keep_above: bool) -> Vec<Vec3> {
    let n = poly.len();
    let mut out = Vec::with_capacity(n + 2);
    for i in 0..n {
        let (Some(&a), Some(&b)) = (poly.get(i), poly.get((i + 1) % n)) else {
            continue;
        };
        let (ua, ub) = (slice::above(a.z, h), slice::above(b.z, h));
        if ua == keep_above {
            out.push(a);
        }
        if ua != ub {
            let (lo, hi) = if ua { (b, a) } else { (a, b) };
            let p = slice::crossing(lo, hi, h);
            out.push(Vec3::new(p.x, p.y, h));
        }
    }
    out
}

/// A uniform grid over convex polygons, for point-in-any-polygon queries.
struct PolyGrid<'a> {
    polys: &'a [Vec<Vec2>],
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl<'a> PolyGrid<'a> {
    fn new(polys: &'a [Vec<Vec2>]) -> Self {
        let bb = polys
            .iter()
            .filter_map(|p| Aabb2::from_points(p.iter().copied()))
            .reduce(Aabb2::union);
        let Some(bb) = bb else {
            return PolyGrid {
                polys,
                min: Vec2::ZERO,
                cell: 1.0,
                nx: 0,
                ny: 0,
                cells: Vec::new(),
            };
        };
        let size = bb.size();
        let n = polys.len().max(1) as f64;
        let cell = (size.x.max(size.y) / n.sqrt()).max((size.x * size.y / n).sqrt());
        let cell = if cell.is_finite() && cell > 0.0 {
            cell
        } else {
            1.0
        };
        let nx = ((size.x / cell) as usize).saturating_add(1).min(4096);
        let ny = ((size.y / cell) as usize).saturating_add(1).min(4096);
        let cell = cell.max(size.x / nx as f64).max(size.y / ny as f64);
        let mut g = PolyGrid {
            polys,
            min: bb.min,
            cell,
            nx,
            ny,
            cells: vec![Vec::new(); nx * ny],
        };
        for (i, p) in polys.iter().enumerate() {
            let Some(b) = Aabb2::from_points(p.iter().copied()) else {
                continue;
            };
            let (x0, y0) = g.index(b.min);
            let (x1, y1) = g.index(b.max);
            for x in x0..=x1 {
                for y in y0..=y1 {
                    if let Some(c) = g.cells.get_mut(y * nx + x) {
                        c.push(i as u32);
                    }
                }
            }
        }
        g
    }

    fn index(&self, p: Vec2) -> (usize, usize) {
        let f = |v: f64, n: usize| {
            let k = (v / self.cell).floor();
            if k.is_nan() || k < 0.0 {
                0
            } else {
                (k as usize).min(n.saturating_sub(1))
            }
        };
        (f(p.x - self.min.x, self.nx), f(p.y - self.min.y, self.ny))
    }

    fn covers(&self, p: Vec2) -> bool {
        if self.nx == 0 {
            return false;
        }
        let (x, y) = self.index(p);
        self.cells.get(y * self.nx + x).is_some_and(|c| {
            c.iter()
                .filter_map(|&i| self.polys.get(i as usize))
                .any(|poly| in_convex(poly, p))
        })
    }
}

/// Whether `p` lies in the convex polygon `poly` (either orientation), its boundary included.
fn in_convex(poly: &[Vec2], p: Vec2) -> bool {
    let n = poly.len();
    let (mut pos, mut neg) = (false, false);
    for i in 0..n {
        let (Some(&a), Some(&b)) = (poly.get(i), poly.get((i + 1) % n)) else {
            continue;
        };
        let c = (b - a).cross(p - a);
        pos |= c > 0.0;
        neg |= c < 0.0;
    }
    !(pos && neg)
}

/// The material at a level: `prev` (the material of the level above, or the grown stock
/// outline) minus the slab polygons `slab` and the inside (even-odd) of the section loops
/// `section`. `limit` caps the arrangement's segments.
pub(crate) fn subtract(
    prev: &[Region],
    slab: &[Vec<Vec2>],
    section: &[Vec<Vec2>],
    limit: usize,
) -> Result<Vec<Region>, GeomError> {
    if slab.is_empty() && section.is_empty() {
        return Ok(prev.to_vec());
    }
    let mut rings: Vec<Vec<Vec2>> = Vec::new();
    for r in prev {
        for b in std::iter::once(r.outer()).chain(r.holes()) {
            rings.push(b.vertices().iter().map(|v| v.p).collect());
        }
    }
    rings.extend(slab.iter().cloned());
    rings.extend(section.iter().cloned());
    let arr = arrange(&rings, limit)?;
    let grid = PolyGrid::new(slab);
    let mut out = Vec::new();
    for face in &arr.faces {
        let cycles: Vec<Vec<Vec2>> = std::iter::once(&face.outer)
            .chain(&face.holes)
            .map(|c| {
                c.iter()
                    .filter_map(|&i| arr.vertices.get(i as usize).copied())
                    .collect()
            })
            .collect();
        let Some(q) = inside_point(&cycles) else {
            continue;
        };
        if !prev.iter().any(|r| r.contains(q))
            || grid.covers(q)
            || slice::inside_even_odd(section, q)
        {
            continue;
        }
        if let Some(r) = region(face, &arr.vertices)? {
            out.push(r);
        }
    }
    Ok(out)
}

/// A point inside the face whose boundary cycles (the face on the left of each) are `cycles`:
/// from the middle of one of its longest outer edges along the normal into the face, halfway
/// to the nearest boundary crossing; of the edges tried, the one with the most room.
fn inside_point(cycles: &[Vec<Vec2>]) -> Option<Vec2> {
    let edges: Vec<(Vec2, Vec2)> = cycles
        .iter()
        .flat_map(|c| {
            let n = c.len();
            (0..n).filter_map(move |i| Some((*c.get(i)?, *c.get((i + 1) % n)?)))
        })
        .collect();
    let outer = cycles.first()?;
    let n = outer.len();
    let mut cand: Vec<(f64, usize)> = (0..n)
        .filter_map(|i| {
            let (a, b) = (*outer.get(i)?, *outer.get((i + 1) % n)?);
            Some(((b - a).length(), i))
        })
        .collect();
    cand.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    let mut best: Option<(f64, Vec2)> = None;
    for &(len, i) in cand.iter().take(PROBE_EDGES) {
        let (Some(&a), Some(&b)) = (outer.get(i), outer.get((i + 1) % n)) else {
            continue;
        };
        if len <= 0.0 {
            continue;
        }
        let m = (a + b) * 0.5;
        let dir = (b - a) * (1.0 / len);
        let nrm = dir.perp();
        let mut hit = f64::INFINITY;
        for &(c, d) in &edges {
            if (c == a && d == b) || (c == b && d == a) {
                continue;
            }
            // m + s·nrm = c + t·(d − c)
            let e = d - c;
            let den = nrm.cross(e);
            if den == 0.0 {
                continue;
            }
            let w = c - m;
            let s = w.cross(e) / den;
            let t = w.cross(nrm) / den;
            if s > 0.0 && (0.0..=1.0).contains(&t) {
                hit = hit.min(s);
            }
        }
        if !hit.is_finite() {
            continue;
        }
        let room = hit.min(len);
        if best.is_none_or(|(r, _)| room > r) {
            best = Some((room, m + nrm * (hit * 0.5)));
        }
    }
    best.map(|(_, p)| p)
}

/// The face as a region, its boundaries' shared vertices moved apart into the face; `None` for
/// a face without area.
fn region(face: &pathcraft_geom::Face, vertices: &[Vec2]) -> Result<Option<Region>, GeomError> {
    let mut count: BTreeMap<u32, usize> = BTreeMap::new();
    for c in std::iter::once(&face.outer).chain(&face.holes) {
        for &i in c {
            *count.entry(i).or_insert(0) += 1;
        }
    }
    let ring = |c: &[u32]| -> Vec<Vec2> {
        let n = c.len();
        let pos = |k: usize| {
            c.get(k % n)
                .and_then(|&i| vertices.get(i as usize))
                .copied()
                .unwrap_or(Vec2::ZERO)
        };
        let mut pts = Vec::with_capacity(n);
        for k in 0..n {
            let p = pos(k);
            let shared = c
                .get(k)
                .is_some_and(|i| count.get(i).copied().unwrap_or(0) > 1);
            if shared {
                pts.push(p + into_face(pos(k + n - 1), p, pos(k + 1)) * PINCH);
            } else {
                pts.push(p);
            }
        }
        simplify(pts)
    };
    let outer = ring(&face.outer);
    if slice::ring_area(&outer) <= MIN_FACE_AREA {
        return Ok(None);
    }
    let poly = |pts: Vec<Vec2>| Polyline::new(pts.into_iter().map(Vertex::line).collect(), true);
    let holes = face
        .holes
        .iter()
        .map(|h| ring(h))
        .filter(|h| slice::ring_area(h).abs() > MIN_FACE_AREA)
        .map(poly)
        .collect::<Result<Vec<_>, _>>()?;
    let r = Region::new(poly(outer)?, holes)?;
    Ok((r.area() > MIN_FACE_AREA).then_some(r))
}

/// The unit direction into the face (on the left of the boundary) at vertex `p` between `prev`
/// and `next`: the bisector of the face's angle there.
fn into_face(prev: Vec2, p: Vec2, next: Vec2) -> Vec2 {
    let unit = |v: Vec2| {
        let l = v.length();
        if l > 0.0 { v * (1.0 / l) } else { Vec2::ZERO }
    };
    let a = unit(prev - p);
    let b = unit(next - p);
    let s = a + b;
    // The face lies counter-clockwise from the outgoing edge `b` to the incoming one `a`.
    let turn = b.cross(a);
    if s.length() < 1e-12 {
        b.perp()
    } else if turn >= 0.0 {
        unit(s)
    } else {
        unit(-s)
    }
}

/// The ring without points where it runs straight on (within 1e-12 of the edge lengths) and
/// without repeated points.
fn simplify(pts: Vec<Vec2>) -> Vec<Vec2> {
    let mut pts = pts;
    let mut changed = true;
    let mut rounds = 0;
    while changed && pts.len() > 3 && rounds < 4 {
        changed = false;
        rounds += 1;
        let n = pts.len();
        let mut keep = Vec::with_capacity(n);
        for k in 0..n {
            let (Some(&a), Some(&p), Some(&b)) =
                (pts.get((k + n - 1) % n), pts.get(k), pts.get((k + 1) % n))
            else {
                continue;
            };
            let (u, v) = (p - a, b - p);
            let straight = u.cross(v).abs() <= 1e-12 * u.length() * v.length() && u.dot(v) > 0.0;
            if p == a || straight {
                changed = true;
            } else {
                keep.push(p);
            }
        }
        if keep.len() < 3 {
            return pts;
        }
        pts = keep;
    }
    pts
}

/// The stock outline grown by `grow` on every side, as a region.
pub(crate) fn grown_rect(min: Vec2, max: Vec2, grow: f64) -> Result<Region, GeomError> {
    let (a, b) = (
        min - Vec2::new(grow, grow),
        max + Vec2::new(grow, grow),
    );
    let outer = Polyline::new(
        vec![
            Vertex::line(a),
            Vertex::line(Vec2::new(b.x, a.y)),
            Vertex::line(b),
            Vertex::line(Vec2::new(a.x, b.y)),
        ],
        true,
    )?;
    Region::new(outer, Vec::new())
}
