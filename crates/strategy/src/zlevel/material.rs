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
//! orientation-independent cover of the part's cross-section. `subtract_cover` labels the
//! faces the same way but arranges only rings that hold the boundary of the covered union (a
//! nesting outline's contour, `crate::outline`); `faces_where` keeps the faces any test of a
//! point accepts (the in-process material's section, `crate::material`).
//!
//! A face is labelled at one point inside it: from the middle of a boundary edge along the
//! normal into the face, halfway to the nearest boundary crossing. Where a face's boundaries
//! meet themselves or each other at a vertex, each copy of the vertex moves `PINCH` into the
//! face, which keeps the regions valid and only makes the material smaller. Points a boundary
//! can do without (nearly straight runs) are left out within `SIMPLIFY`, far below the wall
//! margin.
//!
//! The arrangement and the labelling of its faces are the long part of a level on a fine mesh,
//! so `subtract` checks the command's cancellation token inside the arrangement
//! (`geom::arrange_cancellable`) and every `FACES_PER_CHECK` faces (M2e.9); a check only reads
//! the token, so an uncancelled subtraction is the same with or without it.

use super::slice;
use pathcraft_geom::Aabb2;
use pathcraft_geom::ArrangeError;
use pathcraft_geom::Cancel;
use pathcraft_geom::GeomError;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::arrange_cancellable;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// How far (mm) the copies of a vertex where boundaries meet move into their face.
const PINCH: f64 = 1e-4;
/// How far (mm) a boundary may move when points it can do without are left out: far below
/// the wall margin (1e-3 mm), which leaves room for it beside the posts' rounding (7e-4 mm).
const SIMPLIFY: f64 = 1e-5;
/// Points left out in a row at most.
const MAX_SKIPPED: usize = 256;
/// Faces and rings with less area (mm²) are dropped.
const MIN_FACE_AREA: f64 = 1e-9;
/// Arcs of the material's boundary (the grown stock outline's corners) become chords within
/// this (mm), well below what `rest` tells apart (1e-3 mm).
const ARC_TOL: f64 = 1e-4;
/// Boundary edges tried when looking for a point inside a face.
const PROBE_EDGES: usize = 8;
/// Faces of the arrangement labelled between two checks of the cancellation token.
const FACES_PER_CHECK: usize = 32;

/// Why a level's material was not found.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SubtractError {
    /// The arrangement or a face's region failed.
    Geom(GeomError),
    /// The command's cancellation token was set.
    Cancelled,
}

impl From<GeomError> for SubtractError {
    fn from(e: GeomError) -> Self {
        SubtractError::Geom(e)
    }
}

impl From<ArrangeError> for SubtractError {
    fn from(e: ArrangeError) -> Self {
        match e {
            ArrangeError::Geom(e) => SubtractError::Geom(e),
            ArrangeError::Cancelled => SubtractError::Cancelled,
        }
    }
}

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
pub(crate) struct PolyGrid<'a> {
    polys: &'a [Vec<Vec2>],
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl<'a> PolyGrid<'a> {
    pub(crate) fn new(polys: &'a [Vec<Vec2>]) -> Self {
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

    pub(crate) fn covers(&self, p: Vec2) -> bool {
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
/// `section`. `limit` caps the arrangement's segments. `cancel` is checked inside the
/// arrangement and at every [`FACES_PER_CHECK`]th face labelled, from the first.
pub(crate) fn subtract(
    prev: &[Region],
    slab: &[Vec<Vec2>],
    section: &[Vec<Vec2>],
    limit: usize,
    cancel: &Cancel,
) -> Result<Vec<Region>, SubtractError> {
    if slab.is_empty() && section.is_empty() {
        return Ok(prev.to_vec());
    }
    let rings = slab.iter().chain(section).cloned().collect();
    labelled(prev, rings, slab, section, limit, cancel)
}

/// `prev` minus the union of the convex polygons `cover`, arranging only `prev`'s boundaries
/// and the closed rings `boundary`, which must hold the boundary of that union (the union is
/// then the same on the whole of each face). `limit` and `cancel` as for [`subtract`].
pub(crate) fn subtract_cover(
    prev: &[Region],
    boundary: Vec<Vec<Vec2>>,
    cover: &[Vec<Vec2>],
    limit: usize,
    cancel: &Cancel,
) -> Result<Vec<Region>, SubtractError> {
    if cover.is_empty() {
        return Ok(prev.to_vec());
    }
    labelled(prev, boundary, cover, &[], limit, cancel)
}

/// The faces of the arrangement of `prev`'s boundaries and the rings `extra` that lie in `prev`, outside
/// every polygon of `cover` and outside the even-odd inside of `section`.
fn labelled(
    prev: &[Region],
    extra: Vec<Vec<Vec2>>,
    cover: &[Vec<Vec2>],
    section: &[Vec<Vec2>],
    limit: usize,
    cancel: &Cancel,
) -> Result<Vec<Region>, SubtractError> {
    let mut rings = region_rings(prev, limit)?;
    rings.extend(extra);
    let grid = PolyGrid::new(cover);
    let keep = |q: Vec2| {
        prev.iter().any(|r| r.contains(q)) && !grid.covers(q) && !slice::inside_even_odd(section, q)
    };
    faces_where(&rings, &keep, SIMPLIFY, limit, cancel)
}

/// The boundaries of `regions` as closed rings of points.
pub(crate) fn region_rings(regions: &[Region], limit: usize) -> Result<Vec<Vec<Vec2>>, GeomError> {
    let mut rings: Vec<Vec<Vec2>> = Vec::new();
    for r in regions {
        for b in std::iter::once(r.outer()).chain(r.holes()) {
            rings.push(b.linearize(ARC_TOL, limit)?);
        }
    }
    Ok(rings)
}

/// The faces of the arrangement of the closed rings `rings` whose point inside `keep` accepts,
/// as regions (see the module note), their boundaries simplified within `simplify` (mm; 0
/// leaves out only points exactly on a straight run). `limit` and `cancel` as for
/// [`subtract`].
pub(crate) fn faces_where(
    rings: &[Vec<Vec2>],
    keep: &dyn Fn(Vec2) -> bool,
    simplify: f64,
    limit: usize,
    cancel: &Cancel,
) -> Result<Vec<Region>, SubtractError> {
    let arr = arrange_cancellable(rings, limit, cancel)?;
    let mut out = Vec::new();
    for (k, face) in arr.faces.iter().enumerate() {
        if k.is_multiple_of(FACES_PER_CHECK) {
            cancel.check().map_err(|_| SubtractError::Cancelled)?;
        }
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
        if !keep(q) {
            continue;
        }
        if let Some(r) = region(face, &arr.vertices, simplify)? {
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
fn region(
    face: &pathcraft_geom::Face,
    vertices: &[Vec2],
    tol: f64,
) -> Result<Option<Region>, GeomError> {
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
                pts.push((p + into_face(pos(k + n - 1), p, pos(k + 1)) * PINCH, true));
            } else {
                pts.push((p, false));
            }
        }
        simplify(pts, tol)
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

/// The ring without repeated points and without the points it can do without: walking round
/// it, a point is left out while every point left out since the last one kept lies within
/// `tol` ([`SIMPLIFY`] for a level's material) of the straight edge from that one to the next point (a sleeve, after
/// K. Reumann, A. P. M. Witkam, "Optimizing curve segmentation in computer graphics", 1974).
/// Points marked `fixed` (moved apart where boundaries meet) are always kept. Nearly straight
/// runs (a mesh in single precision has them everywhere) otherwise make offsetting fail.
fn simplify(pts: Vec<(Vec2, bool)>, tol: f64) -> Vec<Vec2> {
    let n = pts.len();
    // Start at a fixed point or the first, so the loop's own start is a point kept anyway.
    let start = pts.iter().position(|p| p.1).unwrap_or(0);
    let at = |k: usize| pts.get((start + k) % n).copied();
    let Some((first, _)) = at(0) else {
        return Vec::new();
    };
    let mut out = vec![first];
    let mut skipped: Vec<Vec2> = Vec::new();
    for k in 1..n {
        let (Some((p, fixed)), Some((next, _))) = (at(k), at(k + 1)) else {
            continue;
        };
        let Some(&anchor) = out.last() else { continue };
        if p == anchor {
            continue;
        }
        let fits = !fixed
            && skipped.len() < MAX_SKIPPED
            && std::iter::once(p)
                .chain(skipped.iter().copied())
                .all(|q| seg_dist(q, anchor, next) <= tol);
        if fits && next != anchor {
            skipped.push(p);
        } else {
            out.push(p);
            skipped.clear();
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    if out.len() < 3 {
        return pts.into_iter().map(|p| p.0).collect();
    }
    out
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// The stock outline grown by `grow`: the rectangle `[min, max]` dilated by a disc of that
/// radius (rounded corners), so shrinking it by `grow` gives the rectangle back, and the
/// opening of it by any smaller disc is itself (no unreachable corners).
pub(crate) fn grown_rect(min: Vec2, max: Vec2, grow: f64) -> Result<Region, GeomError> {
    // A quarter turn counter-clockwise: tan(90° / 4).
    let q = m::tan(m::PI / 8.0);
    let g = grow;
    let outer = Polyline::new(
        vec![
            Vertex::line(Vec2::new(min.x, min.y - g)),
            Vertex::arc(Vec2::new(max.x, min.y - g), q),
            Vertex::line(Vec2::new(max.x + g, min.y)),
            Vertex::arc(Vec2::new(max.x + g, max.y), q),
            Vertex::line(Vec2::new(max.x, max.y + g)),
            Vertex::arc(Vec2::new(min.x, max.y + g), q),
            Vertex::line(Vec2::new(min.x - g, max.y)),
            Vertex::arc(Vec2::new(min.x - g, min.y), q),
        ],
        true,
    )?;
    Region::new(outer, Vec::new())
}

/// Whether `region` and the open rectangle `(min, max)` share a point: an edge of the region
/// passes through the rectangle's inside, or the region holds its centre.
pub(crate) fn meets_rect(region: &Region, min: Vec2, max: Vec2) -> bool {
    let inside = |p: Vec2| p.x > min.x && p.x < max.x && p.y > min.y && p.y < max.y;
    if region.contains((min + max) * 0.5) {
        return true;
    }
    std::iter::once(region.outer())
        .chain(region.holes())
        .any(|b| {
            let Ok(pts) = b.linearize(ARC_TOL, usize::MAX) else {
                // Unreadable: count it as meeting, so nothing is skipped.
                return true;
            };
            let n = pts.len();
            (0..n).any(|i| {
                let (Some(&a), Some(&c)) = (pts.get(i), pts.get((i + 1) % n)) else {
                    return false;
                };
                clip_segment(a, c, min, max).is_some_and(|(p, q)| inside((p + q) * 0.5))
            })
        })
}

/// The piece of the segment `ab` inside the closed rectangle `[min, max]` (Liang–Barsky).
fn clip_segment(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> Option<(Vec2, Vec2)> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-d.x, a.x - min.x),
        (d.x, max.x - a.x),
        (-d.y, a.y - min.y),
        (d.y, max.y - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    (t0 <= t1).then(|| (a + d * t0, a + d * t1))
}
