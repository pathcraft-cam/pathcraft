//! The drop-cutter: the lowest cutter location (tool-tip height) along the tool axis at which a
//! flat, ball or bull-nose end mill, or a cone cutter (V-bit, chamfer mill, engraver), touches a
//! triangle mesh without penetrating it.
//!
//! Source: the inverse-tool-offset formulation of cutter-location computation, B. K. Choi and
//! R. B. Jerard, "Sculptured Surface Machining: Theory and Applications" (Kluwer, 1998): with
//! the tip at (x, y, h) the cutter's lower envelope is h + profile(ρ) over the disc of its
//! radius R, so the cutter-location height is the largest `p.z − profile(|p.xy − (x, y)|)` over
//! the mesh points p within the disc. The contact cases and their closed forms are elementary
//! geometry of the profile of [`Cutter::profile`] (the tool crate's `Source:` note); the 1D solve
//! is golden-section search, J. Kiefer, "Sequential minimax search for a maximum" (Proc. AMS 4,
//! 1953), with an error bound from the chord inequalities of a concave function (S. Boyd and
//! L. Vandenberghe, "Convex Optimization" (2004), §3.1).
//!
//! Every supported cutter is a convex solid (a cone cutter's lower envelope is its tip flat of
//! radius a, then its flank rising 1 / tan θ per unit of radius up to its body's radius R), so
//! its profile is a convex function of the offset
//! in the plane and `g(p) = p.z − profile(ρ)` is concave on each triangle (the height is linear
//! there). The maximum of a concave function over the convex set triangle ∩ disc is either the
//! maximiser over the whole disc on the triangle's plane, when it lies inside the triangle
//! (**facet** contact), or on the triangle's boundary: on an edge (**edge** contact) or at a
//! corner (**vertex** contact). When the plane maximiser lies outside the triangle, no point of
//! the disc's rim inside the triangle and off its edges is the maximum: from such a point the
//! segment towards the plane maximiser rises and leaves the triangle through an edge, at a
//! higher value. Per triangle, with the facet's upward
//! unit normal n (|n.xy| = s, uphill direction u = −n.xy / s) and r the corner radius:
//!
//! * facet: the contact lies at radius (R − r) + r·s along u (the rim for a flat end mill,
//!   R·s for a ball), and the tip is the plane's height there minus r·(1 − n.z);
//! * vertex: the tip is v.z − profile(ρ);
//! * edge, flat: the points where the edge crosses the rim (the height is linear along it);
//! * edge, ball: the sphere touches the edge's line where its normal is perpendicular to it, at
//!   t* = t_f + √(R² − d²)·e.z / (|e|·|e.xy|) from the foot t_f of the horizontal distance d;
//! * edge, bull-nose: the torus–line contact has no closed form short of a quartic, so g is
//!   maximised along the edge by golden-section search ([`EDGE_SOLVE_TOL`]);
//! * facet, cone (M5.14): along the uphill direction the plane rises m = s / n.z per unit of
//!   radius and the profile 0 up to a, then 1 / tan θ: `m ρ − profile(ρ)` is largest at the
//!   tip flat's edge ρ = a when m ≤ 1 / tan θ (a facet no steeper than 90° − θ, the flank's
//!   own slope), else at the rim ρ = R;
//! * edge, cone: g along the edge is concave (linear minus a convex function of the distance,
//!   with a kink where the distance passes a), maximised by the same golden-section search.
//!
//! Search: a branch-and-bound walk of the [`Bvh`]. A triangle cannot hold the tip higher than
//! its top corner (every contact height is capped there, which also caps the rounding of the
//! facet's interpolation and the edge solve's upper bound), so a node whose box tops out below
//! the best height so far is skipped. The result is the maximum over every triangle, ties broken
//! by the lowest triangle index and then the contact order vertex, edge, facet; maxima are exact
//! in floating point, so the walk order cannot change it, and the linear scan gives the
//! identical answer.
//!
//! Tool axis: the cutter drops along its axis, any unit vector (M7.9). +Z works on the mesh as
//! it is; every other axis works in an orthonormal frame whose third axis is the tool axis, the
//! same search on the triangles' coordinates in that frame ([`axis`]). [`DropCutter::above_along`]
//! implements +Z only and returns `unsupported_axis_mode` for any other axis (golden rule 7).

mod along;
mod axis;

pub use along::Above;

use crate::Bvh;
use crate::bvh::MAX_COORD;
use pathcraft_geom::Aabb3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_tool::Cutter;
use std::fmt;

/// The edge solve's tolerance (mm), for the bull-nose and the cone kinds: the height it returns
/// lies at or above the exact edge contact (the cutter never penetrates the edge) and at most
/// this much above it.
pub const EDGE_SOLVE_TOL: f64 = 1e-7;

/// Golden-section steps before the bull-nose edge solve stops; the bracket is down to rounding
/// long before (0.618^80 ≈ 2e-17 of the edge).
const MAX_EDGE_STEPS: usize = 80;

/// Where the cutter touches the triangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContactKind {
    /// At corner `k`.
    Vertex(u8),
    /// On edge `k`, from corner `k` to corner `(k + 1) % 3`.
    Edge(u8),
    /// Inside the triangle.
    Facet,
}

/// A cutter location.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// The tool tip, on the drop line.
    pub tip: Vec3,
    /// The point of the mesh the cutter touches. Its height is `tip.z + profile(ρ)` (within
    /// rounding, and within [`EDGE_SOLVE_TOL`] below that for an edge contact of a bull-nose or
    /// a cone).
    pub point: Vec3,
    /// The touched triangle's index in the mesh.
    pub triangle: usize,
    pub kind: ContactKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DropError {
    /// A use of the drop-cutter that implements the tool axis +Z only (here
    /// [`DropCutter::above_along`]; callers that read `tip.z` return it too) asked for this
    /// axis.
    UnsupportedAxis { axis: Vec3 },
    /// The cutter has no valid shape (a diameter not finite and above 0, a bull-nose corner
    /// radius outside 0 < r < d/2, a cone's angle outside 0 to 180° or its tip not narrower than
    /// its body, a size beyond the index's coordinate range).
    InvalidCutter { message: String },
    /// A cutter kind the drop-cutter does not model (`kind` is the cutter's
    /// [`Cutter::kind_name`]): the thread mill, whose teeth overhang its neck, so the space
    /// above its lower envelope is not all tool ([`Cutter::is_undercut`]).
    UnsupportedCutter { kind: &'static str },
    /// Query point `index` (0 for a single query) is NaN, infinite or beyond ±[`MAX_COORD`].
    BadPoint { index: usize },
    /// A computed height was not finite (a bug: the coordinate caps exclude overflow).
    Numerical { triangle: usize },
}

impl DropError {
    /// The diagnostic code (architecture §13).
    pub fn code(&self) -> &'static str {
        match self {
            DropError::UnsupportedAxis { .. } => "unsupported_axis_mode",
            DropError::UnsupportedCutter { .. } => "unsupported",
            DropError::InvalidCutter { .. } | DropError::BadPoint { .. } => "invalid_value",
            DropError::Numerical { .. } => "internal",
        }
    }
}

impl fmt::Display for DropError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DropError::UnsupportedAxis { axis } => write!(
                f,
                "this use of the drop-cutter works along the tool axis +Z only in this build, \
                 not {axis}"
            ),
            DropError::InvalidCutter { message } => write!(f, "drop-cutter: {message}"),
            DropError::UnsupportedCutter { kind } => {
                write!(f, "the drop-cutter does not model a cutter of kind {kind}")
            }
            DropError::BadPoint { index } => write!(
                f,
                "drop-cutter query point {index} is not finite or lies beyond ±{MAX_COORD} mm"
            ),
            DropError::Numerical { triangle } => write!(
                f,
                "drop-cutter: a height at triangle {triangle} was not finite (internal error)"
            ),
        }
    }
}

impl std::error::Error for DropError {}

/// A cutter over an indexed mesh, ready for queries.
#[derive(Debug, Clone, Copy)]
pub struct DropCutter<'a> {
    bvh: &'a Bvh,
    cutter: Cutter,
    /// R: the cutting radius.
    big_r: f64,
    /// r: the corner radius (0 flat, R ball; 0 for a cone, whose facet contact is its own).
    corner: f64,
    /// A cone cutter's tip-flat radius a and its flank's rise per unit of radius, 1 / tan θ.
    cone: Option<(f64, f64)>,
    /// The tool axis the cutter drops along.
    axis: UnitVec3,
    /// The frame of an axis other than +Z; `None` for +Z, which works on the mesh as it is.
    frame: Option<axis::Frame>,
}

/// One triangle's best contact.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cand {
    z: f64,
    point: Vec3,
    kind: ContactKind,
}

impl<'a> DropCutter<'a> {
    /// Checks the cutter and the axis once for every query. The cutter drops along `axis`
    /// (tip towards spindle): it comes from far along `axis` and moves against it.
    pub fn new(bvh: &'a Bvh, cutter: &Cutter, axis: UnitVec3) -> Result<Self, DropError> {
        let frame = (axis != UnitVec3::Z).then(|| axis::Frame::new(axis));
        let bad = |message: String| Err(DropError::InvalidCutter { message });
        let d = cutter.diameter();
        if !(d.is_finite() && d > 0.0 && d <= MAX_COORD) {
            return bad(format!(
                "the cutter diameter must be a finite number above 0 and at most {MAX_COORD} mm, is {d}"
            ));
        }
        let big_r = d / 2.0;
        let corner = match *cutter {
            Cutter::Flat { .. } => 0.0,
            Cutter::Ball { .. } => big_r,
            Cutter::Bull { r, .. } => {
                if !(r.is_finite() && r > 0.0 && r < big_r) {
                    return bad(format!(
                        "a bull-nose corner radius must lie above 0 and below d/2 = {big_r}, is {r}"
                    ));
                }
                r
            }
            // A drill's point is a cone from a sharp tip, as a V-bit's.
            Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::Drill { .. } => 0.0,
            // A drop along the axis finds where the lower envelope first touches; the thread
            // mill's neck is narrower than its teeth, so what the envelope clears is not what
            // the tool clears (the `thread` operation, roadmap M5.44, models it).
            Cutter::ThreadMill { .. } => {
                return Err(DropError::UnsupportedCutter {
                    kind: cutter.kind_name(),
                });
            }
        };
        // A drill's point is a cone of its `point_angle` from a sharp tip; the cone kinds give
        // theirs by their angle and tip.
        let cone_data = match *cutter {
            Cutter::Drill { point_angle, .. } => Some((point_angle, 0.0)),
            _ => cutter.included_angle().zip(cutter.tip_diameter()),
        };
        let cone = match cone_data {
            Some((angle, tip)) => {
                let half = pathcraft_geom::m::deg_to_rad(angle / 2.0);
                let rise = 1.0 / pathcraft_geom::m::tan(half);
                let a = tip / 2.0;
                // The tool crate's own checks: an angle above 0 and below 180°, a tip flat
                // narrower than the body (its profile is `None` otherwise).
                if !(angle > 0.0 && angle < 180.0 && rise.is_finite() && rise > 0.0)
                    || !(a.is_finite() && a >= 0.0 && a < big_r)
                    || cutter.profile(big_r).is_none()
                {
                    return bad(format!(
                        "a cone cutter needs an included angle above 0 and below 180° and a tip \
                         narrower than its body (d = {d}), has {angle}° and tip {tip}"
                    ));
                }
                Some((a, rise))
            }
            _ => None,
        };
        Ok(DropCutter {
            bvh,
            cutter: *cutter,
            big_r,
            corner,
            cone,
            axis,
            frame,
        })
    }

    /// The cutter location on the drop line through `at` along the tool axis (for +Z: above
    /// `at.x`, `at.y`; `at.z` is not used; for any axis, `at`'s component along it is not used).
    /// `None` when no triangle lies within the cutter's radius of the line. The contact's tip
    /// lies on the line; along +Z it is `at` with the height as its z.
    pub fn drop_at(&self, at: Vec3) -> Result<Option<Contact>, DropError> {
        self.drop_one(at, 0, true)
    }

    /// [`DropCutter::drop_at`] for each point, in order.
    pub fn drop_many(&self, points: &[Vec3]) -> Result<Vec<Option<Contact>>, DropError> {
        points
            .iter()
            .enumerate()
            .map(|(i, &p)| self.drop_one(p, i, true))
            .collect()
    }

    /// The same answer by a scan over every triangle, without the index's pruning (tests).
    #[cfg(test)]
    pub(crate) fn drop_at_linear(&self, at: Vec3) -> Result<Option<Contact>, DropError> {
        self.drop_one(at, 0, false)
    }

    fn drop_one(
        &self,
        at: Vec3,
        index: usize,
        indexed: bool,
    ) -> Result<Option<Contact>, DropError> {
        self.drop_counted(at, index, indexed).map(|(k, _)| k)
    }

    /// [`DropCutter::drop_at`] with the number of triangles the walk visited (tests).
    #[cfg(test)]
    pub(crate) fn drop_at_counted(&self, at: Vec3) -> Result<(Option<Contact>, usize), DropError> {
        self.drop_counted(at, 0, true)
    }

    /// The drop and the number of triangles visited.
    fn drop_counted(
        &self,
        at: Vec3,
        index: usize,
        indexed: bool,
    ) -> Result<(Option<Contact>, usize), DropError> {
        if let Some(frame) = &self.frame {
            return self.drop_one_along(frame, at, index, indexed);
        }
        if !(at.is_finite() && at.x.abs() <= MAX_COORD && at.y.abs() <= MAX_COORD) {
            return Err(DropError::BadPoint { index });
        }
        let c = Vec2::new(at.x, at.y);
        let (lo, hi) = (
            Vec2::new(c.x - self.big_r, c.y - self.big_r),
            Vec2::new(c.x + self.big_r, c.y + self.big_r),
        );
        let reaches =
            |b: &Aabb3| b.min.x <= hi.x && b.max.x >= lo.x && b.min.y <= hi.y && b.max.y >= lo.y;
        let (best, visited) = self.walk(
            indexed,
            reaches,
            |b| b.max.z,
            |id, t, best| self.consider(c, id, t, best),
        )?;
        let contact = best.map(|(cand, id)| Contact {
            tip: Vec3::new(at.x, at.y, cand.z),
            point: cand.point,
            triangle: id,
            kind: cand.kind,
        });
        Ok((contact, visited))
    }

    /// The search every axis shares: with `indexed`, a branch-and-bound walk of the index that
    /// visits a node's triangles only when `reaches` holds for its box and the box's `top` (the
    /// highest coordinate along the tool axis of any point in it) is not below the best height
    /// so far, the higher child first, so ties are still visited; else a scan of every
    /// triangle in index order. `visit` folds a triangle into the best contact. Returns the
    /// best and the number of triangles visited.
    fn walk(
        &self,
        indexed: bool,
        reaches: impl Fn(&Aabb3) -> bool,
        top: impl Fn(&Aabb3) -> f64,
        mut visit: impl FnMut(usize, &[Vec3; 3], &mut Option<(Cand, usize)>) -> Result<(), DropError>,
    ) -> Result<(Option<(Cand, usize)>, usize), DropError> {
        let mut best: Option<(Cand, usize)> = None;
        let mut visited = 0usize;
        if indexed {
            let nodes = &self.bvh.nodes;
            let top_of = |k: usize| nodes.get(k).map_or(f64::NEG_INFINITY, |n| top(&n.bbox));
            let mut stack = vec![0usize];
            while let Some(i) = stack.pop() {
                let Some(n) = nodes.get(i) else {
                    continue;
                };
                if !reaches(&n.bbox) || best.is_some_and(|(b, _)| top(&n.bbox) < b.z) {
                    continue;
                }
                if n.count == 0 {
                    let Some(r) = n.first.checked_add(1) else {
                        continue;
                    };
                    let l = n.first;
                    let (first, second) = if top_of(l) >= top_of(r) {
                        (l, r)
                    } else {
                        (r, l)
                    };
                    stack.push(second);
                    stack.push(first);
                    continue;
                }
                for s in n.first..n.first.saturating_add(n.count) {
                    if let (Some(t), Some(&id)) = (self.bvh.tris.get(s), self.bvh.ids.get(s)) {
                        visited = visited.saturating_add(1);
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
                visited = visited.saturating_add(1);
                visit(id, t, &mut best)?;
            }
        }
        Ok((best, visited))
    }

    /// Folds triangle `id` into the best contact so far.
    fn consider(
        &self,
        c: Vec2,
        id: usize,
        t: &[Vec3; 3],
        best: &mut Option<(Cand, usize)>,
    ) -> Result<(), DropError> {
        let floor = best.map_or(f64::NEG_INFINITY, |(b, _)| b.z);
        let numerical = DropError::Numerical { triangle: id };
        let Some(cand) = self
            .triangle(c, t, floor)
            .map_err(|Bad| numerical.clone())?
        else {
            return Ok(());
        };
        if !(cand.z.is_finite() && cand.point.is_finite()) {
            return Err(numerical);
        }
        if best.is_none_or(|(b, bid)| beats(&cand, id, &b, bid)) {
            *best = Some((cand, id));
        }
        Ok(())
    }

    /// Height of the lower envelope above the tip at radius `rho`, which the callers keep
    /// within the radius up to rounding (clamped here).
    fn profile(&self, rho: f64) -> Result<f64, Bad> {
        self.cutter.profile(rho.clamp(0.0, self.big_r)).ok_or(Bad)
    }

    /// The best contact with triangle `t` for the tip above `c`, ignoring contacts whose height
    /// is certainly below `floor` (they cannot win or tie).
    fn triangle(&self, c: Vec2, t: &[Vec3; 3], floor: f64) -> Result<Option<Cand>, Bad> {
        let [t0, t1, t2] = *t;
        if t0.z.max(t1.z).max(t2.z) < floor {
            return Ok(None);
        }
        let mut best: Option<Cand> = None;
        let mut offer = |cand: Cand| {
            if best.is_none_or(|b| cand.z > b.z || (cand.z == b.z && cand.kind < b.kind)) {
                best = Some(cand);
            }
        };
        if let Some(cand) = self.facet(c, t)? {
            offer(cand);
        }
        for (k, (a, b)) in [(0u8, (t0, t1)), (1, (t1, t2)), (2, (t2, t0))] {
            if a.z.max(b.z) < floor {
                continue;
            }
            if let Some(cand) = self.edge(c, a, b, ContactKind::Edge(k), floor)? {
                offer(cand);
            }
        }
        for (k, v) in [(0u8, t0), (1, t1), (2, t2)] {
            let rho = (Vec2::new(v.x, v.y) - c).length();
            if rho <= self.big_r && v.z >= floor {
                offer(Cand {
                    z: v.z - self.profile(rho)?,
                    point: v,
                    kind: ContactKind::Vertex(k),
                });
            }
        }
        Ok(best)
    }

    /// Facet contact: where the cutter touches the triangle's plane, if inside the triangle.
    fn facet(&self, c: Vec2, t: &[Vec3; 3]) -> Result<Option<Cand>, Bad> {
        let [t0, t1, t2] = *t;
        let n = (t1 - t0).cross(t2 - t0);
        let len = n.length();
        if len == 0.0 || n.z == 0.0 {
            // A degenerate or vertical triangle: its edges and corners hold every contact.
            return Ok(None);
        }
        let n = if n.z < 0.0 { -n } else { n } * (1.0 / len);
        let s = Vec2::new(n.x, n.y).length();
        let r = self.corner;
        // How far uphill from the axis the cutter touches the plane.
        let along = match self.cone {
            // The tip flat's edge, or the rim on a facet steeper than the flank.
            Some((a, rise)) => {
                if s > rise * n.z {
                    self.big_r
                } else {
                    a
                }
            }
            None => (self.big_r - r) + r * s,
        };
        let q = if s == 0.0 {
            c
        } else {
            c + Vec2::new(-n.x, -n.y) * (along / s)
        };
        // Barycentric coordinates in the plane; the height interpolates the corners, so it
        // stays within their range however steep the triangle is.
        let (p0, p1, p2) = (
            Vec2::new(t0.x, t0.y),
            Vec2::new(t1.x, t1.y),
            Vec2::new(t2.x, t2.y),
        );
        let area = (p1 - p0).cross(p2 - p0);
        if area == 0.0 {
            return Ok(None);
        }
        let l0 = (p1 - q).cross(p2 - q) / area;
        let l1 = (p2 - q).cross(p0 - q) / area;
        let l2 = (p0 - q).cross(p1 - q) / area;
        if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
            return Ok(None);
        }
        let z = (l0 * t0.z + l1 * t1.z + l2 * t2.z) / (l0 + l1 + l2);
        let z = z.clamp(t0.z.min(t1.z).min(t2.z), t0.z.max(t1.z).max(t2.z));
        let below = match self.cone {
            // The profile at the contact's radius (0 on a level facet, where q is the axis).
            Some(_) => self.profile((q - c).length())?,
            None => r * (1.0 - n.z),
        };
        Ok(Some(Cand {
            z: z - below,
            point: Vec3::new(q.x, q.y, z),
            kind: ContactKind::Facet,
        }))
    }

    /// Edge contact strictly between `a` and `b` (their ends are the vertex contacts), unless it
    /// certainly lies below `floor`.
    fn edge(
        &self,
        c: Vec2,
        a: Vec3,
        b: Vec3,
        kind: ContactKind,
        floor: f64,
    ) -> Result<Option<Cand>, Bad> {
        let e = b - a;
        let exy = Vec2::new(e.x, e.y);
        let l2 = exy.dot(exy);
        if l2 == 0.0 {
            // Vertical or zero-length: the upper corner is the contact.
            return Ok(None);
        }
        let big_r = self.big_r;
        let w = Vec2::new(a.x, a.y) - c;
        let tf = -w.dot(exy) / l2;
        let d = (w + exy * tf).length();
        if d > big_r {
            return Ok(None);
        }
        // Half the chord the rim cuts from the edge's line, and the same in edge parameter.
        let chord = ((big_r - d) * (big_r + d)).max(0.0).sqrt();
        let half = chord / l2.sqrt();
        let at = |t: f64| a + e * t;
        let g = |t: f64| -> Result<f64, Bad> {
            let p = at(t);
            Ok(p.z - self.profile((Vec2::new(p.x, p.y) - c).length())?)
        };
        // No edge contact lies above the higher end of the part inside the disc less the
        // profile at the line's closest approach; the cap keeps rounding and the bull-nose
        // solve's bound from passing it, which the pruning here and in the search relies on.
        let (lo, hi) = ((tf - half).max(0.0), (tf + half).min(1.0));
        if lo > hi {
            return Ok(None);
        }
        let top = (at(lo).z.max(at(hi).z) - self.profile(d)?).min(a.z.max(b.z));
        if top < floor {
            return Ok(None);
        }
        let cand = match self.cutter {
            Cutter::Flat { .. } => {
                // The height is linear along the edge: the higher rim crossing on the segment.
                let mut best: Option<Cand> = None;
                for t in [tf - half, tf + half] {
                    if (0.0..=1.0).contains(&t) {
                        let p = at(t);
                        if best.is_none_or(|b| p.z > b.z) {
                            best = Some(Cand {
                                z: p.z,
                                point: p,
                                kind,
                            });
                        }
                    }
                }
                best
            }
            Cutter::Ball { .. } => {
                let t = tf + chord * e.z / (e.length() * l2.sqrt());
                if !(0.0..=1.0).contains(&t) {
                    return Ok(None);
                }
                Some(Cand {
                    z: g(t)?,
                    point: at(t),
                    kind,
                })
            }
            // g is concave along the edge, without a closed form worth its cases for these.
            Cutter::Bull { .. }
            | Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::Drill { .. } => {
                let (t, upper) = max_concave(lo, hi, g)?;
                Some(Cand {
                    z: upper,
                    point: at(t),
                    kind,
                })
            }
            // Refused by `DropCutter::new`; an error, never a contact, should one get here.
            Cutter::ThreadMill { .. } => return Err(Bad),
        };
        Ok(cand.map(|c| Cand {
            z: c.z.min(top),
            ..c
        }))
    }
}

/// A failed profile evaluation inside a triangle's tests; the caller names the triangle.
#[derive(Debug, Clone, Copy)]
struct Bad;

/// The higher contact wins; at equal height the lower triangle index, then the contact order.
fn beats(a: &Cand, aid: usize, b: &Cand, bid: usize) -> bool {
    a.z > b.z || (a.z == b.z && (aid < bid || (aid == bid && a.kind < b.kind)))
}

/// Maximises a concave `g` on `[lo, hi]` by golden-section search. Returns the best point found
/// and an upper bound on the maximum that exceeds `g` there by at most [`EDGE_SOLVE_TOL`]
/// (or by rounding, once the bracket can shrink no further).
///
/// The bound: with evaluated points p₀ < p₁ < p₂ < p₃ bracketing the maximiser, concavity puts
/// `g` on each interval below the extension of the neighbouring chords, so the interval's
/// maximum is at most the smaller of those lines' values at its ends.
fn max_concave(lo: f64, hi: f64, g: impl Fn(f64) -> Result<f64, Bad>) -> Result<(f64, f64), Bad> {
    const INV_PHI: f64 = 0.618_033_988_749_894_8;
    let (mut a, mut b) = (lo, hi);
    let (mut fa, mut fb) = (g(a)?, g(b)?);
    if b - a <= 0.0 {
        return Ok(if fa >= fb { (a, fa) } else { (b, fb) });
    }
    let mut x1 = b - INV_PHI * (b - a);
    let mut x2 = a + INV_PHI * (b - a);
    let (mut f1, mut f2) = (g(x1)?, g(x2)?);
    let mut steps = 0;
    loop {
        let pts = [(a, fa), (x1, f1), (x2, f2), (b, fb)];
        let (bt, bf) =
            pts.iter().copied().fold(
                (a, f64::NEG_INFINITY),
                |acc, p| {
                    if p.1 > acc.1 { p } else { acc }
                },
            );
        let upper = chord_bound(&pts).max(bf);
        let tiny = b - a <= 4.0 * f64::EPSILON * a.abs().max(b.abs()).max(1.0);
        if upper - bf <= EDGE_SOLVE_TOL || tiny || steps >= MAX_EDGE_STEPS {
            return Ok((bt, upper));
        }
        steps += 1;
        if f1 >= f2 {
            (b, fb) = (x2, f2);
            (x2, f2) = (x1, f1);
            x1 = b - INV_PHI * (b - a);
            f1 = g(x1)?;
        } else {
            (a, fa) = (x1, f1);
            (x1, f1) = (x2, f2);
            x2 = a + INV_PHI * (b - a);
            f2 = g(x2)?;
        }
    }
}

/// The largest value a concave function through the four points can take between the first and
/// the last; see [`max_concave`]. Points out of order (rounding at the end of the search) fall
/// back to the plain maximum, which the search returns once the bracket is that small anyway.
fn chord_bound(p: &[(f64, f64); 4]) -> f64 {
    let [(t0, g0), (t1, g1), (t2, g2), (t3, g3)] = *p;
    let max = g0.max(g1).max(g2).max(g3);
    if !(t0 < t1 && t1 < t2 && t2 < t3) {
        return max;
    }
    let s01 = (g1 - g0) / (t1 - t0);
    let s12 = (g2 - g1) / (t2 - t1);
    let s23 = (g3 - g2) / (t3 - t2);
    // Interval 0 from the chord 1–2 extended left, interval 2 from it extended right, interval
    // 1 from the outer chords extended inwards.
    let i0 = g1 + (-s12 * (t1 - t0)).max(0.0);
    let i2 = g2 + (s12 * (t3 - t2)).max(0.0);
    let from_left = g1 + (s01 * (t2 - t1)).max(0.0);
    let from_right = g2 + (-s23 * (t2 - t1)).max(0.0);
    i0.max(from_left.min(from_right)).max(i2).max(max)
}

#[cfg(test)]
mod tests;
