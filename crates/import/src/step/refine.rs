//! A face's triangulation in its parameter domain: the constrained Delaunay triangulation of
//! the boundary samples (every sample a vertex, every boundary segment an edge), refined until
//! every triangle lies within the tolerance of the surface, by splitting interior edges at
//! their midpoints (or a triangle at its centroid where its longest edge is on the boundary)
//! and flipping again. The boundary edges are never split or flipped: they are the samples the
//! neighbouring face shares.
//!
//! The error of a triangle is bounded by the second derivatives of the surface over the
//! triangle's parameter box: for linear interpolation over a triangle,
//! `|S(x) - L(x)| <= 1/2 Σ λ_i |H(x_i - x, x_i - x)|`, and with `|Suu| <= A`, `|Svv| <= B`,
//! `|Suv| <= C` and the triangle's extents `Δu`, `Δv` that is at most
//! `(A Δu² + 2 C Δu Δv + B Δv²) / 8` (each `Σ λ_i (x_i - x)²` is a variance of values in an
//! interval, at most a quarter of its square; the cross term by Cauchy–Schwarz).
//!
//! Source: the incremental Delaunay triangulation with Lawson's edge flips (C. L. Lawson,
//! "Software for C1 surface interpolation", 1977; point location by walking, L. J. Guibas and
//! J. Stolfi, ACM TOG 4(2), 1985); constraints inserted by flipping the edges they cross,
//! S. W. Sloan, "A fast algorithm for generating constrained Delaunay triangulations"
//! (Computers & Structures 47(3), 1993), §3; inside and outside told apart by the parity of the
//! constrained edges crossed (Jordan curve theorem); refinement by longest-edge bisection,
//! M.-C. Rivara, "Algorithms for refining triangular grids suitable for adaptive and multigrid
//! techniques" (IJNME 20, 1984); the interpolation error bound from P. G. Ciarlet, "The Finite
//! Element Method for Elliptic Problems" (1978), §3.1 (Taylor expansion about the vertices).
//! Orientation signs are exact (`predicates`).

use super::StepError;
use super::predicates::orient;
use super::work::Work;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use std::collections::BTreeSet;
use std::collections::VecDeque;

const NONE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy)]
struct Tri {
    /// Counter-clockwise vertices.
    v: [u32; 3],
    /// `n[i]`: the triangle across the edge opposite `v[i]`, `NONE` on the boundary.
    n: [u32; 3],
}

/// The error bound of a triangle: the surface's second-derivative bounds over a parameter box.
pub(super) trait Bound {
    /// `[A, B, C]` bounding `|Suu|`, `|Svv|`, `|Suv|` over `[u0, u1] × [v0, v1]`.
    fn hessian(&self, u: (f64, f64), v: (f64, f64)) -> [f64; 3];
    /// The surface's point at the parameters.
    fn point(&self, uv: Vec2) -> Vec3;
}

/// The error bound `(A du² + 2 C |du dv| + B dv²) / 8` of a segment or box of extents `du, dv`.
pub(super) fn error(h: [f64; 3], du: f64, dv: f64) -> f64 {
    let [a, b, c] = h;
    (a * du * du + 2.0 * c * (du * dv).abs() + b * dv * dv) / 8.0
}

pub(super) struct Mesh2 {
    /// Parameters (u, v) of the vertices.
    pub uv: Vec<Vec2>,
    /// The scale of u and v that makes the domain roughly isometric to the surface; the
    /// geometric predicates work in scaled coordinates.
    scale: Vec2,
    tris: Vec<Tri>,
    /// A triangle at each vertex.
    vt: Vec<u32>,
    /// Constrained edges (lower index first) while the triangulation is built.
    fixed: BTreeSet<(u32, u32)>,
}

/// Whether `d` lies inside the circle through the counter-clockwise `a, b, c`, by more than
/// rounding.
fn in_circle(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (ad, bd, cd) = (a - d, b - d, c - d);
    let det = ad.dot(ad) * bd.cross(cd) - bd.dot(bd) * ad.cross(cd) + cd.dot(cd) * ad.cross(bd);
    let s = ad.length().max(bd.length()).max(cd.length());
    det > 1e-10 * s * s * s * s
}

/// The entry `k` (mod 3) of a triangle's vertices or neighbours.
fn at(v: &[u32; 3], k: usize) -> u32 {
    v.get(k % 3).copied().unwrap_or(NONE)
}

/// A face that cannot be meshed; the caller names the face.
fn fail(message: &str) -> StepError {
    fail_owned(message.to_string())
}

fn fail_owned(message: String) -> StepError {
    StepError::Tessellation { face: 0, message }
}

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// What a constraint from `a` towards `b` meets first.
enum Path {
    /// It runs through this vertex: the constraint is two, before and after it.
    Through(u32),
    /// It crosses these edges, in order.
    Crosses(Vec<(u32, u32)>),
}

impl Mesh2 {
    /// The constrained Delaunay triangulation of the polygon `outer` with `holes` (indices
    /// into `uv`, in any orientation): every point is a vertex, every ring segment an edge, and
    /// only the triangles inside (an odd number of rings away from the outside) are kept.
    pub(super) fn new(
        uv: Vec<Vec2>,
        scale: Vec2,
        outer: &[u32],
        holes: &[Vec<u32>],
        work: &mut Work,
    ) -> Result<Mesh2, StepError> {
        let n = uv.len();
        if n < 3 || n >= (u32::MAX - 4) as usize {
            return Err(fail("its boundary has too few or too many points"));
        }
        let rings: Vec<&[u32]> = std::iter::once(outer)
            .chain(holes.iter().map(Vec::as_slice))
            .collect();
        if rings
            .iter()
            .flat_map(|r| r.iter())
            .any(|&i| i as usize >= n)
            || uv.iter().any(|p| !p.is_finite())
        {
            return Err(fail("its parameter-domain polygon is malformed"));
        }
        let mut mesh = Mesh2 {
            uv,
            scale,
            tris: Vec::new(),
            vt: Vec::new(),
            fixed: BTreeSet::new(),
        };
        // A triangle around everything.
        let (mut lo, mut hi) = (
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for i in 0..n as u32 {
            let p = mesh.p(i);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let c = (lo + hi) * 0.5;
        let d = (hi - lo).x.max((hi - lo).y).max(1e-9);
        for q in [
            Vec2::new(c.x - 10.0 * d, c.y - 10.0 * d),
            Vec2::new(c.x + 10.0 * d, c.y - 10.0 * d),
            Vec2::new(c.x, c.y + 10.0 * d),
        ] {
            mesh.uv.push(Vec2::new(q.x / scale.x, q.y / scale.y));
        }
        let s = n as u32;
        mesh.vt = vec![NONE; n + 3];
        mesh.push(Tri {
            v: [s, s + 1, s + 2],
            n: [NONE; 3],
        });
        let mut last = 0u32;
        for i in 0..n as u32 {
            last = mesh.insert(i, last, work)?;
        }
        for ring in &rings {
            let m = ring.len();
            for k in 0..m {
                let (Some(&a), Some(&b)) = (ring.get(k), ring.get((k + 1) % m)) else {
                    continue;
                };
                mesh.constrain(a, b, work)?;
            }
        }
        mesh.keep_inside(s)?;
        work.charge(mesh.tris.len() as u64)?;
        mesh.uv.truncate(n);
        mesh.vt.truncate(n);
        mesh.fixed.clear();
        let mut used = vec![false; n];
        for t in &mesh.tris {
            for &v in &t.v {
                match used.get_mut(v as usize) {
                    Some(u) => *u = true,
                    None => return Err(fail("its triangulation reaches outside its domain")),
                }
            }
        }
        if used.iter().any(|u| !u) {
            return Err(fail("a point of its boundary is not in its triangulation"));
        }
        Ok(mesh)
    }

    fn p(&self, i: u32) -> Vec2 {
        self.uv
            .get(i as usize)
            .map(|p| Vec2::new(p.x * self.scale.x, p.y * self.scale.y))
            .unwrap_or_default()
    }

    fn tri(&self, t: u32) -> Option<Tri> {
        self.tris.get(t as usize).copied()
    }

    fn mark(&mut self, t: u32, tri: &Tri) {
        for &v in &tri.v {
            if let Some(slot) = self.vt.get_mut(v as usize) {
                *slot = t;
            } else if v as usize == self.vt.len() {
                self.vt.push(t);
            }
        }
    }

    fn put(&mut self, t: u32, tri: Tri) {
        self.mark(t, &tri);
        if let Some(slot) = self.tris.get_mut(t as usize) {
            *slot = tri;
        }
    }

    fn push(&mut self, tri: Tri) -> u32 {
        let t = self.tris.len() as u32;
        self.mark(t, &tri);
        self.tris.push(tri);
        t
    }

    /// Points the neighbour `t`'s slot that referred to `old` at `new`.
    fn repoint(&mut self, t: u32, old: u32, new: u32) {
        if let Some(tri) = self.tris.get_mut(t as usize) {
            for s in tri.n.iter_mut() {
                if *s == old {
                    *s = new;
                }
            }
        }
    }

    /// The slot of `s` that refers to `t`.
    fn back(&self, s: u32, t: u32) -> Option<usize> {
        self.tri(s)?.n.iter().position(|&x| x == t)
    }

    /// Flips the edge opposite `v[i]` of `t` when both new triangles are counter-clockwise,
    /// the edge is not constrained, and (with `delaunay`) the neighbour's apex lies in `t`'s
    /// circumcircle; returns the two triangles, whose shared edge is the new one (`v[0]` to
    /// `v[2]` of the first).
    fn flip(&mut self, t: u32, i: usize, delaunay: bool) -> Option<(u32, u32)> {
        let tt = self.tri(t)?;
        let s = *tt.n.get(i)?;
        if s == NONE {
            return None;
        }
        let j = self.back(s, t)?;
        let ss = self.tri(s)?;
        let a = *tt.v.get(i)?;
        let p = *tt.v.get((i + 1) % 3)?;
        let q = *tt.v.get((i + 2) % 3)?;
        let b = *ss.v.get(j)?;
        if self.fixed.contains(&key(p, q)) {
            return None;
        }
        let (pa, pp, pq, pb) = (self.p(a), self.p(p), self.p(q), self.p(b));
        if delaunay && !in_circle(pa, pp, pq, pb) {
            return None;
        }
        let (o1, o2) = (orient(pa, pp, pb), orient(pb, pq, pa));
        if !(o1 > 0.0 && o2 > 0.0) {
            return None;
        }
        // A Delaunay flip never makes a sliver: where rounding puts a split point a hair off
        // its edge, the sliver's huge circumcircle would otherwise undo the split.
        if delaunay {
            let d = (pb - pa).dot(pb - pa).max((pq - pp).dot(pq - pp));
            if o1.min(o2) <= 1e-9 * d {
                return None;
            }
        }
        let t_ap = *tt.n.get((i + 2) % 3)?; // across (a, p)
        let t_qa = *tt.n.get((i + 1) % 3)?; // across (q, a)
        let s_pb = *ss.n.get((j + 1) % 3)?; // across (p, b)
        let s_bq = *ss.n.get((j + 2) % 3)?; // across (b, q)
        self.put(
            t,
            Tri {
                v: [a, p, b],
                n: [s_pb, s, t_ap],
            },
        );
        self.put(
            s,
            Tri {
                v: [b, q, a],
                n: [t_qa, t, s_bq],
            },
        );
        if s_pb != NONE {
            self.repoint(s_pb, s, t);
        }
        if t_qa != NONE {
            self.repoint(t_qa, t, s);
        }
        Some((t, s))
    }

    /// Lawson flips from the given edges until every interior edge is locally Delaunay.
    fn legalize(&mut self, mut stack: Vec<(u32, usize)>, work: &mut Work) -> Result<(), StepError> {
        while let Some((t, i)) = stack.pop() {
            work.charge(1)?;
            if let Some((t, s)) = self.flip(t, i, true) {
                // The four outer edges of the new pair.
                stack.extend([(t, 0), (t, 2), (s, 0), (s, 2)]);
            }
        }
        Ok(())
    }

    /// Splits the interior edge opposite `v[i]` of `t` at the vertex `m`, which lies on it.
    fn split_edge_with(
        &mut self,
        t: u32,
        i: usize,
        m: u32,
        work: &mut Work,
    ) -> Result<bool, StepError> {
        let Some(tt) = self.tri(t) else {
            return Ok(false);
        };
        let Some(&s) = tt.n.get(i) else {
            return Ok(false);
        };
        let Some(j) = (s != NONE).then(|| self.back(s, t)).flatten() else {
            return Ok(false);
        };
        let Some(ss) = self.tri(s) else {
            return Ok(false);
        };
        let ix = |k: usize, v: &[u32; 3]| v.get(k % 3).copied().unwrap_or(0);
        let (a, p, q) = (ix(i, &tt.v), ix(i + 1, &tt.v), ix(i + 2, &tt.v));
        let b = ix(j, &ss.v);
        let (t_ap, t_qa) = (ix(i + 2, &tt.n), ix(i + 1, &tt.n));
        let (s_pb, s_bq) = (ix(j + 1, &ss.n), ix(j + 2, &ss.n));
        let t2 = self.tris.len() as u32;
        let s2 = t2 + 1;
        self.put(
            t,
            Tri {
                v: [a, p, m],
                n: [s2, t2, t_ap],
            },
        );
        self.push(Tri {
            v: [a, m, q],
            n: [s, t_qa, t],
        });
        self.put(
            s,
            Tri {
                v: [b, q, m],
                n: [t2, s2, s_bq],
            },
        );
        self.push(Tri {
            v: [b, m, p],
            n: [t, s_pb, s],
        });
        if t_qa != NONE {
            self.repoint(t_qa, t, t2);
        }
        if s_pb != NONE {
            self.repoint(s_pb, s, s2);
        }
        self.legalize(vec![(t, 2), (t2, 1), (s, 2), (s2, 1)], work)?;
        Ok(true)
    }

    /// Splits `t` at the vertex `m`, which lies inside it.
    fn split_with(&mut self, t: u32, m: u32, work: &mut Work) -> Result<bool, StepError> {
        let Some(tt) = self.tri(t) else {
            return Ok(false);
        };
        let [a, b, c] = tt.v;
        let [na, nb, nc] = tt.n; // across (b, c), (c, a), (a, b)
        let t2 = self.tris.len() as u32;
        let t3 = t2 + 1;
        self.put(
            t,
            Tri {
                v: [m, a, b],
                n: [nc, t2, t3],
            },
        );
        self.push(Tri {
            v: [m, b, c],
            n: [na, t3, t],
        });
        self.push(Tri {
            v: [m, c, a],
            n: [nb, t, t2],
        });
        if na != NONE {
            self.repoint(na, t, t2);
        }
        if nb != NONE {
            self.repoint(nb, t, t3);
        }
        self.legalize(vec![(t, 0), (t2, 0), (t3, 0)], work)?;
        Ok(true)
    }

    /// Whether the vertices, scaled, turn counter-clockwise (exactly).
    fn ccw(&self, a: Vec2, b: u32, c: u32) -> bool {
        orient(a, self.p(b), self.p(c)) > 0.0
    }

    fn scaled(&self, p: Vec2) -> Vec2 {
        Vec2::new(p.x * self.scale.x, p.y * self.scale.y)
    }

    /// Splits the interior edge opposite `v[i]` of `t` near its midpoint (a new vertex): at
    /// the midpoint, or, where rounding puts the midpoint off the quadrilateral of the two
    /// triangles (a sliver), moved towards the quadrilateral's centre until all four new
    /// triangles turn counter-clockwise. `false` when no such point is found.
    fn split_edge(&mut self, t: u32, i: usize, work: &mut Work) -> Result<bool, StepError> {
        let Some(tt) = self.tri(t) else {
            return Ok(false);
        };
        let s = at(&tt.n, i);
        let Some(ss) = self.tri(s) else {
            return Ok(false);
        };
        let Some(j) = self.back(s, t) else {
            return Ok(false);
        };
        let (a, p, q, b) = (
            at(&tt.v, i),
            at(&tt.v, i + 1),
            at(&tt.v, i + 2),
            at(&ss.v, j),
        );
        let get = |k: u32| self.uv.get(k as usize).copied();
        let (Some(ua), Some(up), Some(uq), Some(ub)) = (get(a), get(p), get(q), get(b)) else {
            return Ok(false);
        };
        let mid = (up + uq) * 0.5;
        let centre = (ua + up + uq + ub) * 0.25;
        for f in [0.0, 1e-6, 1e-3, 0.1, 0.5] {
            let m = mid + (centre - mid) * f;
            let pm = self.scaled(m);
            // (a, p, m), (a, m, q), (b, q, m), (b, m, p).
            let ok = orient(self.p(a), self.p(p), pm) > 0.0
                && self.ccw(pm, q, a)
                && orient(self.p(b), self.p(q), pm) > 0.0
                && self.ccw(pm, p, b);
            if ok {
                let k = self.uv.len() as u32;
                self.uv.push(m);
                return self.split_edge_with(t, i, k, work);
            }
        }
        Ok(false)
    }

    /// Splits `t` at its centroid (a new vertex); `false` where rounding puts the centroid of
    /// a sliver on or off its boundary.
    fn split_centroid(&mut self, t: u32, work: &mut Work) -> Result<bool, StepError> {
        let Some(tt) = self.tri(t) else {
            return Ok(false);
        };
        let pts: Option<Vec<Vec2>> =
            tt.v.iter()
                .map(|&v| self.uv.get(v as usize).copied())
                .collect();
        let Some([a, b, c]) = pts.and_then(|p| <[Vec2; 3]>::try_from(p).ok()) else {
            return Ok(false);
        };
        let m = (a + b + c) * (1.0 / 3.0);
        let pm = self.scaled(m);
        let [va, vb, vc] = tt.v;
        if !(self.ccw(pm, va, vb) && self.ccw(pm, vb, vc) && self.ccw(pm, vc, va)) {
            return Ok(false);
        }
        let k = self.uv.len() as u32;
        self.uv.push(m);
        self.split_with(t, k, work)
    }

    /// The triangle that holds the point `p` (scaled), walking from `start`; a scan of all
    /// triangles if the walk does not arrive.
    fn locate(&self, p: Vec2, start: u32, work: &mut Work) -> Result<u32, StepError> {
        let mut t = if (start as usize) < self.tris.len() {
            start
        } else {
            0
        };
        let cap = 4 * self.tris.len() + 64;
        for step in 0..cap {
            work.charge(1)?;
            let Some(tt) = self.tri(t) else { break };
            let mut next = None;
            for k in 0..3 {
                let i = (k + step) % 3;
                let a = self.p(*tt.v.get((i + 1) % 3).unwrap_or(&0));
                let b = self.p(*tt.v.get((i + 2) % 3).unwrap_or(&0));
                if orient(a, b, p) < 0.0 {
                    next = tt.n.get(i).copied();
                    break;
                }
            }
            match next {
                None => return Ok(t),
                Some(NONE) => break,
                Some(s) => t = s,
            }
        }
        work.charge(self.tris.len() as u64)?;
        (0..self.tris.len() as u32)
            .find(|&t| {
                self.tri(t).is_some_and(|tt| {
                    let [a, b, c] = tt.v.map(|v| self.p(v));
                    orient(a, b, p) >= 0.0 && orient(b, c, p) >= 0.0 && orient(c, a, p) >= 0.0
                })
            })
            .ok_or(StepError::Malformed {
                id: None,
                message: "a point lies outside its triangulation".into(),
            })
    }

    /// Inserts the vertex `i` (its point already in `uv`); returns a triangle at it.
    fn insert(&mut self, i: u32, near: u32, work: &mut Work) -> Result<u32, StepError> {
        let p = self.p(i);
        let t = self.locate(p, near, work)?;
        let tt = self
            .tri(t)
            .ok_or_else(|| fail("its triangulation is inconsistent"))?;
        let o: Vec<f64> = (0..3)
            .map(|k| orient(self.p(at(&tt.v, k + 1)), self.p(at(&tt.v, k + 2)), p))
            .collect();
        let zeros: Vec<usize> = (0..3).filter(|&k| o.get(k) == Some(&0.0)).collect();
        let done = match zeros.as_slice() {
            [] => self.split_with(t, i, work)?,
            [k] => self.split_edge_with(t, *k, i, work)?,
            _ => {
                return Err(fail(
                    "two points of its boundary coincide in its parameter domain",
                ));
            }
        };
        if !done {
            return Err(fail("its triangulation is inconsistent"));
        }
        Ok(self.vt.get(i as usize).copied().unwrap_or(0))
    }

    /// The triangles round the vertex `a`, each with `a`'s slot in it.
    fn around(&self, a: u32) -> Vec<(u32, usize)> {
        let mut out = Vec::new();
        let Some(&t0) = self.vt.get(a as usize) else {
            return out;
        };
        let slot = |t: u32| self.tri(t).and_then(|tt| tt.v.iter().position(|&v| v == a));
        let cap = self.tris.len() + 1;
        // Counter-clockwise from t0, then clockwise if a boundary stops the turn.
        let mut t = t0;
        let mut closed = false;
        for _ in 0..cap {
            let Some(i) = slot(t) else { break };
            out.push((t, i));
            let next = self
                .tri(t)
                .and_then(|tt| tt.n.get((i + 1) % 3).copied())
                .unwrap_or(NONE);
            if next == NONE {
                break;
            }
            if next == t0 {
                closed = true;
                break;
            }
            t = next;
        }
        if !closed {
            let mut t = t0;
            for _ in 0..cap {
                let Some(i) = slot(t) else { break };
                let prev = self
                    .tri(t)
                    .and_then(|tt| tt.n.get((i + 2) % 3).copied())
                    .unwrap_or(NONE);
                if prev == NONE || prev == t0 {
                    break;
                }
                t = prev;
                if let Some(j) = slot(t) {
                    out.push((t, j));
                }
            }
        }
        out
    }

    /// The triangle in which `b` follows `a` counter-clockwise, and the slot opposite the edge
    /// from `a` to `b` in it.
    fn find_edge(&self, a: u32, b: u32) -> Option<(u32, usize)> {
        self.around(a).into_iter().find_map(|(t, i)| {
            let tt = self.tri(t)?;
            (tt.v.get((i + 1) % 3) == Some(&b)).then_some((t, (i + 2) % 3))
        })
    }

    /// The path of the segment from `a` to `b` through the triangulation.
    fn path(&self, a: u32, b: u32, work: &mut Work) -> Result<Path, StepError> {
        let (pa, pb) = (self.p(a), self.p(b));
        let ahead = |v: u32| (self.p(v) - pa).dot(pb - pa) > 0.0;
        // The triangle at a that the segment leaves through.
        let mut start = None;
        for (t, i) in self.around(a) {
            let Some(tt) = self.tri(t) else { continue };
            let (p, q) = (at(&tt.v, i + 1), at(&tt.v, i + 2));
            let (op, oq) = (orient(pa, pb, self.p(p)), orient(pa, pb, self.p(q)));
            if op == 0.0 && ahead(p) {
                return Ok(Path::Through(p));
            }
            if oq == 0.0 && ahead(q) {
                return Ok(Path::Through(q));
            }
            if op < 0.0 && oq > 0.0 {
                start = Some((t, i, p, q));
                break;
            }
        }
        let (t, i, mut p, mut q) =
            start.ok_or_else(|| fail("a boundary segment leaves no triangle"))?;
        let mut across = self
            .tri(t)
            .and_then(|tt| tt.n.get(i).copied())
            .unwrap_or(NONE);
        let mut crossed = vec![(p, q)];
        for _ in 0..self.tris.len() + 1 {
            work.charge(1)?;
            if across == NONE {
                return Err(fail("a boundary segment leaves the triangulation"));
            }
            let s = across;
            let ss = self
                .tri(s)
                .ok_or_else(|| fail("its triangulation is inconsistent"))?;
            let r = *ss
                .v
                .iter()
                .find(|&&v| v != p && v != q)
                .ok_or_else(|| fail("its triangulation is inconsistent"))?;
            if r == b {
                return Ok(Path::Crosses(crossed));
            }
            let o = orient(pa, pb, self.p(r));
            if o == 0.0 {
                return Ok(Path::Through(r));
            }
            // The next edge crossed: from the right vertex to the left one.
            if o > 0.0 {
                q = r;
            } else {
                p = r;
            }
            // In s, the edge (p, q) is opposite the vertex that is neither.
            let k =
                ss.v.iter()
                    .position(|&v| v != p && v != q)
                    .ok_or_else(|| fail("its triangulation is inconsistent"))?;
            across = ss.n.get(k).copied().unwrap_or(NONE);
            crossed.push((p, q));
        }
        Err(fail("a boundary segment crosses too many edges"))
    }

    /// Makes the segment from `a` to `b` an edge (Sloan's flips) and marks it constrained.
    fn constrain(&mut self, a: u32, b: u32, work: &mut Work) -> Result<(), StepError> {
        let mut pending = vec![(a, b)];
        let mut guard = 0usize;
        while let Some((a, b)) = pending.pop() {
            guard += 1;
            if guard > self.uv.len() + 16 {
                return Err(fail("a boundary segment runs through too many points"));
            }
            if a == b {
                continue;
            }
            if self.find_edge(a, b).is_some() || self.find_edge(b, a).is_some() {
                self.fixed.insert(key(a, b));
                continue;
            }
            let crossed = match self.path(a, b, work)? {
                Path::Through(r) => {
                    // The loops touch themselves: two constraints.
                    pending.push((r, b));
                    pending.push((a, r));
                    continue;
                }
                Path::Crosses(c) => c,
            };
            let (pa, pb) = (self.p(a), self.p(b));
            let crosses = |m: &Mesh2, x: u32, y: u32| {
                let (px, py) = (m.p(x), m.p(y));
                orient(pa, pb, px) * orient(pa, pb, py) < 0.0
                    && orient(px, py, pa) * orient(px, py, pb) < 0.0
            };
            let mut queue: VecDeque<(u32, u32)> = crossed.into_iter().collect();
            let mut made = Vec::new();
            let mut stall = 0usize;
            while let Some((x, y)) = queue.pop_front() {
                work.charge(1)?;
                let found = self.find_edge(x, y).or_else(|| self.find_edge(y, x));
                let Some((t, i)) = found else {
                    return Err(fail("its triangulation is inconsistent"));
                };
                match self.flip(t, i, false) {
                    Some((t, _)) => {
                        stall = 0;
                        let tt = self
                            .tri(t)
                            .ok_or_else(|| fail("its triangulation is inconsistent"))?;
                        let (u, w) = (tt.v[0], tt.v[2]);
                        if crosses(self, u, w) {
                            queue.push_back((u, w));
                        } else {
                            made.push((u, w));
                        }
                    }
                    None => {
                        stall += 1;
                        if stall > 2 * queue.len() + 8 {
                            return Err(fail("a boundary segment cannot be made an edge"));
                        }
                        queue.push_back((x, y));
                    }
                }
            }
            self.fixed.insert(key(a, b));
            let mut stack = Vec::new();
            for (u, w) in made {
                if key(u, w) == key(a, b) {
                    continue;
                }
                if let Some(e) = self.find_edge(u, w).or_else(|| self.find_edge(w, u)) {
                    stack.push(e);
                }
            }
            self.legalize(stack, work)?;
        }
        Ok(())
    }

    /// Keeps the triangles an odd number of constrained edges away from the triangle at the
    /// first corner `s` of the enclosing triangle, and renumbers them.
    fn keep_inside(&mut self, s: u32) -> Result<(), StepError> {
        let m = self.tris.len();
        let mut label: Vec<i8> = vec![-1; m];
        let start = self.vt.get(s as usize).copied().unwrap_or(0);
        let mut queue = VecDeque::from([start]);
        if let Some(l) = label.get_mut(start as usize) {
            *l = 0;
        }
        while let Some(t) = queue.pop_front() {
            let Some(tt) = self.tri(t) else { continue };
            let here = label.get(t as usize).copied().unwrap_or(0);
            for k in 0..3 {
                let nb = at(&tt.n, k);
                if nb == NONE {
                    continue;
                }
                let e = key(at(&tt.v, k + 1), at(&tt.v, k + 2));
                let want = if self.fixed.contains(&e) {
                    1 - here
                } else {
                    here
                };
                match label.get(nb as usize).copied() {
                    Some(-1) => {
                        if let Some(l) = label.get_mut(nb as usize) {
                            *l = want;
                        }
                        queue.push_back(nb);
                    }
                    Some(l) if l != want => {
                        return Err(fail("its loops cross each other in its parameter domain"));
                    }
                    _ => {}
                }
            }
        }
        let mut map = vec![NONE; m];
        let mut kept = Vec::new();
        for (t, tri) in self.tris.iter().enumerate() {
            if label.get(t).copied() == Some(1) {
                if let Some(slot) = map.get_mut(t) {
                    *slot = kept.len() as u32;
                }
                kept.push(*tri);
            }
        }
        for tri in kept.iter_mut() {
            for nb in tri.n.iter_mut() {
                *nb = if *nb == NONE {
                    NONE
                } else {
                    map.get(*nb as usize).copied().unwrap_or(NONE)
                };
            }
        }
        self.tris = kept;
        self.vt = vec![NONE; self.uv.len()];
        for t in 0..self.tris.len() as u32 {
            if let Some(tri) = self.tri(t) {
                self.mark(t, &tri);
            }
        }
        Ok(())
    }

    /// The largest distance between the flat triangle through the surface points at its
    /// corners and the surface, sampled at 28 points of a barycentric grid.
    fn sampled(&self, t: u32, bound: &dyn Bound, work: &mut Work) -> Result<f64, StepError> {
        let Some(tt) = self.tri(t) else {
            return Ok(f64::INFINITY);
        };
        let uv: Vec<Vec2> =
            tt.v.iter()
                .filter_map(|&i| self.uv.get(i as usize).copied())
                .collect();
        let [a, b, c] = <[Vec2; 3]>::try_from(uv).unwrap_or([Vec2::ZERO; 3]);
        let (pa, pb, pc) = (bound.point(a), bound.point(b), bound.point(c));
        work.charge(28)?;
        let n = 6;
        let mut most: f64 = 0.0;
        for i in 0..=n {
            for j in 0..=n - i {
                let (x, y) = (i as f64 / n as f64, j as f64 / n as f64);
                let z = 1.0 - x - y;
                let flat = pa * x + pb * y + pc * z;
                let on = bound.point(a * x + b * y + c * z);
                most = most.max((on - flat).length());
            }
        }
        Ok(most)
    }

    /// The triangle's parameter extents and its bound.
    fn measure(&self, t: u32, bound: &dyn Bound) -> Option<(f64, [f64; 3])> {
        let tt = self.tri(t)?;
        let pts: Vec<Vec2> =
            tt.v.iter()
                .filter_map(|&i| self.uv.get(i as usize).copied())
                .collect();
        let lo = pts
            .iter()
            .fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, p| m.min(*p));
        let hi = pts
            .iter()
            .fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| {
                m.max(*p)
            });
        let h = bound.hessian((lo.x, hi.x), (lo.y, hi.y));
        Some((error(h, hi.x - lo.x, hi.y - lo.y), h))
    }

    /// Refines until every triangle's bound is within `tol`.
    pub(super) fn refine(
        &mut self,
        bound: &dyn Bound,
        tol: f64,
        max_points: usize,
        work: &mut Work,
    ) -> Result<(), StepError> {
        let mut queue: Vec<u32> = (0..self.tris.len() as u32).collect();
        let mut accepted: BTreeSet<u32> = BTreeSet::new();
        let start = self.uv.len();
        // Below this, a triangle is too small to split further (rounding).
        let span = self
            .uv
            .iter()
            .fold(0.0_f64, |m, p| m.max(p.x.abs()).max(p.y.abs()))
            .max(1.0);
        // Flips can replace a triangle that was checked by one that is not within the bound,
        // so passes repeat until a check of all triangles finds none.
        for _ in 0..16 {
            while let Some(t) = queue.pop() {
                work.charge(1)?;
                let Some((e, h)) = self.measure(t, bound) else {
                    continue;
                };
                if e <= tol {
                    continue;
                }
                // A split changes the triangle: an earlier acceptance no longer holds.
                accepted.remove(&t);
                if self.uv.len() - start >= max_points {
                    return Err(fail_owned(format!(
                        "it needs more than {max_points} interior points"
                    )));
                }
                let Some(tt) = self.tri(t) else { continue };
                let corner = |k: usize| {
                    tt.v.get(k % 3)
                        .and_then(|&v| self.uv.get(v as usize))
                        .copied()
                        .unwrap_or_default()
                };
                // The edges by decreasing error bound: split the first interior one that can
                // be split; a triangle whose largest is on the boundary at its centroid.
                let mut order: Vec<(f64, usize)> = (0..3)
                    .map(|i| {
                        let d = corner(i + 2) - corner(i + 1);
                        (error(h, d.x, d.y), i)
                    })
                    .collect();
                order.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
                if order
                    .first()
                    .is_some_and(|&(_, i)| (corner(i + 2) - corner(i + 1)).length() <= 1e-12 * span)
                {
                    return Err(fail(
                        "it cannot be refined further (its triangles are too small)",
                    ));
                }
                let before = self.tris.len() as u32;
                let mut across = NONE;
                let mut done = false;
                for (pos, &(_, i)) in order.iter().enumerate() {
                    let nb = tt.n.get(i).copied().unwrap_or(NONE);
                    if nb == NONE {
                        if pos == 0 {
                            done = self.split_centroid(t, work)?;
                            if done {
                                break;
                            }
                        }
                        continue;
                    }
                    if self.split_edge(t, i, work)? {
                        across = nb;
                        done = true;
                        break;
                    }
                }
                if !done {
                    done = self.split_centroid(t, work)?;
                }
                if !done && self.sampled(t, bound, work)? <= tol {
                    // A sliver no split can enter (rounding puts every split point on its
                    // line): its distance from the surface, sampled densely, is within the
                    // tolerance, so it stays.
                    accepted.insert(t);
                    continue;
                }
                if !done {
                    return Err(fail("it cannot be refined further (a sliver triangle)"));
                }
                // The split triangles and their neighbours, which the flips may have changed.
                let mut near = vec![t];
                if across != NONE {
                    near.push(across);
                }
                near.extend(before..self.tris.len() as u32);
                for &k in &near {
                    queue.push(k);
                    if let Some(n) = self.tri(k) {
                        queue.extend(n.n.iter().copied().filter(|&x| x != NONE));
                    }
                }
            }
            queue = (0..self.tris.len() as u32)
                .filter(|&t| {
                    !accepted.contains(&t) && self.measure(t, bound).is_some_and(|(e, _)| e > tol)
                })
                .collect();
            work.charge(self.tris.len() as u64)?;
            if queue.is_empty() {
                return Ok(());
            }
        }
        Err(fail("its refinement does not converge"))
    }

    pub(super) fn triangles(&self) -> impl Iterator<Item = [u32; 3]> + '_ {
        self.tris.iter().map(|t| t.v)
    }

    /// Checks that every triangle is counter-clockwise and neighbours agree (tests).
    #[cfg(test)]
    fn consistent(&self) -> bool {
        self.tris.iter().enumerate().all(|(k, t)| {
            let [a, b, c] = t.v;
            orient(self.p(a), self.p(b), self.p(c)) > 0.0
                && t.n
                    .iter()
                    .all(|&s| s == NONE || self.back(s, k as u32).is_some())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat;
    impl Bound for Flat {
        fn hessian(&self, _: (f64, f64), _: (f64, f64)) -> [f64; 3] {
            [0.0; 3]
        }
        fn point(&self, p: Vec2) -> Vec3 {
            Vec3::new(p.x, p.y, 0.0)
        }
    }

    struct Curved(f64);
    impl Bound for Curved {
        fn hessian(&self, _: (f64, f64), _: (f64, f64)) -> [f64; 3] {
            [self.0, self.0, self.0]
        }
        fn point(&self, p: Vec2) -> Vec3 {
            Vec3::new(p.x, p.y, self.0 / 2.0 * (p.x * p.x + p.y * p.y))
        }
    }

    /// The square (0,0)-(10,10), its sides in steps of 0.1, with a hole of radius 2 in 200
    /// steps: boundary segments fine enough for the bound `Curved(1.0)` within 0.01.
    fn square_with_hole() -> (Vec<Vec2>, Vec<u32>, Vec<Vec<u32>>) {
        let mut pts = Vec::new();
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        for c in 0..4 {
            let (a, b) = (corners[c], corners[(c + 1) % 4]);
            for k in 0..100 {
                let t = f64::from(k) / 100.0;
                pts.push(Vec2::new(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        let outer: Vec<u32> = (0..400).collect();
        let mut hole = Vec::new();
        for k in 0..HOLE {
            let a = f64::from(k) * std::f64::consts::TAU / f64::from(HOLE);
            hole.push(pts.len() as u32);
            pts.push(Vec2::new(
                5.0 + 2.0 * pathcraft_geom::m::cos(a),
                5.0 + 2.0 * pathcraft_geom::m::sin(a),
            ));
        }
        (pts, outer, vec![hole])
    }

    const HOLE: u32 = 200;
    const BOUNDARY: usize = 600;

    fn area(m: &Mesh2) -> f64 {
        m.triangles()
            .map(|[a, b, c]| orient(m.p(a), m.p(b), m.p(c)) / 2.0)
            .sum()
    }

    #[test]
    fn a_square_with_a_hole_is_covered_exactly() {
        let (pts, outer, holes) = square_with_hole();
        let mut work = Work::new(u64::MAX);
        let mut m = Mesh2::new(pts, Vec2::new(1.0, 1.0), &outer, &holes, &mut work).unwrap();
        assert!(m.consistent());
        let hole_area = 0.5
            * f64::from(HOLE)
            * 4.0
            * pathcraft_geom::m::sin(std::f64::consts::TAU / f64::from(HOLE));
        assert!((area(&m) - (100.0 - hole_area)).abs() < 1e-9);
        m.refine(&Flat, 0.01, 1000, &mut work).unwrap();
        assert_eq!(m.uv.len(), BOUNDARY, "a flat face needs no interior points");
        m.refine(&Curved(1.0), 0.01, 100_000, &mut work).unwrap();
        assert!(m.consistent());
        assert!((area(&m) - (100.0 - hole_area)).abs() < 1e-9);
        for t in 0..m.tris.len() as u32 {
            assert!(m.measure(t, &Curved(1.0)).unwrap().0 <= 0.01 * 1.000_001);
        }
    }

    #[test]
    fn the_boundary_is_kept() {
        let (pts, outer, holes) = square_with_hole();
        let mut work = Work::new(u64::MAX);
        let mut m = Mesh2::new(pts, Vec2::new(1.0, 3.0), &outer, &holes, &mut work).unwrap();
        m.refine(&Curved(2.0), 0.05, 100_000, &mut work).unwrap();
        // Every boundary edge of the mesh is an edge of the input polygons.
        let mut boundary = std::collections::BTreeSet::new();
        for t in &m.tris {
            for i in 0..3 {
                if t.n[i] == NONE {
                    let (a, b) = (t.v[(i + 1) % 3], t.v[(i + 2) % 3]);
                    boundary.insert((a.min(b), a.max(b)));
                }
            }
        }
        assert_eq!(boundary.len(), BOUNDARY);
        assert!(
            boundary
                .iter()
                .all(|&(a, b)| (a as usize) < BOUNDARY && (b as usize) < BOUNDARY)
        );
    }

    #[test]
    fn the_work_budget_stops_refinement() {
        let (pts, outer, holes) = square_with_hole();
        let mut work = Work::new(2000);
        let r = Mesh2::new(pts, Vec2::new(1.0, 1.0), &outer, &holes, &mut work)
            .and_then(|mut m| m.refine(&Curved(1.0), 1e-6, usize::MAX, &mut work));
        assert!(r.is_err());
    }

    struct Cyl;
    impl Bound for Cyl {
        fn hessian(&self, _: (f64, f64), _: (f64, f64)) -> [f64; 3] {
            [2.38, 0.0, 0.0]
        }
        fn point(&self, p: Vec2) -> Vec3 {
            Vec3::new(
                2.38 * pathcraft_geom::m::cos(p.x),
                2.38 * pathcraft_geom::m::sin(p.x),
                p.y,
            )
        }
    }

    /// A cylinder patch whose circles are rows of constant v, with the rounding noise of the
    /// inversion (1e-13): every sample stays a vertex, and none is needed inside.
    #[test]
    fn collinear_noisy_rows_keep_every_point() {
        let pi = std::f64::consts::PI;
        let mut pts = Vec::new();
        for k in 0..=25 {
            let noise = f64::from((k * 7) % 5) * 1e-13 - 2e-13;
            pts.push(Vec2::new(-pi - pi * f64::from(k) / 25.0, noise));
        }
        for k in 0..=25 {
            let noise = f64::from((k * 3) % 4) * 1.3e-13;
            pts.push(Vec2::new(
                -2.0 * pi + pi * f64::from(k) / 25.0,
                1.9075 + noise,
            ));
        }
        let n = pts.len();
        let outer: Vec<u32> = (0..n as u32).collect();
        let mut work = Work::new(100_000_000);
        let mut m = Mesh2::new(pts, Vec2::new(2.38, 1.0), &outer, &[], &mut work).unwrap();
        assert!(m.consistent());
        m.refine(&Cyl, 0.01, 100_000, &mut work).unwrap();
        assert!(m.consistent());
        assert_eq!(m.uv.len(), n);
        assert_eq!(m.tris.len(), n - 2);
    }

    #[test]
    fn exactly_collinear_points_and_a_slit() {
        // An L-shaped polygon with many exactly collinear points on every side.
        let mut pts = Vec::new();
        let corners = [
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 1.0),
            (1.0, 1.0),
            (1.0, 4.0),
            (0.0, 4.0),
        ];
        for c in 0..6 {
            let (a, b) = (corners[c], corners[(c + 1) % 6]);
            for k in 0..8 {
                let t = f64::from(k) / 8.0;
                pts.push(Vec2::new(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        let n = pts.len();
        let outer: Vec<u32> = (0..n as u32).collect();
        let mut work = Work::new(100_000_000);
        let m = Mesh2::new(pts, Vec2::new(1.0, 1.0), &outer, &[], &mut work).unwrap();
        assert!(m.consistent());
        assert!((area(&m) - 7.0).abs() < 1e-12);
        assert_eq!(m.tris.len(), n - 2);
    }
}
