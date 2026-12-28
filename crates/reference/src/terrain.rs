//! A closed mesh of the stock left below a piecewise planar surface: the derived part of a
//! setup with a V-carving ([`crate::carve`]), whose faces slope.
//!
//! Source: snap rounding, J. D. Hobby, "Practical segment intersection with finite precision
//! output", Computational Geometry 13 (1999), and L. Guibas and D. Marimont, "Rounding
//! arrangements dynamically", IJCGA 8 (1998); the rest has no published algorithm beyond its
//! parts. The input is a partition of the stock's rectangle into convex cells, each with an
//! affine height, clipped cell by cell in floating point. Copies of one corner are welded
//! within [`WELD`] (a hash grid finds the neighbours). The arrangement of the cells' edges is
//! then snap rounded on the grid [`SNAP`], 2⁻²³ mm (D142, D170: a power of two, so that no
//! design coordinate in decimal or binary fractions lies on a pixel's border, where one float
//! step would pick the pixel; heights merge within `SAME_HEIGHT`, 2e-7 mm, what half a pixel
//! splits a 60° bit's slope by): every pixel that holds a corner or a crossing
//! of two edges (welded like a corner) is hot, and every edge runs through the centre of each
//! hot pixel it meets, walked from its lesser end so both cells beside it pass them in one
//! order. So neighbouring cells share their edges corner for corner (no T-junctions), and a
//! sliver whose corners all fall in hot pixels the edges beside it pass closes up (#143).
//!
//! The limit: snap rounding keeps the topology of what it is given, so it is exact only for a
//! partition whose copies of a corner, and corners lying on an edge, agree within [`WELD`].
//! Copies farther apart (`sloped`'s differ by about 1e-14 mm) that fall on either side of a
//! pixel's border stay apart, and the mesh is refused ("gap", "overlap"), never repaired; so
//! is a corner exactly on a border one float step off its neighbour's edge (coordinates on odd
//! multiples of 2⁻²⁴ mm; the grid is a power of two so that designs do not land there, D170). A snapped cell is weakly
//! simple; it is split into simple loops (`lobes`). Each loop becomes a fan of triangles about its
//! centroid on top and the same, reversed, on the stock's bottom. Where the heights on the two
//! sides of an edge differ (a flat cut's wall), a vertical wall joins them, its vertical sides
//! split at every height that meets that corner, as in `derive` (the oracle's closed-mesh rule,
//! oracle.md §1). The result is checked for closedness before use; anything else is an error,
//! never a mesh repaired silently.

use std::collections::BTreeMap;

use crate::carve::Affine;
use crate::carve::area;
use crate::carve::segment_box_distance;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// Corners closer than this (mm) are one.
pub const WELD: f64 = 1e-9;
/// The snap grid (mm), 2⁻²³ ≈ 1.19e-7, the owner's (D142, D170): about 10 times the largest
/// float distance seen between corners that are one in exact arithmetic (1.2e-8 mm), and 8e4
/// times below `gouge_mm`. A power of two, so its pixels' borders (odd multiples of 2⁻²⁴) lie
/// off the decimal and binary fractions designs give, such as multiples of 1/256 mm or in.
pub const SNAP: f64 = 1.0 / 8_388_608.0;
/// Heights at one corner closer than this (mm) are one: 2e-7, the owner's (D170), the most a
/// snapped corner, half a pixel off where two cells meet, splits a 60° bit's slope there.
const SAME_HEIGHT: f64 = 2e-7;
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
}

/// The hot pixels: the closed squares of side [`SNAP`] about the grid points that hold a
/// (welded) corner of a cell or a crossing of two cells' edges (Hobby 1999). Each keeps the
/// first point found in it, where the cells' heights are taken.
struct Hot {
    /// Each hot pixel's grid point (in steps of [`SNAP`]) and corner, by id.
    keys: Vec<(i64, i64)>,
    corners: Vec<Vec2>,
    ids: BTreeMap<(i64, i64), u32>,
    /// The hot pixels by the [`GRID`] cell their centre lies in.
    grid: BTreeMap<(i64, i64), Vec<u32>>,
}

impl Hot {
    fn bucket(p: Vec2) -> (i64, i64) {
        ((p.x / GRID).floor() as i64, (p.y / GRID).floor() as i64)
    }

    fn pixel(p: Vec2) -> (i64, i64) {
        ((p.x / SNAP).round() as i64, (p.y / SNAP).round() as i64)
    }

    fn centre(k: (i64, i64)) -> Vec2 {
        Vec2::new(k.0 as f64 * SNAP, k.1 as f64 * SNAP)
    }

    /// The hot pixel of a cell's corner, made hot if it is not.
    fn add(&mut self, p: Vec2) -> u32 {
        let k = Self::pixel(p);
        if let Some(&i) = self.ids.get(&k) {
            return i;
        }
        let i = self.keys.len() as u32;
        self.keys.push(k);
        self.corners.push(p);
        self.ids.insert(k, i);
        self.grid
            .entry(Self::bucket(Self::centre(k)))
            .or_default()
            .push(i);
        i
    }

    fn pos(&self, i: u32) -> Vec2 {
        self.keys
            .get(i as usize)
            .map_or(Vec2::ZERO, |&k| Self::centre(k))
    }

    /// The hot pixels the segment a–b meets, in order from a: the segment snapped (Hobby
    /// 1999). The pixel of a comes first and that of b last. Pixels are tested in steps of the
    /// grid, as [`Hot::pixel`] rounds, so a corner on a pixel's border meets both pixels there.
    fn snapped(&self, a: Vec2, b: Vec2) -> Vec<u32> {
        // Walked from the lesser end (by x, then y) and turned round after, so that the two
        // cells beside an edge, which run it in opposite directions, pass its pixels in one
        // order where two of them lie level across it.
        if (b.x, b.y) < (a.x, a.y) {
            let mut out = self.snapped(b, a);
            out.reverse();
            return out;
        }
        let d = b - a;
        let lo = a.min(b);
        let hi = a.max(b);
        let (k0, k1) = (Self::bucket(lo), Self::bucket(hi));
        // Farther than this (mm) in x or y from the segment, no pixel centre has a pixel that
        // meets it.
        let reach = SNAP;
        let mut found: Vec<(f64, u32)> = Vec::new();
        // Walk the grid cells the segment's box covers, column by column; long thin boxes are
        // limited to the cells near the segment.
        for kx in k0.0.saturating_sub(1)..=k1.0.saturating_add(1) {
            let x0 = kx as f64 * GRID;
            let x1 = x0 + GRID;
            // The y range of the segment's points that a pixel centred in this column can
            // meet: those whose x is within the column widened by `reach` on each side. Found
            // as the segment's parameters there, clamped to the segment: a nearly vertical
            // segment (issue #529) gets its whole y range instead of the y of one end
            // extrapolated from x.
            let (sa, sb) = if d.x == 0.0 {
                (0.0, 1.0)
            } else {
                let s0 = (x0 - reach - a.x) / d.x;
                let s1 = (x1 + reach - a.x) / d.x;
                (s0.min(s1).max(0.0), s0.max(s1).min(1.0))
            };
            // An empty or NaN range: no part of the segment is near this column.
            if sa.partial_cmp(&sb).is_none_or(|o| o.is_gt()) {
                continue;
            }
            let (ya, yb) = {
                let (y0, y1) = (a.y + d.y * sa, a.y + d.y * sb);
                (y0.min(y1) - reach, y0.max(y1) + reach)
            };
            let (r0, r1) = (
                ((ya.max(lo.y - reach) / GRID).floor() as i64).saturating_sub(1),
                ((yb.min(hi.y + reach) / GRID).floor() as i64).saturating_add(1),
            );
            for ky in r0..=r1 {
                let Some(list) = self.grid.get(&(kx, ky)) else {
                    continue;
                };
                for &i in list {
                    let Some(&k) = self.keys.get(i as usize) else {
                        continue;
                    };
                    // In steps of the grid about the pixel's centre, as `pixel` rounds.
                    let to = |p: Vec2| Vec2::new(p.x / SNAP - k.0 as f64, p.y / SNAP - k.1 as f64);
                    let r = Vec2::new(0.5, 0.5);
                    if segment_box_distance(to(a), to(b), -r, r) <= 0.0 {
                        found.push(((self.pos(i) - a).dot(d), i));
                    }
                }
            }
        }
        found.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let (ga, gb) = (
            self.ids.get(&Self::pixel(a)).copied(),
            self.ids.get(&Self::pixel(b)).copied(),
        );
        let mut out: Vec<u32> = Vec::with_capacity(found.len() + 2);
        out.extend(ga);
        for (_, g) in found {
            if Some(g) != ga && Some(g) != gb {
                out.push(g);
            }
        }
        if gb != ga {
            out.extend(gb);
        }
        out
    }
}

/// The points where the cells' edges cross: two edges that share no corner and lie on
/// strictly opposite sides of each other's line. The edges are filed by the [`GRID`] cells
/// they pass, at most [`MAX_CELLS`] entries in all (AGENTS.md rule 3); past that, an error.
fn crossings(points: &[Vec2], loops: &[(Vec<u32>, Affine)]) -> Result<Vec<Vec2>, String> {
    let at = |i: u32| points.get(i as usize).copied().unwrap_or_default();
    let mut segments: std::collections::BTreeSet<(u32, u32)> = std::collections::BTreeSet::new();
    for (ids, _) in loops {
        let n = ids.len();
        for k in 0..n {
            let (Some(&a), Some(&b)) = (ids.get(k), ids.get((k + 1) % n)) else {
                continue;
            };
            segments.insert((a.min(b), a.max(b)));
        }
    }
    let segments: Vec<(u32, u32)> = segments.into_iter().collect();
    // The segments by the grid cells they pass.
    let mut buckets: BTreeMap<(i64, i64), Vec<u32>> = BTreeMap::new();
    let mut filed = 0usize;
    for (si, &(a, b)) in segments.iter().enumerate() {
        let (pa, pb) = (at(a), at(b));
        let d = pb - pa;
        let (lo, hi) = (pa.min(pb), pa.max(pb));
        let (k0, k1) = (Hot::bucket(lo), Hot::bucket(hi));
        for kx in k0.0..=k1.0 {
            let x0 = kx as f64 * GRID;
            let x1 = x0 + GRID;
            let (sa, sb) = if d.x == 0.0 {
                (0.0, 1.0)
            } else {
                let s0 = (x0 - pa.x) / d.x;
                let s1 = (x1 - pa.x) / d.x;
                (s0.min(s1).max(0.0), s0.max(s1).min(1.0))
            };
            if sa.partial_cmp(&sb).is_none_or(|o| o.is_gt()) {
                continue;
            }
            let (y0, y1) = (pa.y + d.y * sa, pa.y + d.y * sb);
            let (r0, r1) = (
                ((y0.min(y1).max(lo.y) / GRID).floor() as i64).saturating_sub(1),
                ((y0.max(y1).min(hi.y) / GRID).floor() as i64).saturating_add(1),
            );
            // Counted before the column is filed, so no edge walks past the cap.
            let rows = usize::try_from(r1.saturating_sub(r0)).unwrap_or(usize::MAX);
            filed = filed.saturating_add(rows.saturating_add(1));
            if filed > MAX_CELLS {
                return Err(format!(
                    "the derived part needs more than {MAX_CELLS} faces"
                ));
            }
            for ky in r0..=r1 {
                buckets.entry((kx, ky)).or_default().push(si as u32);
            }
        }
    }
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let mut seen: std::collections::BTreeSet<(u32, u32)> = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for list in buckets.values() {
        for (n, &i) in list.iter().enumerate() {
            for &j in list.iter().skip(n + 1) {
                let (Some(&(a, b)), Some(&(c, e))) =
                    (segments.get(i as usize), segments.get(j as usize))
                else {
                    continue;
                };
                if a == c || a == e || b == c || b == e || !seen.insert((i.min(j), i.max(j))) {
                    continue;
                }
                let (pa, pb, pc, pe) = (at(a), at(b), at(c), at(e));
                let (d1, d2) = (o(pc, pe, pa), o(pc, pe, pb));
                let (d3, d4) = (o(pa, pb, pc), o(pa, pb, pe));
                if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
                    out.push(pa + (pb - pa) * (d1 / (d1 - d2)));
                }
            }
        }
    }
    Ok(out)
}

/// A snapped cell's loop as simple loops. Snap rounding keeps a convex cell weakly simple
/// (Hobby 1999): where part of it narrower than a pixel closes up, the loop runs along an edge
/// both ways (a bridge) or passes a pixel twice (a pinch). Both ways of a bridge cancel; at a
/// pinch each loop turns as tightly to the left as it can, which keeps the cell's part on its
/// left.
fn lobes(ids: &[u32], keys: &[(i64, i64)]) -> Vec<Vec<u32>> {
    let n = ids.len();
    let mut count: BTreeMap<(u32, u32), i64> = BTreeMap::new();
    for k in 0..n {
        let (Some(&a), Some(&b)) = (ids.get(k), ids.get((k + 1) % n)) else {
            continue;
        };
        if a != b {
            *count.entry((a, b)).or_insert(0) += 1;
        }
    }
    // The edges left once the two ways of each bridge cancel, by their start.
    let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut left = 0usize;
    for (&(a, b), &c) in &count {
        let back = count.get(&(b, a)).copied().unwrap_or(0);
        for _ in 0..(c - back).max(0) {
            out.entry(a).or_default().push(b);
            left += 1;
        }
    }
    let key = |i: u32| keys.get(i as usize).copied().unwrap_or_default();
    let vec = |a: u32, b: u32| {
        let (p, q) = (key(a), key(b));
        (
            i128::from(q.0) - i128::from(p.0),
            i128::from(q.1) - i128::from(p.1),
        )
    };
    // Saturating: corners from hostile input may lie anywhere (AGENTS.md rule 3).
    let cross = |u: (i128, i128), v: (i128, i128)| {
        u.0.saturating_mul(v.1)
            .saturating_sub(u.1.saturating_mul(v.0))
    };
    let dot = |u: (i128, i128), v: (i128, i128)| {
        u.0.saturating_mul(v.0)
            .saturating_add(u.1.saturating_mul(v.1))
    };
    // Where v lies turning clockwise from r: (half, v), halves (0, π), π, (π, 2π), 2π.
    let half = |r: (i128, i128), v: (i128, i128)| {
        let (c, d) = (cross(r, v), dot(r, v));
        if c < 0 {
            0
        } else if c == 0 && d < 0 {
            1
        } else if c > 0 {
            2
        } else {
            3
        }
    };
    let mut loops: Vec<Vec<u32>> = Vec::new();
    // Every step uses up an edge, so this ends.
    while let Some((&start, _)) = out.iter().find(|(_, v)| !v.is_empty()) {
        let mut lp = vec![start];
        let (mut prev, mut cur) = (start, start);
        let mut first = true;
        for _ in 0..=left {
            let Some(cands) = out.get_mut(&cur) else {
                break;
            };
            let pick = if first {
                Some(0)
            } else {
                let r = vec(cur, prev);
                (0..cands.len()).min_by(|&i, &j| {
                    let (Some(&wi), Some(&wj)) = (cands.get(i), cands.get(j)) else {
                        return std::cmp::Ordering::Equal;
                    };
                    let (vi, vj) = (vec(cur, wi), vec(cur, wj));
                    half(r, vi)
                        .cmp(&half(r, vj))
                        .then_with(|| cross(vi, vj).cmp(&0))
                })
            };
            let Some(i) = pick else {
                break;
            };
            if i >= cands.len() {
                break;
            }
            let next = cands.swap_remove(i);
            first = false;
            if next == start {
                break;
            }
            lp.push(next);
            prev = cur;
            cur = next;
        }
        loops.push(lp);
    }
    loops
}

/// A snapped loop cleaned of repeated pixels and of spikes (a → b → a), which enclose
/// nothing. `None` where nothing is left that encloses an area.
fn cleaned(mut ids: Vec<u32>, keys: &[(i64, i64)]) -> Option<Vec<u32>> {
    // Every pass removes a pixel, so this ends.
    loop {
        let n = ids.len();
        if n < 3 {
            return None;
        }
        let mut removed = false;
        for k in 0..n {
            let (Some(&a), Some(&b), Some(&c)) =
                (ids.get(k), ids.get((k + 1) % n), ids.get((k + 2) % n))
            else {
                continue;
            };
            if a == b {
                ids.remove((k + 1) % n);
                removed = true;
                break;
            }
            if a == c {
                // a → b → a: drop b and one a.
                let (i, j) = ((k + 1) % n, (k + 2) % n);
                ids.remove(i.max(j));
                ids.remove(i.min(j));
                removed = true;
                break;
            }
        }
        if !removed {
            break;
        }
    }
    // Twice the area in grid steps², exactly.
    let n = ids.len();
    let mut twice: i128 = 0;
    for k in 0..n {
        let (Some(&a), Some(&b)) = (ids.get(k), ids.get((k + 1) % n)) else {
            continue;
        };
        let (Some(&p), Some(&q)) = (keys.get(a as usize), keys.get(b as usize)) else {
            return None;
        };
        let c =
            (i128::from(p.0) * i128::from(q.1)).saturating_sub(i128::from(q.0) * i128::from(p.1));
        twice = twice.saturating_add(c);
    }
    (twice != 0).then_some(ids)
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
    let mut hot = Hot {
        keys: Vec::new(),
        corners: Vec::new(),
        ids: BTreeMap::new(),
        grid: BTreeMap::new(),
    };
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
        covered += area(&c.poly);
        if ids.len() >= 3 {
            loops.push((ids, c.z));
        }
    }
    let want = (x1 - x0) * (y1 - y0);
    if (covered - want).abs() > 1e-6 * want.max(1.0) {
        return Err(format!(
            "the faces cover {covered} mm² of the {want} mm² stock"
        ));
    }
    for &p in &w.points {
        hot.add(p);
    }
    // Where two cells' edges cross, as floating point leaves them, is hot too (Hobby 1999):
    // otherwise the snapped edges could cross.
    // A crossing within the weld of a corner is that corner (two copies of one edge that
    // overlap cross at their shared corner, as floating point leaves them).
    for p in crossings(&w.points, &loops)? {
        let i = w.id(p);
        if let Some(&q) = w.points.get(i as usize) {
            hot.add(q);
        }
    }
    // Snap rounding (D142): every edge runs through the centre of each hot pixel it meets, so
    // the cells share their edges corner for corner (no T-junctions), and what is narrower
    // than a pixel closes up. Cells that enclose nothing after it are dropped.
    let mut full: Vec<(Vec<u32>, Affine)> = Vec::with_capacity(loops.len());
    let at = |i: u32| w.points.get(i as usize).copied().unwrap_or_default();
    for (ids, z) in &loops {
        let n = ids.len();
        let mut out: Vec<u32> = Vec::with_capacity(n);
        for k in 0..n {
            let (Some(&a), Some(&b)) = (ids.get(k), ids.get((k + 1) % n)) else {
                continue;
            };
            let mut s = hot.snapped(at(a), at(b));
            s.pop();
            out.extend(s);
        }
        for lobe in lobes(&out, &hot.keys) {
            if let Some(ids) = cleaned(lobe, &hot.keys) {
                full.push((ids, *z));
            }
        }
    }
    let pos = |i: u32| hot.pos(i);
    // Where the cells' heights are taken at a corner: the cell corner that made its pixel hot.
    // Cells that meet there meet at that point to within the rounding of the arrangement,
    // whereas the pixel's centre lies up to half a pixel off their common edge, which would
    // split a sloped face's height there (SAME_HEIGHT).
    let source = |i: u32| hot.corners.get(i as usize).copied().unwrap_or_default();

    // The height of each cell at each corner; a cell is material when its surface stands
    // above the bottom.
    let mut heights: Vec<Option<Vec<f64>>> = Vec::with_capacity(full.len());
    for (ids, z) in &full {
        let hs: Vec<f64> = ids.iter().map(|&i| z.at(source(i)).min(zt)).collect();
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
    let mut at: Vec<Vec<f64>> = vec![vec![zb]; hot.keys.len()];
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
    // The merged height at corner i nearest h, by its place in `at`.
    let nearest = |i: u32, h: f64| -> Option<usize> {
        let list = at.get(i as usize)?;
        let k = list.partition_point(|&x| x < h);
        match (k.checked_sub(1), list.get(k)) {
            (Some(j), Some(&b)) => {
                let a = list.get(j).copied().unwrap_or(b);
                Some(if h - a <= b - h { j } else { k })
            }
            (Some(j), None) => Some(j),
            (None, Some(_)) => Some(k),
            (None, None) => None,
        }
    };
    // The heights as the mesh takes them: each merged height lowered to the least of its cells'
    // planes at the pixel's centre, where the corner is placed. A snapped corner lies up to half
    // a pixel from where the cells meet; there the lowest plane of the cells meeting in that
    // height is at or below the surface the cells describe (their least, on a ridge; above it
    // only where a neighbour stands higher), so the derived part stays no larger than the
    // carving, never above it by the snap. Lowered, they keep their order and stay above the
    // bottom.
    let mut low: Vec<Vec<f64>> = at.clone();
    for ((ids, z), hs) in full.iter().zip(&heights) {
        let Some(hs) = hs else { continue };
        for (&i, &h) in ids.iter().zip(hs) {
            let placed = z.at(pos(i)).min(zt);
            if let Some(slot) = nearest(i, h).and_then(|k| low.get_mut(i as usize)?.get_mut(k)) {
                *slot = slot.min(placed).max(zb);
            }
        }
    }
    for list in &mut low {
        for k in 1..list.len() {
            if let (Some(&prev), Some(cur)) = (list.get(k - 1), list.get(k)) {
                let up = cur.max(prev);
                if let Some(slot) = list.get_mut(k) {
                    *slot = up;
                }
            }
        }
    }
    let canon = |i: u32, h: f64| -> f64 {
        nearest(i, h)
            .and_then(|k| low.get(i as usize)?.get(k).copied())
            .unwrap_or(h)
    };

    let mut verts: Vec<Vec3> = Vec::new();
    let mut ids3: BTreeMap<(u32, u64), u32> = BTreeMap::new();
    let mut vid = |i: u32, z: f64, verts: &mut Vec<Vec3>| -> u32 {
        *ids3.entry((i, z.to_bits())).or_insert_with(|| {
            let p = hot.pos(i);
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
    // The stock's rim runs through the pixel.
    let on_rim = |p: Vec2| {
        let h = 0.5 * SNAP;
        (p.x - x0).abs() <= h
            || (p.x - x1).abs() <= h
            || (p.y - y0).abs() <= h
            || (p.y - y1).abs() <= h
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
            let mut c: Vec<f64> = low
                .get(i as usize)
                .map(|l| l.iter().copied().filter(|&z| z >= lo && z <= hi).collect())
                .unwrap_or_default();
            c.dedup();
            c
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
