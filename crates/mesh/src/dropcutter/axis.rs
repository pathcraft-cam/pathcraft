//! The drop along any tool axis (M7.9): the index queried about a line, and the +Z search run
//! on the triangles' coordinates in a frame whose third axis is the tool axis.
//!
//! Source: the inverse tool offset is defined by the cutter's shape relative to its axis alone
//! (B. K. Choi and R. B. Jerard, "Sculptured Surface Machining: Theory and Applications", Kluwer
//! 1998, the parent module's note), so it commutes with rigid motions: the cutter location along
//! a unit vector u is the +Z cutter location of the mesh expressed in any right-handed
//! orthonormal frame (e₁, e₂, u), whose coordinates are the dot products with its axes (an
//! orthogonal change of basis, G. Strang, "Linear Algebra and Its Applications", 4th ed. 2006,
//! §3.4). e₁ is the cross product of u with the world axis least parallel to it, normalised, and
//! e₂ = u × e₁.
//!
//! The index is the world-frame [`Bvh`]. A node can hold a contact only if its box comes within
//! the cutter's radius of the drop line, and no point of it lies higher along u than its corner
//! furthest along u. Both are judged on the box's extreme corners per frame axis (the corner
//! that takes `max` where the axis component is ≥ 0 and `min` elsewhere, and the opposite
//! one), computed with the same dot product as the triangles' coordinates. IEEE 754 rounding is
//! monotone (IEEE Std 754-2019, §4.3: each operation is the exact result correctly rounded), and
//! `a·x + b·y + c·z` evaluated left to right is monotone in each of x, y and z for fixed signs of
//! a, b and c, so the computed coordinate of every point of the box lies between those of its
//! two extreme corners: the pruning is exact, not approximate, and the index answers as the
//! linear scan does.

use super::Cand;
use super::Contact;
use super::ContactKind;
use super::DropCutter;
use super::DropError;
use crate::bvh::MAX_COORD;
use pathcraft_geom::Aabb3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;

/// A right-handed orthonormal frame (e₁, e₂, u) with u the tool axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Frame {
    e1: Vec3,
    e2: Vec3,
    u: Vec3,
}

impl Frame {
    /// The frame of `axis`; `None` when it is not a finite vector of usable length (a
    /// [`UnitVec3`] never is).
    pub(super) fn new(axis: UnitVec3) -> Option<Frame> {
        let u = UnitVec3::new(axis.get())?.get();
        // The world axis least parallel to u, the lowest index on a tie: their cross product
        // is at least √(2/3) long.
        let (ax, ay, az) = (u.x.abs(), u.y.abs(), u.z.abs());
        let helper = if ax <= ay && ax <= az {
            Vec3::new(1.0, 0.0, 0.0)
        } else if ay <= az {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        let e1 = UnitVec3::new(u.cross(helper))?.get();
        let e2 = UnitVec3::new(u.cross(e1))?.get();
        Some(Frame { e1, e2, u })
    }

    /// A world point's coordinates in the frame.
    pub(super) fn local(&self, p: Vec3) -> Vec3 {
        Vec3::new(p.dot(self.e1), p.dot(self.e2), p.dot(self.u))
    }

    /// A point given in the frame, in the world.
    pub(super) fn world(&self, q: Vec3) -> Vec3 {
        self.e1 * q.x + self.e2 * q.y + self.u * q.z
    }

    /// The smallest and the largest computed coordinate along `w` of the points of `b`.
    fn span(b: &Aabb3, w: Vec3) -> (f64, f64) {
        let pick = |wi: f64, lo: f64, hi: f64| if wi >= 0.0 { (lo, hi) } else { (hi, lo) };
        let (x0, x1) = pick(w.x, b.min.x, b.max.x);
        let (y0, y1) = pick(w.y, b.min.y, b.max.y);
        let (z0, z1) = pick(w.z, b.min.z, b.max.z);
        (Vec3::new(x0, y0, z0).dot(w), Vec3::new(x1, y1, z1).dot(w))
    }

    /// The highest computed coordinate along u of the points of `b`.
    fn top(&self, b: &Aabb3) -> f64 {
        Frame::span(b, self.u).1
    }

    /// Whether some point of `b` may lie within `big_r` of the drop line through `c` (in the
    /// frame's first two coordinates): the box's shadow across u, as a rectangle in (e₁, e₂),
    /// meets the square around the disc.
    fn reaches(&self, b: &Aabb3, c: Vec2, big_r: f64) -> bool {
        let (x0, x1) = Frame::span(b, self.e1);
        let (y0, y1) = Frame::span(b, self.e2);
        x0 <= c.x + big_r && x1 >= c.x - big_r && y0 <= c.y + big_r && y1 >= c.y - big_r
    }
}

impl DropCutter<'_> {
    /// [`DropCutter::drop_at`] along the axis of `frame`.
    pub(super) fn drop_one_along(
        &self,
        frame: &Frame,
        at: Vec3,
        index: usize,
        indexed: bool,
    ) -> Result<Option<Contact>, DropError> {
        if !(at.is_finite()
            && at.x.abs() <= MAX_COORD
            && at.y.abs() <= MAX_COORD
            && at.z.abs() <= MAX_COORD)
        {
            return Err(DropError::BadPoint { index });
        }
        let local = frame.local(at);
        let c = Vec2::new(local.x, local.y);
        let mut best: Option<(Cand, usize)> = None;
        // The winning triangle in the world frame, for its exact corner on a vertex contact.
        let mut won: Option<[Vec3; 3]> = None;
        let mut visit = |id: usize, t: &[Vec3; 3], best: &mut Option<(Cand, usize)>| {
            let [t0, t1, t2] = *t;
            let turned = [frame.local(t0), frame.local(t1), frame.local(t2)];
            let before = *best;
            self.consider(c, id, &turned, best)?;
            if *best != before {
                won = Some(*t);
            }
            Ok::<(), DropError>(())
        };
        if indexed {
            // The +Z walk's branch and bound, with the box judged in the frame.
            let nodes = &self.bvh.nodes;
            let top = |k: usize| {
                nodes
                    .get(k)
                    .map_or(f64::NEG_INFINITY, |n| frame.top(&n.bbox))
            };
            let mut stack = vec![0usize];
            while let Some(i) = stack.pop() {
                let Some(n) = nodes.get(i) else {
                    continue;
                };
                if !frame.reaches(&n.bbox, c, self.big_r)
                    || best.is_some_and(|(b, _)| frame.top(&n.bbox) < b.z)
                {
                    continue;
                }
                if n.count == 0 {
                    let (l, r) = (n.first, n.first + 1);
                    let (first, second) = if top(l) >= top(r) { (l, r) } else { (r, l) };
                    stack.push(second);
                    stack.push(first);
                    continue;
                }
                for s in n.first..n.first.saturating_add(n.count) {
                    if let (Some(t), Some(&id)) = (self.bvh.tris.get(s), self.bvh.ids.get(s)) {
                        visit(id, t, &mut best)?;
                    }
                }
            }
        } else {
            let mut all: Vec<(usize, &[Vec3; 3])> = self
                .bvh
                .ids
                .iter()
                .copied()
                .zip(self.bvh.tris.iter())
                .collect();
            all.sort_unstable_by_key(|(id, _)| *id);
            for (id, t) in all {
                visit(id, t, &mut best)?;
            }
        }
        let Some((cand, id)) = best else {
            return Ok(None);
        };
        let point = match (cand.kind, won) {
            (ContactKind::Vertex(k), Some(t)) => t
                .get(usize::from(k))
                .copied()
                .unwrap_or_else(|| frame.world(cand.point)),
            _ => frame.world(cand.point),
        };
        let tip = at + frame.u * (cand.z - local.z);
        if !(tip.is_finite() && point.is_finite()) {
            return Err(DropError::Numerical { triangle: id });
        }
        Ok(Some(Contact {
            tip,
            point,
            triangle: id,
            kind: cand.kind,
        }))
    }
}
