//! The wrapped part's mesh: the removals' walls at their radii ([`super::chain`]), checked, and
//! assembled in the coordinates (x, s, ρ) of the unrolled cylinder before every vertex is mapped
//! onto it ([`Cylinder::point`]).
//!
//! The faces: the cylinder's surface where nothing is removed (ρ = r_w), each removal's floor,
//! its walls (between consecutive radii, every edge of the ring at one radius joined to the same
//! edge at the next by two triangles), and the two end discs. The unrolled cylinder is cut into
//! strips of equal angle θ, so that no facet spans more than one strip: a chord of angle θ at
//! radius r stands r·θ²/8 inside the arc, and r_w·θ²/2 ≤ [`SHARE`]. On a wall facet between two
//! radii Δρ apart, linear interpolation of ρ·(cos φ, sin φ) adds a mixed term of about Δρ·θ/4
//! along the cylinder's tangent, which this bound does not cover; the facet's vertices lie on
//! the wall moved out by the shift (`chain`), and the tests measure the walls against the swept
//! tool to 1e-4 mm (`wrap::tests`). Every edge is cut at
//! every strip line it crosses, by one computation shared by both faces beside the edge, so the
//! faces meet without gaps; the surface and the floors are split by the strips with
//! `geom::arrange` and triangulated by ear clipping, as the plane's derived part is
//! ([`crate::derive`]). Copies of each ring one circumference to either side cover the seam;
//! a point on the seam's line is computed once, from the copy that meets it at s = 0, and the
//! mesh is checked to be closed and edge-manifold before use.

use std::collections::BTreeMap;

use pathcraft_geom::POINT_EPS;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::arrange;
use pathcraft_geom::triangulate;
use pathcraft_mesh::Mesh;

use super::Cylinder;
use super::Removal;
use super::chain;
use super::chain::Grow;
use super::chain::SHARE;
use super::chain::Wall;
use crate::Error;
use crate::code;
use crate::derive::MAX_SEGMENTS;
use crate::derive::closed_mesh;

/// Where a mesh vertex lies around the cylinder: on strip line `i`, at a window coordinate (its
/// bits), or on the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SKey {
    Line(u32),
    Free(u64),
    Axis,
}

/// A point of the unrolled cylinder: `y` and copy `c` give its window coordinate
/// `s = y + c·L` (computed once, here), `x` and `rho` the rest.
#[derive(Debug, Clone, Copy)]
struct V {
    x: f64,
    y: f64,
    c: i64,
    rho: f64,
    s: f64,
    key: SKey,
}

impl V {
    fn new(p: Vec2, c: i64, rho: f64, l: f64) -> V {
        let s = p.y + c as f64 * l;
        V {
            x: p.x,
            y: p.y,
            c,
            rho,
            s,
            key: SKey::Free(s.to_bits()),
        }
    }

    /// Its window coordinate one copy back, where the seam's line n is line 0.
    fn prev_s(&self, l: f64) -> f64 {
        self.y + (self.c - 1) as f64 * l
    }
}

/// The strips: `n` of equal angle over the circumference `l`.
#[derive(Debug, Clone, Copy)]
struct Grid {
    l: f64,
    n: usize,
}

impl Grid {
    /// Strip line `i` (0..=n) in window coordinates; line n is line 0 one turn on.
    fn line(&self, i: usize) -> f64 {
        if i >= self.n {
            self.l
        } else {
            self.l * i as f64 / self.n as f64
        }
    }

    /// The strip lines strictly between `a` and `b`, ascending.
    fn between(&self, a: f64, b: f64) -> Vec<usize> {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let n = self.n as f64;
        let first = ((lo / self.l * n).floor() - 1.0).max(0.0);
        let last = ((hi / self.l * n).ceil() + 1.0).min(n);
        if first.is_nan() || last.is_nan() || first > last {
            return Vec::new();
        }
        (first as usize..=last as usize)
            .filter(|&i| {
                let s = self.line(i);
                lo < s && s < hi
            })
            .collect()
    }

    /// The strips a range of window coordinates overlaps.
    fn strips(&self, lo: f64, hi: f64) -> std::ops::Range<usize> {
        let n = self.n as f64;
        let a = ((lo / self.l * n).floor() - 1.0).clamp(0.0, n);
        let b = ((hi / self.l * n).ceil() + 1.0).clamp(0.0, n);
        a as usize..b as usize
    }
}

/// Where edge `p → q` crosses each strip line, in travel order: (t along the edge, the point).
/// The arithmetic depends on the two ends alone, in a fixed order, so both faces beside an
/// edge get the same points; a crossing of line n is computed as the copy before's crossing
/// of line 0, so the seam's two sides get the same points too.
fn crossings(p: &V, q: &V, g: &Grid) -> Vec<(f64, V)> {
    let mut out = Vec::new();
    for i in g.between(p.s, q.s) {
        let (ps, qs, b) = if i == g.n {
            (p.prev_s(g.l), q.prev_s(g.l), g.line(0))
        } else {
            (p.s, q.s, g.line(i))
        };
        // The ends in a fixed order.
        let forward = (ps, p.x, p.rho) <= (qs, q.x, q.rho);
        let (a, e, a_s, e_s) = if forward {
            (p, q, ps, qs)
        } else {
            (q, p, qs, ps)
        };
        let t = (b - a_s) / (e_s - a_s);
        let x = a.x + t * (e.x - a.x);
        let rho = a.rho + t * (e.rho - a.rho);
        let along = if forward { t } else { 1.0 - t };
        out.push((
            along,
            V {
                x,
                y: g.line(i),
                c: 0,
                rho,
                s: g.line(i),
                key: SKey::Line((i % g.n) as u32),
            },
        ));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The mesh under construction.
struct Out<'a> {
    cyl: &'a Cylinder,
    grid: Grid,
    phase: f64,
    verts: Vec<Vec3>,
    ids: BTreeMap<(u64, u64, SKey), u32>,
    tris: Vec<[u32; 3]>,
}

impl Out<'_> {
    fn id(&mut self, v: &V) -> u32 {
        let key = (v.x.to_bits(), v.rho.to_bits(), v.key);
        if let Some(&i) = self.ids.get(&key) {
            return i;
        }
        let s = match v.key {
            SKey::Line(i) => self.grid.line(i as usize),
            SKey::Free(_) => v.s,
            SKey::Axis => 0.0,
        };
        self.verts.push(self.cyl.point(v.x, s + self.phase, v.rho));
        let i = (self.verts.len() - 1) as u32;
        self.ids.insert(key, i);
        i
    }

    fn tri(&mut self, a: &V, b: &V, c: &V) {
        let t = [self.id(a), self.id(b), self.id(c)];
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            self.tris.push(t);
        }
    }

    /// Polygon `poly` (closed; `cuts[k]` the crossings of its edge k) clipped to strip `i` and
    /// fanned into triangles.
    fn strip_piece(&mut self, poly: &[V], cuts: &[Vec<(f64, V)>], i: usize) {
        let (lo, hi) = (self.grid.line(i), self.grid.line(i + 1));
        let mut piece: Vec<V> = Vec::new();
        for (k, v) in poly.iter().enumerate() {
            if lo < v.s && v.s < hi {
                piece.push(*v);
            }
            if let Some(c) = cuts.get(k) {
                // A crossing lies exactly on its strip line.
                piece.extend(c.iter().map(|(_, p)| *p).filter(|p| p.s == lo || p.s == hi));
            }
        }
        if let Some((first, rest)) = piece.split_first() {
            for w in rest.windows(2) {
                if let [b, c] = w {
                    self.tri(first, b, c);
                }
            }
        }
    }

    /// A triangle of the walls, split by the strips.
    fn wall_tri(&mut self, t: [V; 3]) {
        let lo = t.iter().map(|v| v.s).fold(f64::INFINITY, f64::min);
        let hi = t.iter().map(|v| v.s).fold(f64::NEG_INFINITY, f64::max);
        if hi < 0.0 || lo > self.grid.l {
            return;
        }
        let cuts: Vec<Vec<(f64, V)>> = (0..3)
            .map(|k| {
                let (a, b) = (&t[k], &t[(k + 1) % 3]);
                crossings(a, b, &self.grid)
            })
            .collect();
        for i in self.grid.strips(lo, hi) {
            self.strip_piece(&t, &cuts, i);
        }
    }
}

/// The part of `cyl` minus `removals`.
pub(super) fn part(cyl: &Cylinder, removals: &[Removal], at: &str) -> Result<Mesh, Error> {
    let l = cyl.circumference();
    let rw = cyl.radius;
    // Each removal's radii and walls.
    let mut built: Vec<(Vec<f64>, Vec<Wall>)> = Vec::with_capacity(removals.len());
    for r in removals {
        let fail = |e: String| {
            Error::new(
                code::UNSUPPORTED,
                format!("{}/geometry", r.at),
                format!("the wrapped removal: {e}"),
            )
        };
        let grow = Grow { r: r.tool_r, rw };
        let levels = grow.levels(rw, r.floor).map_err(fail)?;
        let (levels, walls) = chain::walls(&r.rings, grow, levels).map_err(fail)?;
        for w in &walls {
            for v in w.verts.iter().flatten() {
                if !(v.x > cyl.x0 && v.x < cyl.x1) {
                    return Err(fail(format!(
                        "its wall reaches x = {:.4}, at or past an end of the cylinder \
                         ({:.4} to {:.4}); the wrapped reference derives removals between the \
                         ends",
                        v.x, cyl.x0, cyl.x1
                    )));
                }
            }
        }
        built.push((levels, walls));
    }
    for (_, walls) in &mut built {
        for w in walls.iter_mut() {
            // In the first turn at the top (a boundary that runs around, by its first vertex),
            // so that the copies cover the window and the checks compare like with like.
            let top = w.verts.first();
            let y = if w.period == 0.0 {
                top.map_or(0.0, |v| v.iter().map(|p| p.y).fold(f64::INFINITY, f64::min))
            } else {
                top.and_then(|v| v.first()).map_or(0.0, |p| p.y)
            };
            let turns = (y / l).floor();
            if turns.is_finite() && turns != 0.0 {
                for v in w.verts.iter_mut().flatten() {
                    v.y -= turns * l;
                }
            }
        }
    }
    check(removals, &built, l)?;

    // The strips: r_w·θ²/2 ≤ SHARE.
    let theta = (2.0 * SHARE / rw).sqrt();
    let n = (2.0 * std::f64::consts::PI / theta).ceil().max(3.0);
    if n.is_nan() || n > MAX_SEGMENTS as f64 {
        return Err(Error::new(
            code::TOO_LARGE,
            at,
            "the wrapped part needs too many strips around the cylinder",
        ));
    }
    let grid = Grid { l, n: n as usize };
    // The seam's phase: no wall vertex near a strip line.
    let spacing = l / grid.n as f64;
    let mut best: Option<(f64, f64)> = None;
    for j in 0..16 {
        let phase = spacing * j as f64 / 16.0;
        let mut near = f64::INFINITY;
        for (_, walls) in &built {
            for v in walls.iter().flat_map(|w| w.verts.iter().flatten()) {
                let f = (v.y - phase) / spacing;
                near = near.min((f - f.round()).abs() * spacing);
            }
        }
        if best.is_none_or(|(_, b)| near > b) {
            best = Some((phase, near));
        }
    }
    let Some((phase, near)) = best else {
        return Err(Error::new(code::UNSUPPORTED, at, "no seam"));
    };
    if near.is_nan() || near <= POINT_EPS {
        return Err(Error::new(
            code::UNSUPPORTED,
            at,
            "the wrapped part's walls leave no place for the strips around the cylinder",
        ));
    }
    for (_, walls) in &mut built {
        for v in walls.iter_mut().flat_map(|w| w.verts.iter_mut().flatten()) {
            v.y -= phase;
        }
    }

    let mut out = Out {
        cyl,
        grid,
        phase,
        verts: Vec::new(),
        ids: BTreeMap::new(),
        tris: Vec::new(),
    };
    let fail = |e: String| Error::new(code::UNSUPPORTED, at, format!("the wrapped part: {e}"));

    // The surface: the window less every removal at the top.
    let tops: Vec<Vec<Vec<V>>> = built
        .iter()
        .map(|(levels, walls)| rings_at(walls, 0, levels.first().copied().unwrap_or(rw), l))
        .collect();
    let all_tops: Vec<Vec<V>> = tops.iter().flatten().cloned().collect();
    let tops_ref = &tops;
    faces(&mut out, &all_tops, rw, &|p| {
        !tops_ref.iter().any(|rings| contains(rings, p))
    })
    .map_err(fail)?;
    // The floors.
    for (levels, walls) in &built {
        let j = levels.len().saturating_sub(1);
        let rho = levels.get(j).copied().unwrap_or(rw);
        let rings = rings_at(walls, j, rho, l);
        faces(&mut out, &rings, rho, &|p| contains(&rings, p)).map_err(fail)?;
    }
    // The walls.
    for (levels, walls) in &built {
        for w in walls {
            for j in 0..levels.len().saturating_sub(1) {
                let (Some(&r0), Some(&r1)) = (levels.get(j), levels.get(j + 1)) else {
                    continue;
                };
                let (Some(v0), Some(v1)) = (w.verts.get(j), w.verts.get(j + 1)) else {
                    continue;
                };
                let m = v0.len();
                // f64::signum(0.0) is 1: a closed ring's first line starts in its own copy.
                let sgn = if w.period == 0.0 {
                    0
                } else {
                    w.period.signum() as i64
                };
                for c in copies(w.period) {
                    for i in 0..m {
                        // Line i runs from the vertex before (the last one, one turn back, for
                        // the first line of a boundary that runs around) to vertex i.
                        let (sj, sc) = if i == 0 { (m - 1, c - sgn) } else { (i - 1, c) };
                        let get = |v: &[Vec2], k: usize| v.get(k).copied().unwrap_or_default();
                        let a0 = V::new(get(v0, sj), sc, r0, l);
                        let b0 = V::new(get(v0, i), c, r0, l);
                        let a1 = V::new(get(v1, sj), sc, r1, l);
                        let b1 = V::new(get(v1, i), c, r1, l);
                        out.wall_tri([a0, b0, b1]);
                        out.wall_tri([a0, b1, a1]);
                    }
                }
            }
        }
    }
    // The end discs.
    for (x, outward) in [(cyl.x0, -1.0), (cyl.x1, 1.0)] {
        let centre = V {
            x,
            y: 0.0,
            c: 0,
            rho: 0.0,
            s: 0.0,
            key: SKey::Axis,
        };
        for i in 0..grid.n {
            let p = |k: usize| V {
                x,
                y: grid.line(k),
                c: 0,
                rho: rw,
                s: grid.line(k),
                key: SKey::Line((k % grid.n) as u32),
            };
            let (a, b) = (p(i), p(i + 1));
            // Facing out along the axis: the turn from a to b is +s, so seen from +u it runs
            // clockwise.
            if outward > 0.0 {
                out.tri(&centre, &b, &a);
            } else {
                out.tri(&centre, &a, &b);
            }
        }
    }
    let Out { verts, tris, .. } = out;
    closed_mesh(verts, tris).map_err(|e| Error::new(code::UNSUPPORTED, at, e))
}

/// The copies of a ring one circumference apart that cover the window.
fn copies(period: f64) -> Vec<i64> {
    if period == 0.0 {
        vec![-1, 0, 1]
    } else {
        vec![-2, -1, 0, 1, 2]
    }
}

/// The rings of `walls` at level `j` (radius `rho`), every copy, as closed point lists in
/// window coordinates (a boundary that runs around is one long polyline over its copies).
fn rings_at(walls: &[Wall], j: usize, rho: f64, l: f64) -> Vec<Vec<V>> {
    let mut out = Vec::new();
    for w in walls {
        let v = w.at(j);
        if w.period == 0.0 {
            for c in copies(0.0) {
                out.push(v.iter().map(|p| V::new(*p, c, rho, l)).collect());
            }
        } else {
            // In travel order: copy c of the boundary lies c periods on.
            let sgn = w.period.signum() as i64;
            let mut line = Vec::new();
            for c in copies(w.period) {
                line.extend(v.iter().map(|p| V::new(*p, c * sgn, rho, l)));
            }
            out.push(line);
        }
    }
    out
}

/// Whether window point `p` lies in the removal bounded by `rings` (even-odd crossings of the
/// ray towards +x; an open polyline of a boundary that runs around counts by its segments).
fn contains(rings: &[Vec<V>], p: Vec2) -> bool {
    let mut odd = false;
    for r in rings {
        let n = r.len();
        let closed = r.first().zip(r.last()).is_some_and(|(a, b)| a.c == b.c);
        let segs = if closed { n } else { n.saturating_sub(1) };
        for i in 0..segs {
            let (Some(a), Some(b)) = (r.get(i), r.get((i + 1) % n)) else {
                continue;
            };
            if (a.s > p.y) != (b.s > p.y) {
                let x = a.x + (p.y - a.s) / (b.s - a.s) * (b.x - a.x);
                if x > p.x {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// The faces at radius `rho` inside the window where `keep` holds of a point inside them: the
/// window split by the strips and by `rings` (pre-split at the strip lines), triangulated.
fn faces(
    out: &mut Out,
    rings: &[Vec<V>],
    rho: f64,
    keep: &dyn Fn(Vec2) -> bool,
) -> Result<(), String> {
    let g = out.grid;
    let (x0, x1) = (out.cyl.x0, out.cyl.x1);
    let mut input: Vec<Vec<Vec2>> = Vec::new();
    let mut keys: BTreeMap<(u64, u64), SKey> = BTreeMap::new();
    let mut on_line: Vec<Vec<f64>> = vec![Vec::new(); g.n + 1];
    let push = |v: &V, ring: &mut Vec<Vec2>, keys: &mut BTreeMap<(u64, u64), SKey>| {
        keys.insert((v.x.to_bits(), v.s.to_bits()), v.key);
        ring.push(Vec2::new(v.x, v.s));
    };
    for (idx, r) in rings.iter().enumerate() {
        let lo = r.iter().map(|v| v.s).fold(f64::INFINITY, f64::min);
        let hi = r.iter().map(|v| v.s).fold(f64::NEG_INFINITY, f64::max);
        if hi < 0.0 || lo > g.l {
            continue;
        }
        let n = r.len();
        let closed = r.first().zip(r.last()).is_some_and(|(a, b)| a.c == b.c);
        let segs = if closed { n } else { n.saturating_sub(1) };
        let mut ring = Vec::with_capacity(n);
        for i in 0..n {
            let Some(a) = r.get(i) else { continue };
            push(a, &mut ring, &mut keys);
            if i < segs
                && let Some(b) = r.get((i + 1) % n)
            {
                for (_, p) in crossings(a, b, &g) {
                    let li = if p.s == g.l { g.n } else { line_of(&g, p.s) };
                    if let Some(list) = on_line.get_mut(li) {
                        list.push(p.x);
                    }
                    push(&p, &mut ring, &mut keys);
                }
            }
        }
        if !closed {
            // Close it outside the window: past its ends in s, then beyond the stock's start.
            let (Some(first), Some(last)) = (ring.first().copied(), ring.last().copied()) else {
                continue;
            };
            let far = x0 - 1.0 - idx as f64;
            ring.push(Vec2::new(far, last.y));
            ring.push(Vec2::new(far, first.y));
        }
        input.push(ring);
    }
    for i in 0..g.n {
        let (a, b) = (g.line(i), g.line(i + 1));
        let side = |li: usize| -> Vec<f64> {
            let mut xs = on_line.get(li).cloned().unwrap_or_default();
            // Line 0 and line n are one line: either's points lie on both.
            if li == 0 || li == g.n {
                xs.extend(
                    on_line
                        .get(if li == 0 { g.n } else { 0 })
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            xs.sort_by(f64::total_cmp);
            xs.dedup();
            xs
        };
        let mut rect = vec![Vec2::new(x0, a)];
        for x in side(i) {
            rect.push(Vec2::new(x, a));
        }
        rect.push(Vec2::new(x1, a));
        rect.push(Vec2::new(x1, b));
        for x in side(i + 1).into_iter().rev() {
            rect.push(Vec2::new(x, b));
        }
        rect.push(Vec2::new(x0, b));
        for p in &rect {
            keys.entry((p.x.to_bits(), p.y.to_bits()))
                .or_insert(SKey::Line((line_of(&g, p.y) % g.n) as u32));
        }
        input.push(rect);
    }
    let arr = arrange(&input, MAX_SEGMENTS).map_err(|e| format!("splitting the surface: {e}"))?;
    let pts = &arr.vertices;
    let key_of = |p: Vec2| -> SKey {
        if let Some(k) = keys.get(&(p.x.to_bits(), p.y.to_bits())) {
            return *k;
        }
        let li = line_of(&g, p.y);
        if g.line(li) == p.y {
            SKey::Line((li % g.n) as u32)
        } else {
            SKey::Free(p.y.to_bits())
        }
    };
    for f in &arr.faces {
        let t = triangulate(pts, &f.outer, &f.holes)
            .map_err(|e| format!("triangulating the surface: {e}"))?;
        let corner = |i: u32| pts.get(i as usize).copied().unwrap_or_default();
        let area = |t: &[u32; 3]| {
            let [a, b, c] = t.map(corner);
            (b - a).cross(c - a)
        };
        let Some(big) = t.iter().max_by(|a, b| area(a).total_cmp(&area(b))) else {
            continue;
        };
        let [a, b, c] = big.map(corner);
        let mid = (a + b + c) * (1.0 / 3.0);
        if !(mid.x > x0 && mid.x < x1 && mid.y > 0.0 && mid.y < g.l) || !keep(mid) {
            continue;
        }
        for tri in &t {
            let v = tri.map(|i| {
                let p = corner(i);
                V {
                    x: p.x,
                    y: p.y,
                    c: 0,
                    rho,
                    s: p.y,
                    key: key_of(p),
                }
            });
            out.tri(&v[0], &v[1], &v[2]);
        }
    }
    Ok(())
}

/// The strip line nearest window coordinate `s`.
fn line_of(g: &Grid, s: f64) -> usize {
    ((s / g.l * g.n as f64).round().max(0.0) as usize).min(g.n)
}

/// The checks before meshing: each removal's rings simple and apart at every radius (copies one
/// circumference apart included, so a region that overlaps itself across the seam is caught),
/// and the removals apart from one another.
fn check(removals: &[Removal], built: &[(Vec<f64>, Vec<Wall>)], l: f64) -> Result<(), Error> {
    for (r, (levels, walls)) in removals.iter().zip(built) {
        for j in 0..levels.len() {
            let rings = rings_at(walls, j, 0.0, l);
            let big = |e: String| Error::new(code::TOO_LARGE, format!("{}/geometry", r.at), e);
            if let Some(p) = crossing(&rings).map_err(big)? {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    format!("{}/geometry", r.at),
                    format!(
                        "the wrapped removal's walls cross or touch near ({:.4}, {:.4}) at \
                         {:.4} mm from the axis (a region that overlaps itself around the \
                         cylinder, or walls that meet below the surface)",
                        p.x,
                        p.y,
                        levels.get(j).copied().unwrap_or(0.0)
                    ),
                ));
            }
        }
    }
    // Two removals: compare them where both reach deepest together, where both are widest.
    for (i, (ri, (li, wi))) in removals.iter().zip(built).enumerate() {
        for (rj, (lj, wj)) in removals.iter().zip(built).skip(i + 1) {
            let rho = ri.floor.max(rj.floor);
            let a = interpolated(li, wi, rho, l);
            let b = interpolated(lj, wj, rho, l);
            let both: Vec<Vec<V>> = a.iter().chain(&b).cloned().collect();
            let inside = |x: &[Vec<V>], y: &[Vec<V>]| {
                x.iter().any(|r| {
                    r.iter()
                        .find(|v| v.c == 0)
                        .is_some_and(|v| contains(y, Vec2::new(v.x, v.s)))
                })
            };
            let met = crossing(&both)
                .map_err(|e| Error::new(code::TOO_LARGE, format!("{}/geometry", rj.at), e))?;
            if met.is_some() || inside(&a, &b) || inside(&b, &a) {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    format!("{}/geometry", rj.at),
                    format!(
                        "it overlaps the removal of {}; the wrapped reference derives \
                         removals that lie apart",
                        ri.at
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// The rings of `walls` at radius `rho` (between two of its `levels`, the facets' mid-line).
fn interpolated(levels: &[f64], walls: &[Wall], rho: f64, l: f64) -> Vec<Vec<V>> {
    let j = levels
        .iter()
        .position(|&r| r <= rho)
        .unwrap_or(levels.len().saturating_sub(1));
    let (r1, r0) = (
        levels.get(j).copied().unwrap_or(rho),
        levels.get(j.saturating_sub(1)).copied().unwrap_or(rho),
    );
    let t = if r0 > r1 { (r0 - rho) / (r0 - r1) } else { 1.0 };
    let mixed: Vec<Wall> = walls
        .iter()
        .map(|w| {
            let a = w.at(j.saturating_sub(1));
            let b = w.at(j);
            Wall {
                verts: vec![a.iter().zip(b).map(|(p, q)| *p + (*q - *p) * t).collect()],
                period: w.period,
            }
        })
        .collect();
    rings_at(&mixed, 0, rho, l)
}

/// A point where two segments of `rings` (closed, or open polylines) cross or touch, other than
/// where consecutive segments of one ring meet.
fn crossing(rings: &[Vec<V>]) -> Result<Option<Vec2>, String> {
    struct S {
        a: Vec2,
        b: Vec2,
        ring: usize,
        idx: usize,
        count: usize,
        closed: bool,
    }
    let mut segs = Vec::new();
    for (ri, r) in rings.iter().enumerate() {
        let n = r.len();
        let closed = r.first().zip(r.last()).is_some_and(|(a, b)| a.c == b.c);
        let count = if closed { n } else { n.saturating_sub(1) };
        for i in 0..count {
            let (Some(a), Some(b)) = (r.get(i), r.get((i + 1) % n)) else {
                continue;
            };
            segs.push(S {
                a: Vec2::new(a.x, a.s),
                b: Vec2::new(b.x, b.s),
                ring: ri,
                idx: i,
                count,
                closed,
            });
        }
    }
    segs.sort_by(|p, q| p.a.y.min(p.b.y).total_cmp(&q.a.y.min(q.b.y)));
    let adjacent = |p: &S, q: &S| {
        p.ring == q.ring
            && (p.idx.abs_diff(q.idx) == 1 || (p.closed && p.idx.abs_diff(q.idx) + 1 == p.count))
    };
    let orient = |a: Vec2, b: Vec2, c: Vec2| (b - a).cross(c - a);
    let on = |a: Vec2, b: Vec2, p: Vec2| {
        p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
    };
    let meet = |p: &S, q: &S| -> bool {
        let (d1, d2) = (orient(q.a, q.b, p.a), orient(q.a, q.b, p.b));
        let (d3, d4) = (orient(p.a, p.b, q.a), orient(p.a, p.b, q.b));
        if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
            && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
        {
            return true;
        }
        (d1 == 0.0 && on(q.a, q.b, p.a))
            || (d2 == 0.0 && on(q.a, q.b, p.b))
            || (d3 == 0.0 && on(p.a, p.b, q.a))
            || (d4 == 0.0 && on(p.a, p.b, q.b))
    };
    let mut work = 0usize;
    for (i, p) in segs.iter().enumerate() {
        let top = p.a.y.max(p.b.y);
        for q in segs.iter().skip(i + 1) {
            if q.a.y.min(q.b.y) > top {
                break;
            }
            work += 1;
            if work > MAX_SEGMENTS {
                return Err(format!(
                    "checking its walls takes more than {MAX_SEGMENTS} segment pairs"
                ));
            }
            if p.a.x.max(p.b.x) < q.a.x.min(q.b.x) || q.a.x.max(q.b.x) < p.a.x.min(p.b.x) {
                continue;
            }
            if adjacent(p, q) {
                continue;
            }
            if meet(p, q) {
                return Ok(Some(p.a));
            }
        }
    }
    Ok(None)
}
