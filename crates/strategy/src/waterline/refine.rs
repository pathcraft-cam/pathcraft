//! Loops made safe and tight: every straight move between two loop vertices is checked against
//! the part with the check cutter, and a move that may touch it is split at a new vertex on the
//! level's boundary until none does; and the room for leads, measured the same way.
//!
//! Source: adaptive subdivision of a polyline approximation (the chord rule of curve
//! approximation; e.g. L. Piegl and W. Tiller, "The NURBS Book", 2nd ed., Springer 1997,
//! §5.4.2 on flatness tests) with an exact interference test per move, the drop-cutter fed
//! along a segment (`DropCutter::above_along`, whose `Source:` note has the concavity argument).
//! The vertices lie on the boundary of the vertex cutter, the check cutter grown by `w` in the
//! plane, whose blocked set is the check cutter's grown by a disc of `w`; so any two vertices
//! closer than `w` are joined by a move the check cutter passes, which bounds the subdivision.

use super::net::Cutters;
use super::net::PlaceError;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;

/// Splits of one move at most.
const MAX_DEPTH: usize = 40;

/// The cutters a level is traced and checked with.
pub(crate) struct Probe<'a> {
    /// Finds the vertices (the vertex cutter is the check cutter grown by `w`).
    pub cut: Cutters<'a>,
    /// Every move must pass it.
    pub check: DropCutter<'a>,
    /// The check cutter grown by `ARC_SAG`, for arcs checked as chords.
    pub arc: DropCutter<'a>,
    pub bvh: &'a Bvh,
    /// The vertex cutter's growth over the check cutter (mm).
    pub w: f64,
    /// The operation's cancellation token, checked while a loop is refined.
    pub cancel: &'a pathcraft_geom::Cancel,
    /// The stock's rectangle in the plane and the tool's radius: a move is tightened
    /// (`tighten`) where the tool meets the stock.
    pub stock: (Vec2, Vec2),
    pub radius: f64,
}

/// Arcs are checked as chords within this (mm), with the check cutter grown by it.
pub(crate) const ARC_SAG: f64 = 1e-3;
/// Lead rooms are not measured beyond this (mm).
pub(crate) const LEAD_ROOM_MAX: f64 = 10.0;
/// Bisection steps when measuring a lead room.
const ROOM_STEPS: usize = 16;

impl Probe<'_> {
    /// The closed loop `pts` (blocked side on the left) with vertices added until every move,
    /// the closing one included, keeps the check cutter at or below `limit`.
    pub fn refine(&self, pts: &[Vec2], limit: f64) -> Result<Vec<Vec2>, PlaceError> {
        let n = pts.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if i % 32 == 0 {
                self.cancel.check().map_err(|_| PlaceError::Cancelled)?;
            }
            let (Some(&a), Some(&b)) = (pts.get(i), pts.get((i + 1) % n)) else {
                continue;
            };
            out.push(a);
            self.split(a, b, limit, 0, &mut out)?;
        }
        out.dedup();
        while out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        Ok(out)
    }

    /// Pushes the vertices strictly between `a` and `b` (pushed already: `a`).
    pub(super) fn split(
        &self,
        a: Vec2,
        b: Vec2,
        limit: f64,
        depth: usize,
        out: &mut Vec<Vec2>,
    ) -> Result<(), PlaceError> {
        let Some(hit) = self.check.above_along(a, b, limit)? else {
            return Ok(());
        };
        let d = b - a;
        let len = d.length();
        let at = a + d * hit.t;
        if depth >= MAX_DEPTH || len < self.w / 4.0 {
            return Err(PlaceError::Unresolved { at });
        }
        // The free side of the move: on its right (the blocked side is on the left).
        let n = Vec2::new(d.y, -d.x) * (1.0 / len);
        let p = a + d * hit.t.clamp(0.1, 0.9);
        let q = self.cut.push(p, n, limit)?;
        self.split(a, q, limit, depth + 1, out)?;
        out.push(q);
        self.split(q, b, limit, depth + 1, out)
    }

    /// Whether the check cutter passes the move from `a` to `b` at `limit`.
    fn clear(&self, a: Vec2, b: Vec2, limit: f64) -> Result<bool, DropError> {
        Ok(self.check.above_along(a, b, limit)?.is_none())
    }

    /// The longest straight lead (mm, up to [`LEAD_ROOM_MAX`]) from `p` along the unit
    /// direction `away` that the check cutter passes at `limit` (a sub-segment of a clear one is
    /// clear, so bisection finds it).
    pub fn line_room(&self, p: Vec2, away: Vec2, limit: f64) -> Result<f64, DropError> {
        if self.clear(p, p + away * LEAD_ROOM_MAX, limit)? {
            return Ok(LEAD_ROOM_MAX);
        }
        let (mut lo, mut hi) = (0.0, LEAD_ROOM_MAX);
        for _ in 0..ROOM_STEPS {
            let mid = 0.5 * (lo + hi);
            if self.clear(p, p + away * mid, limit)? {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Ok(lo)
    }

    /// The largest radius (mm, up to [`LEAD_ROOM_MAX`]) of a quarter-circle lead tangent to the
    /// unit direction of travel `u` at `p`, its centre on the unit normal `n` (the waste side),
    /// before `p` (`after` false: a lead-in) or after it (a lead-out), such that every lead of
    /// that or a smaller radius keeps the check cutter at or below `limit`.
    ///
    /// Every such lead lies in the quarter disc `S(ρ)` at its centre `c = p + n·ρ` between the
    /// directions `−n` and `∓u`, and `S(ρ)` grows with ρ. `S(ρ)` is clear when its boundary is
    /// (the two radii exactly, the arc as chords with the cutter grown by their sag) and no mesh
    /// vertex above the limit lies in it: the cutter's blocked set over one triangle is convex and
    /// holds the triangle's highest corner, so one that does not meet the boundary but meets
    /// `S(ρ)` lies inside it with that corner.
    pub fn arc_room(
        &self,
        p: Vec2,
        u: Vec2,
        n: Vec2,
        after: bool,
        limit: f64,
    ) -> Result<f64, DropError> {
        let s = if after { 1.0 } else { -1.0 };
        let clear = |rho: f64| -> Result<bool, DropError> {
            if rho <= 0.0 {
                return Ok(true);
            }
            let c = p + n * rho;
            let e = c + u * (s * rho);
            if !self.clear(c, p, limit)? || !self.clear(c, e, limit)? {
                return Ok(false);
            }
            let step = 2.0 * m::acos(1.0 - (ARC_SAG / rho).min(1.0));
            let k = ((m::PI / 2.0) / step.max(1e-6)).ceil().clamp(1.0, 4096.0) as usize;
            let at = |t: f64| {
                let th = m::PI / 2.0 * t;
                c + (n * -m::cos(th) + u * (s * m::sin(th))) * rho
            };
            let mut prev = p;
            for i in 1..=k {
                let q = at(i as f64 / k as f64);
                if self.arc.above_along(prev, q, limit)?.is_some() {
                    return Ok(false);
                }
                prev = q;
            }
            // No triangle's blocked set inside the quarter disc.
            let lo = c - Vec2::new(rho, rho);
            let hi = c + Vec2::new(rho, rho);
            let mut inside = false;
            self.bvh.for_each_in_xy(lo, hi, |_, t| {
                for v in t {
                    if v.z > limit {
                        let r = v.xy() - c;
                        let (alpha, beta) = (-r.dot(n), s * r.dot(u));
                        if alpha >= 0.0 && beta >= 0.0 && r.dot(r) <= rho * rho {
                            inside = true;
                        }
                    }
                }
            });
            Ok(!inside)
        };
        if clear(LEAD_ROOM_MAX)? {
            return Ok(LEAD_ROOM_MAX);
        }
        let (mut lo, mut hi) = (0.0, LEAD_ROOM_MAX);
        for _ in 0..ROOM_STEPS {
            let mid = 0.5 * (lo + hi);
            if clear(mid)? {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Ok(lo)
    }
}
