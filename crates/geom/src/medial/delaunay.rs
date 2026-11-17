//! The Delaunay triangulation of points, built one point at a time.
//!
//! Source: A. Bowyer, "Computing Dirichlet tessellations", and D. F. Watson, "Computing the
//! n-dimensional Delaunay tessellation with application to Voronoi polytopes" (both The
//! Computer Journal 24(2), 1981): a new point removes every triangle whose circumcircle
//! contains it (a connected, star-shaped cavity around the point) and is joined to the
//! cavity's boundary. The triangle holding the point is found by walking from the last one
//! across edges that have the point on their far side (C. L. Lawson, "Software for C¹ surface
//! interpolation", Mathematical Software III, 1977), which ends in a Delaunay triangulation.
//! Both decisions use the exact-sign predicates of `crate::predicates`, so co-circular and
//! collinear points give a valid triangulation whatever the rounding.
//!
//! The points lie inside one large triangle of three extra vertices (ids 0 to 2); a caller
//! uses only triangles that have none of them.

use crate::Aabb2;
use crate::Vec2;
use crate::predicates::incircle;
use crate::predicates::orient;

pub(super) const NONE: u32 = u32::MAX;

/// Vertices that are not input points.
pub(super) const SUPER: u32 = 3;

/// Why a point was not inserted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum InsertError {
    /// The point is already a vertex.
    Duplicate,
    /// The triangulation's bookkeeping failed (never with finite input in the box).
    Failed,
}

pub(super) struct Delaunay {
    pts: Vec<Vec2>,
    /// Vertices of each triangle, counter-clockwise.
    tv: Vec<[u32; 3]>,
    /// The triangle across the edge opposite each vertex.
    tn: Vec<[u32; 3]>,
    alive: Vec<bool>,
    /// A live triangle at each vertex.
    vt: Vec<u32>,
    free: Vec<u32>,
    last: u32,
    stamp: Vec<u32>,
    epoch: u32,
}

impl Delaunay {
    /// An empty triangulation for points in `bb`.
    pub fn new(bb: Aabb2) -> Self {
        let c = (bb.min + bb.max) * 0.5;
        let s = {
            let d = bb.size();
            d.x.max(d.y).max(1.0)
        };
        let pts = vec![
            c + Vec2::new(-24.0 * s, -12.0 * s),
            c + Vec2::new(24.0 * s, -12.0 * s),
            c + Vec2::new(0.0, 24.0 * s),
        ];
        Delaunay {
            pts,
            tv: vec![[0, 1, 2]],
            tn: vec![[NONE; 3]],
            alive: vec![true],
            vt: vec![0, 0, 0],
            free: Vec::new(),
            last: 0,
            stamp: vec![0],
            epoch: 0,
        }
    }

    pub fn point(&self, v: u32) -> Vec2 {
        self.pts.get(v as usize).copied().unwrap_or_default()
    }

    /// One more than the largest triangle id.
    pub fn triangle_slots(&self) -> usize {
        self.tv.len()
    }

    /// The vertices of a live triangle.
    pub fn triangle(&self, t: u32) -> Option<[u32; 3]> {
        if self.alive.get(t as usize).copied().unwrap_or(false) {
            self.tv.get(t as usize).copied()
        } else {
            None
        }
    }

    /// The triangle across the edge opposite vertex `i` of `t`.
    pub fn neighbour(&self, t: u32, i: usize) -> u32 {
        self.tn
            .get(t as usize)
            .and_then(|n| n.get(i % 3))
            .copied()
            .unwrap_or(NONE)
    }

    fn verts(&self, t: u32) -> [u32; 3] {
        self.tv.get(t as usize).copied().unwrap_or([NONE; 3])
    }

    /// The live triangle with the directed edge `a → b` (it lies left of the edge), and the
    /// position of `a` in it.
    pub fn find_edge(&self, a: u32, b: u32) -> Option<(u32, usize)> {
        let start = self.vt.get(a as usize).copied()?;
        let mut t = start;
        for _ in 0..self.tv.len().saturating_add(1) {
            let tv = self.verts(t);
            let k = tv.iter().position(|&v| v == a)?;
            if tv.get((k + 1) % 3) == Some(&b) {
                return Some((t, k));
            }
            t = self.neighbour(t, (k + 1) % 3);
            if t == NONE || t == start {
                return None;
            }
        }
        None
    }

    fn locate(&self, p: Vec2) -> Option<u32> {
        let mut t = self.last;
        'walk: for _ in 0..self.tv.len().saturating_mul(2).saturating_add(16) {
            let tv = self.verts(t);
            for i in 0..3 {
                let a = self.point(tv.get((i + 1) % 3).copied()?);
                let b = self.point(tv.get((i + 2) % 3).copied()?);
                if orient(a, b, p) < 0.0 {
                    t = self.neighbour(t, i);
                    if t == NONE {
                        return None;
                    }
                    continue 'walk;
                }
            }
            return Some(t);
        }
        None
    }

    fn in_circle(&self, t: u32, p: Vec2) -> bool {
        let [a, b, c] = self.verts(t);
        incircle(self.point(a), self.point(b), self.point(c), p) > 0.0
    }

    fn alloc(&mut self, tv: [u32; 3], tn: [u32; 3]) -> u32 {
        let id = if let Some(id) = self.free.pop() {
            if let (Some(v), Some(n), Some(a)) = (
                self.tv.get_mut(id as usize),
                self.tn.get_mut(id as usize),
                self.alive.get_mut(id as usize),
            ) {
                *v = tv;
                *n = tn;
                *a = true;
            }
            id
        } else {
            self.tv.push(tv);
            self.tn.push(tn);
            self.alive.push(true);
            self.stamp.push(0);
            (self.tv.len() - 1) as u32
        };
        for v in tv {
            if let Some(slot) = self.vt.get_mut(v as usize) {
                *slot = id;
            }
        }
        id
    }

    fn set_neighbour(&mut self, t: u32, i: usize, to: u32) {
        if let Some(slot) = self.tn.get_mut(t as usize).and_then(|n| n.get_mut(i)) {
            *slot = to;
        }
    }

    /// Adds a point and returns its vertex id.
    pub fn insert(&mut self, p: Vec2) -> Result<u32, InsertError> {
        if !p.is_finite() || self.pts.len() >= (NONE - 1) as usize {
            return Err(InsertError::Failed);
        }
        let t0 = self.locate(p).ok_or(InsertError::Failed)?;
        if self.verts(t0).iter().any(|&v| self.point(v) == p) {
            return Err(InsertError::Duplicate);
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.epoch = 1;
        }
        let epoch = self.epoch;
        let mark = |stamp: &mut Vec<u32>, t: u32| {
            if let Some(s) = stamp.get_mut(t as usize) {
                *s = epoch;
            }
        };
        mark(&mut self.stamp, t0);
        let mut cavity = vec![t0];
        let mut stack = vec![t0];
        // Boundary edges (v1 → v2, the cavity on their left) and the triangle beyond each.
        let mut rim: Vec<(u32, u32, u32)> = Vec::new();
        while let Some(t) = stack.pop() {
            let tv = self.verts(t);
            for i in 0..3 {
                let nb = self.neighbour(t, i);
                if nb != NONE {
                    if self.stamp.get(nb as usize) == Some(&epoch) {
                        continue;
                    }
                    if self.in_circle(nb, p) {
                        mark(&mut self.stamp, nb);
                        cavity.push(nb);
                        stack.push(nb);
                        continue;
                    }
                }
                let (Some(&v1), Some(&v2)) = (tv.get((i + 1) % 3), tv.get((i + 2) % 3)) else {
                    return Err(InsertError::Failed);
                };
                if orient(self.point(v1), self.point(v2), p) <= 0.0 {
                    return Err(InsertError::Failed);
                }
                rim.push((v1, v2, nb));
            }
        }
        // The rim must be one cycle: every vertex starts exactly one edge.
        let mut starts: Vec<u32> = rim.iter().map(|e| e.0).collect();
        starts.sort_unstable();
        if starts.windows(2).any(|w| w.first() == w.get(1)) {
            return Err(InsertError::Failed);
        }
        let vp = self.pts.len() as u32;
        self.pts.push(p);
        self.vt.push(NONE);
        for &t in &cavity {
            if let Some(a) = self.alive.get_mut(t as usize) {
                *a = false;
            }
            self.free.push(t);
        }
        let mut made: Vec<(u32, u32)> = Vec::with_capacity(rim.len());
        let mut ids: Vec<u32> = Vec::with_capacity(rim.len());
        for &(v1, v2, outer) in &rim {
            let id = self.alloc([v1, v2, vp], [NONE, NONE, outer]);
            if outer != NONE {
                let ov = self.verts(outer);
                if let Some(j) = ov.iter().position(|&v| v != v1 && v != v2) {
                    self.set_neighbour(outer, j, id);
                }
            }
            made.push((v1, id));
            ids.push(id);
        }
        made.sort_unstable();
        for (&(_, v2, _), &id) in rim.iter().zip(&ids) {
            // This triangle and the one whose rim edge starts at v2 share the edge v2 – p.
            let Ok(at) = made.binary_search_by(|m| m.0.cmp(&v2)) else {
                return Err(InsertError::Failed);
            };
            let Some(&(_, starting)) = made.get(at) else {
                return Err(InsertError::Failed);
            };
            self.set_neighbour(id, 0, starting);
            self.set_neighbour(starting, 1, id);
        }
        self.last = ids.first().copied().unwrap_or(self.last);
        Ok(vp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(dt: &Delaunay) {
        let n = dt.triangle_slots() as u32;
        for t in 0..n {
            let Some(tv) = dt.triangle(t) else { continue };
            let [a, b, c] = tv.map(|v| dt.point(v));
            assert!(orient(a, b, c) > 0.0);
            for i in 0..3 {
                let nb = dt.neighbour(t, i);
                if nb == NONE {
                    continue;
                }
                let nv = dt.triangle(nb).unwrap();
                let (v1, v2) = (tv[(i + 1) % 3], tv[(i + 2) % 3]);
                let j = nv.iter().position(|&v| v != v1 && v != v2).unwrap();
                assert_eq!(dt.neighbour(nb, j), t);
                assert!(incircle(a, b, c, dt.point(nv[j])) <= 0.0);
                // The fan around one of the three outer vertices is open.
                if v1 >= SUPER {
                    assert_eq!(dt.find_edge(v1, v2), Some((t, (i + 1) % 3)));
                }
            }
        }
    }

    #[test]
    fn grids_circles_and_duplicates() {
        let bb = Aabb2 {
            min: Vec2::new(-10.0, -10.0),
            max: Vec2::new(10.0, 10.0),
        };
        let mut dt = Delaunay::new(bb);
        // A grid: every cell is four co-circular points, every row collinear.
        for i in 0..9 {
            for j in 0..9 {
                dt.insert(Vec2::new(i as f64 - 4.0, j as f64 - 4.0))
                    .unwrap();
            }
        }
        // Points of one circle.
        for k in 0..40 {
            let a = k as f64 * (crate::m::PI / 20.0);
            let p = Vec2::new(crate::m::cos(a), crate::m::sin(a)) * 7.5;
            dt.insert(p).unwrap();
        }
        check(&dt);
        assert_eq!(dt.insert(Vec2::new(0.0, 0.0)), Err(InsertError::Duplicate));
        assert_eq!(
            dt.insert(Vec2::new(f64::NAN, 0.0)),
            Err(InsertError::Failed)
        );
        // A point on an existing edge.
        dt.insert(Vec2::new(0.5, 0.0)).unwrap();
        check(&dt);
        let live = (0..dt.triangle_slots() as u32)
            .filter(|&t| dt.triangle(t).is_some())
            .count();
        // Euler: a triangulation of n points inside a triangle has 2n + 1 triangles.
        assert_eq!(live, 2 * (81 + 40 + 1) + 1);
    }
}
