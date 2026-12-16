//! A closed mesh of the stock left below a piecewise planar surface: the derived part of a
//! setup with a V-carving ([`crate::carve`]), whose faces slope.
//!
//! Source: no published algorithm beyond its parts. The input is a partition of the stock's
//! rectangle into convex cells, each with an affine height. Corners are welded within
//! [`WELD`] (a hash grid finds the neighbours), and every corner that lies on another cell's
//! edge is inserted into that edge, so neighbouring cells share their edges corner for corner
//! (no T-junctions). Each cell becomes a fan of triangles about its centroid on top and the
//! same, reversed, on the stock's bottom. Where the heights on the two sides of an edge differ
//! (a flat cut's wall), a vertical wall joins them, its vertical sides split at every height
//! that meets that corner, as in `derive` (the oracle's closed-mesh rule, oracle.md §1). The
//! result is checked for closedness before use; anything else is an error, never a mesh
//! repaired silently.

use std::collections::BTreeMap;

use crate::carve::Affine;
use crate::carve::area;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// Corners closer than this (mm) are one.
pub const WELD: f64 = 1e-9;
/// A corner within this distance (mm) of an edge lies on it.
const ON_EDGE: f64 = 1e-8;
/// Heights at one corner closer than this (mm) are one.
const SAME_HEIGHT: f64 = 1e-7;
/// The hash grid's cell (mm).
const GRID: f64 = 0.05;
/// The most cells and corners (AGENTS.md rule 3).
pub const MAX_CELLS: usize = 4_000_000;

/// A convex cell, counter-clockwise, and its height.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub poly: Vec<Vec2>,
    pub z: Affine,
}

/// Corners welded within [`WELD`].
struct Welder {
    points: Vec<Vec2>,
    grid: BTreeMap<(i64, i64), Vec<u32>>,
}

impl Welder {
    fn key(p: Vec2) -> (i64, i64) {
        ((p.x / GRID).floor() as i64, (p.y / GRID).floor() as i64)
    }

    fn id(&mut self, p: Vec2) -> u32 {
        let (kx, ky) = Self::key(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = self.grid.get(&(kx + dx, ky + dy)) {
                    for &i in list {
                        if self
                            .points
                            .get(i as usize)
                            .is_some_and(|q| (*q - p).length() <= WELD)
                        {
                            return i;
                        }
                    }
                }
            }
        }
        let i = self.points.len() as u32;
        self.points.push(p);
        self.grid.entry((kx, ky)).or_default().push(i);
        i
    }

    /// The corners within `ON_EDGE` of the segment a–b, strictly between its ends, in order.
    fn on_segment(&self, a: u32, b: u32) -> Vec<u32> {
        let (Some(&pa), Some(&pb)) = (self.points.get(a as usize), self.points.get(b as usize))
        else {
            return Vec::new();
        };
        let d = pb - pa;
        let l2 = d.dot(d);
        if l2 <= 0.0 {
            return Vec::new();
        }
        let lo = pa.min(pb);
        let hi = pa.max(pb);
        let (k0, k1) = (Self::key(lo), Self::key(hi));
        let mut found: Vec<(f64, u32)> = Vec::new();
        let len = l2.sqrt();
        // Walk the grid cells the segment's box covers, row by row; long thin boxes are
        // limited to the cells near the segment.
        for kx in (k0.0 - 1)..=(k1.0 + 1) {
            let x0 = kx as f64 * GRID;
            let x1 = x0 + GRID;
            // The y range of the segment's points that a corner in this column can lie within
            // ON_EDGE of: those whose x is within the column widened by ON_EDGE on each side
            // (twice, for the rounding of `key` and of `x0`). Found as the segment's parameters
            // there, clamped to the segment: a nearly vertical segment (issue #529) gets its
            // whole y range instead of the y of one end extrapolated from x.
            let margin = 2.0 * ON_EDGE;
            let (sa, sb) = if d.x == 0.0 {
                (0.0, 1.0)
            } else {
                let s0 = (x0 - margin - pa.x) / d.x;
                let s1 = (x1 + margin - pa.x) / d.x;
                (s0.min(s1).max(0.0), s0.max(s1).min(1.0))
            };
            // An empty or NaN range: no part of the segment is near this column.
            if sa.partial_cmp(&sb).is_none_or(|o| o.is_gt()) {
                continue;
            }
            let (ya, yb) = {
                let (y0, y1) = (pa.y + d.y * sa, pa.y + d.y * sb);
                (y0.min(y1) - margin, y0.max(y1) + margin)
            };
            let (r0, r1) = (
                (ya.max(lo.y) / GRID).floor() as i64 - 1,
                (yb.min(hi.y) / GRID).floor() as i64 + 1,
            );
            for ky in r0..=r1 {
                let Some(list) = self.grid.get(&(kx, ky)) else {
                    continue;
                };
                for &i in list {
                    if i == a || i == b {
                        continue;
                    }
                    let Some(&p) = self.points.get(i as usize) else {
                        continue;
                    };
                    let s = (p - pa).dot(d) / l2;
                    if s * len <= WELD || (1.0 - s) * len <= WELD {
                        continue;
                    }
                    if d.cross(p - pa).abs() / len <= ON_EDGE {
                        found.push((s, i));
                    }
                }
            }
        }
        found.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        found.dedup_by_key(|x| x.1);
        found.into_iter().map(|x| x.1).collect()
    }
}

/// The closed mesh of the stock box `stock` below the surface `cells` (a partition of the
/// stock's rectangle). Faces at or below the stock's bottom leave nothing; a sloped face that
/// reaches it is an error.
pub fn terrain(stock: Aabb3, cells: &[Cell]) -> Result<Mesh, String> {
    let (zb, zt) = (stock.min.z, stock.max.z);
    let (x0, y0, x1, y1) = (stock.min.x, stock.min.y, stock.max.x, stock.max.y);
    if cells.len() > MAX_CELLS {
        return Err(format!(
            "the derived part needs more than {MAX_CELLS} faces"
        ));
    }
    let mut w = Welder {
        points: Vec::new(),
        grid: BTreeMap::new(),
    };
    // Welded loops; cells that collapse are dropped (their area is below the welding).
    let mut loops: Vec<(Vec<u32>, Affine)> = Vec::with_capacity(cells.len());
    let mut covered = 0.0;
    for c in cells {
        if c.poly.iter().any(|p| !p.is_finite())
            || ![c.z.a, c.z.b, c.z.c].iter().all(|v| v.is_finite())
        {
            return Err("the derived part has a face with no finite height".to_owned());
        }
        let mut ids: Vec<u32> = Vec::with_capacity(c.poly.len());
        for &p in &c.poly {
            let i = w.id(p);
            if ids.last() != Some(&i) {
                ids.push(i);
            }
        }
        while ids.len() > 1 && ids.first() == ids.last() {
            ids.pop();
        }
        if ids.len() < 3 {
            continue;
        }
        covered += area(&c.poly);
        loops.push((ids, c.z));
    }
    let want = (x1 - x0) * (y1 - y0);
    if (covered - want).abs() > 1e-6 * want.max(1.0) {
        return Err(format!(
            "the faces cover {covered} mm² of the {want} mm² stock"
        ));
    }
    // No T-junctions: every corner on an edge becomes a corner of it.
    let mut full: Vec<(Vec<u32>, Affine)> = Vec::with_capacity(loops.len());
    for (ids, z) in &loops {
        let n = ids.len();
        let mut out = Vec::with_capacity(n);
        for k in 0..n {
            let (Some(&a), Some(&b)) = (ids.get(k), ids.get((k + 1) % n)) else {
                continue;
            };
            out.push(a);
            out.extend(w.on_segment(a, b));
        }
        full.push((out, *z));
    }
    let pos = |i: u32| w.points.get(i as usize).copied().unwrap_or_default();

    // The height of each cell at each corner; a cell is material when its surface stands
    // above the bottom.
    let mut heights: Vec<Option<Vec<f64>>> = Vec::with_capacity(full.len());
    for (ids, z) in &full {
        let hs: Vec<f64> = ids.iter().map(|&i| z.at(pos(i)).min(zt)).collect();
        let above = hs.iter().filter(|&&h| h > zb + 1e-9).count();
        if above == 0 {
            heights.push(None);
        } else if above < hs.len() {
            let at = ids
                .iter()
                .zip(&hs)
                .find(|(_, h)| **h <= zb + 1e-9)
                .map(|(&i, _)| pos(i))
                .unwrap_or_default();
            return Err(format!("the carving reaches the stock's bottom near {at}"));
        } else {
            heights.push(Some(hs));
        }
    }

    // The heights meeting at each corner, merged within SAME_HEIGHT.
    let mut at: Vec<Vec<f64>> = vec![vec![zb]; w.points.len()];
    for ((ids, _), hs) in full.iter().zip(&heights) {
        if let Some(hs) = hs {
            for (&i, &h) in ids.iter().zip(hs) {
                if let Some(list) = at.get_mut(i as usize) {
                    list.push(h);
                }
            }
        }
    }
    for list in &mut at {
        list.sort_by(f64::total_cmp);
        let mut merged: Vec<f64> = Vec::with_capacity(list.len());
        for &h in list.iter() {
            if merged.last().is_none_or(|&l| h - l > SAME_HEIGHT) {
                merged.push(h);
            }
        }
        *list = merged;
    }
    // The merged height at corner i nearest h.
    let canon = |i: u32, h: f64| -> f64 {
        let Some(list) = at.get(i as usize) else {
            return h;
        };
        let k = list.partition_point(|&x| x < h);
        let below = k.checked_sub(1).and_then(|j| list.get(j));
        match (below, list.get(k)) {
            (Some(&a), Some(&b)) => {
                if h - a <= b - h {
                    a
                } else {
                    b
                }
            }
            (Some(&a), None) => a,
            (None, Some(&b)) => b,
            (None, None) => h,
        }
    };

    let mut verts: Vec<Vec3> = Vec::new();
    let mut ids3: BTreeMap<(u32, u64), u32> = BTreeMap::new();
    let mut vid = |i: u32, z: f64, verts: &mut Vec<Vec3>| -> u32 {
        *ids3.entry((i, z.to_bits())).or_insert_with(|| {
            let p = w.points.get(i as usize).copied().unwrap_or_default();
            verts.push(Vec3::new(p.x, p.y, z));
            (verts.len() - 1) as u32
        })
    };
    let mut tris: Vec<[u32; 3]> = Vec::new();
    // Top and bottom fans.
    for ((ids, z), hs) in full.iter().zip(&heights) {
        let Some(hs) = hs else { continue };
        let n = ids.len();
        let top: Vec<u32> = ids
            .iter()
            .zip(hs)
            .map(|(&i, &h)| vid(i, canon(i, h), &mut verts))
            .collect();
        let bottom: Vec<u32> = ids.iter().map(|&i| vid(i, zb, &mut verts)).collect();
        if n == 3 {
            if let ([a, b, c], [d, e, f]) = (top.as_slice(), bottom.as_slice()) {
                tris.push([*a, *b, *c]);
                tris.push([*d, *f, *e]);
            }
            continue;
        }
        let centre = ids.iter().fold(Vec2::ZERO, |s, &i| s + pos(i)) * (1.0 / n as f64);
        let ct = verts.len() as u32;
        verts.push(Vec3::new(centre.x, centre.y, z.at(centre).min(zt)));
        let cb = verts.len() as u32;
        verts.push(Vec3::new(centre.x, centre.y, zb));
        for k in 0..n {
            let (Some(&a), Some(&b)) = (top.get(k), top.get((k + 1) % n)) else {
                continue;
            };
            tris.push([ct, a, b]);
            let (Some(&c), Some(&d)) = (bottom.get(k), bottom.get((k + 1) % n)) else {
                continue;
            };
            tris.push([cb, d, c]);
        }
    }

    // Edges and the cells on their two sides: (left of a → b, right of a → b) for a < b.
    let mut edges: BTreeMap<(u32, u32), (Option<usize>, Option<usize>)> = BTreeMap::new();
    for (ci, (ids, _)) in full.iter().enumerate() {
        let n = ids.len();
        for k in 0..n {
            let (Some(&a), Some(&b)) = (ids.get(k), ids.get((k + 1) % n)) else {
                continue;
            };
            let e = edges.entry((a.min(b), a.max(b))).or_insert((None, None));
            let slot = if a < b { &mut e.0 } else { &mut e.1 };
            if slot.is_some() {
                return Err(format!("faces of the derived part overlap near {}", pos(a)));
            }
            *slot = Some(ci);
        }
    }
    let on_rim = |p: Vec2| {
        (p.x - x0).abs() <= ON_EDGE
            || (p.x - x1).abs() <= ON_EDGE
            || (p.y - y0).abs() <= ON_EDGE
            || (p.y - y1).abs() <= ON_EDGE
    };
    // The height of cell `c` at corner `i` (the bottom where it leaves nothing).
    let height = |c: Option<usize>, i: u32| -> f64 {
        let Some(c) = c else { return zb };
        match (full.get(c), heights.get(c)) {
            (Some((ids, _)), Some(Some(hs))) => ids
                .iter()
                .position(|&j| j == i)
                .and_then(|k| hs.get(k))
                .map_or(zb, |&h| canon(i, h)),
            _ => zb,
        }
    };
    for (&(a, b), &(l, r)) in &edges {
        if (l.is_none() || r.is_none()) && !(on_rim(pos(a)) && on_rim(pos(b))) {
            return Err(format!(
                "the derived part has a gap near {} (faces touching at a point?)",
                pos(a)
            ));
        }
        let (la, lb, ra, rb) = (height(l, a), height(l, b), height(r, a), height(r, b));
        if la == ra && lb == rb {
            continue;
        }
        // The higher side on the left of u → v; the wall faces right.
        let (u, v, hu, hv, lu, lv) = if la >= ra && lb >= rb {
            (a, b, la, lb, ra, rb)
        } else if ra >= la && rb >= lb {
            (b, a, rb, ra, lb, la)
        } else {
            return Err(format!(
                "the surfaces of the derived part cross at an edge near {}",
                pos(a)
            ));
        };
        let chain = |i: u32, lo: f64, hi: f64| -> Vec<f64> {
            at.get(i as usize)
                .map(|l| l.iter().copied().filter(|&z| z >= lo && z <= hi).collect())
                .unwrap_or_default()
        };
        let (cu, cv) = (chain(u, lu, hu), chain(v, lv, hv));
        let (mut i, mut j) = (0usize, 0usize);
        while i + 1 < cu.len() || j + 1 < cv.len() {
            let (Some(&zu), Some(&zv)) = (cu.get(i), cv.get(j)) else {
                break;
            };
            let up_v = match (cu.get(i + 1), cv.get(j + 1)) {
                (Some(&nu), Some(&nv)) => nv <= nu,
                (None, Some(_)) => true,
                _ => false,
            };
            if up_v {
                let nv = cv.get(j + 1).copied().unwrap_or(zv);
                let t = [
                    vid(u, zu, &mut verts),
                    vid(v, zv, &mut verts),
                    vid(v, nv, &mut verts),
                ];
                tris.push(t);
                j += 1;
            } else {
                let nu = cu.get(i + 1).copied().unwrap_or(zu);
                let t = [
                    vid(u, zu, &mut verts),
                    vid(v, zv, &mut verts),
                    vid(u, nu, &mut verts),
                ];
                tris.push(t);
                i += 1;
            }
        }
    }
    crate::derive::closed_mesh(verts, tris)
}

#[cfg(test)]
mod tests;
