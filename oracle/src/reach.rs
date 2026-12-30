//! Placements off the cell lattice (docs/oracle.md §2 step 4, "Reach between cell centres";
//! D167, D168): the achievable surface places a cutter at cell centres and holds it back half
//! a cell's diagonal from every cell it might touch, so a hole or slot of the tool's own size,
//! whose axis is no cell centre, reads as unreachable and its floor is excused. Here a
//! placement is a point anywhere in the plane, and whether the cutter fits there is decided
//! against the part's mesh, each wall at its own position and along its own normal: the cutter
//! with its tip at `(p, z)` fits when no part triangle reaches more than the margin
//! `tol.gouge` into it (the depth the gouge check measures, oracle.md §2 step 3b, so a program
//! may cut exactly there) and its axis does not lie inside the part.
//!
//! A placement is found by a pattern search from the leftover cell's centre within the
//! cutter's radius of it: the deepest penetration is lowered by steps along sixteen
//! directions, each step halved when no direction lowers it, down to a sixteenth of the
//! margin. A search that finds no placement proves nothing, and the cell stays excused, so the
//! search may only ever make the surface lower where a placement is shown to fit.
//!
//! **Credit.** A placement credits what the cutter shrunk by the margin reaches from it, so
//! what a program running the tool tangent to a wall leaves (its coordinates rounded, its arcs
//! cut as chords) is never demanded. An exact fit (no part inside the cutter) always credits; a
//! fit within the margin only when no exact fit lies within the cutter's radius of it: a hole a little smaller than the tool, as
//! a tessellated circle is, takes the tool within the margin, while in a corner the cutter
//! also fits exactly a little further out, and the fringe only a placement pushed into both
//! walls reaches is never demanded of a program that runs the tool tangent to them.
//!
//! Source: the drop-cutter view of the achievable surface (a cutter placement and its contact
//! with the part's triangles; Y. Choi and R. Jerard, "Sculptured Surface Machining", 1998,
//! ch. 4), and compass (pattern) search without derivatives (T. Kolda, R. Lewis and
//! V. Torczon, "Optimization by direct search", SIAM Review 45(3), 2003, §3).

use crate::exact::clip;
use crate::exact::depth_shape;
use crate::exact::dist_to_polygon;
use crate::profile::CutterShape;
use crate::solid::Bvh;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Vec3;

/// A cutter's fit against a part: the cutter, made tall enough to hold the part above any tip
/// (its shank taken as its flutes, as the achievable surface does), and the margin.
pub(crate) struct Fit<'a> {
    bvh: &'a Bvh,
    shape: CutterShape,
    radius: f64,
    margin: f64,
    /// The part's highest point: no material lies above it.
    top: f64,
}

impl<'a> Fit<'a> {
    /// `shape` against the part `bvh` whose highest point is `top`, within `margin`.
    pub(crate) fn new(bvh: &'a Bvh, shape: &CutterShape, top: f64, margin: f64) -> Fit<'a> {
        Fit {
            bvh,
            shape: *shape,
            radius: shape.radius(),
            margin,
            top,
        }
    }

    /// The cutter with its flutes reaching from a tip at `z` above the part's top.
    fn tall(&self, z: f64) -> CutterShape {
        let l = (self.top - z).max(0.0) + self.radius + self.margin;
        match self.shape {
            CutterShape::Flat { radius, .. } => CutterShape::Flat {
                radius,
                flute_length: l,
                shank_radius: radius,
            },
            CutterShape::Ball { radius, .. } => CutterShape::Ball {
                radius,
                flute_length: l.max(radius),
                shank_radius: radius,
            },
            CutterShape::Bull { radius, corner, .. } => CutterShape::Bull {
                radius,
                corner,
                flute_length: l.max(corner),
                shank_radius: radius,
            },
            CutterShape::Cone {
                radius, tip, tan, ..
            } => CutterShape::Cone {
                radius,
                tip,
                tan,
                flute_length: l.max((radius - tip) / tan),
                shank_radius: radius,
            },
        }
    }

    /// How far the part reaches into the cutter with its tip at `(p, z)`: the deepest point of
    /// any triangle, as the gouge check measures it (negative or −∞ when none reaches in), and
    /// the triangles read.
    fn penetration(&self, p: [f64; 2], z: f64) -> (f64, u64) {
        let r = self.radius;
        let mut deepest = f64::NEG_INFINITY;
        let mut read = 0u64;
        if let CutterShape::Flat { .. } = self.shape {
            // A flat cutter: a point above `z + margin` lies `r − ρ` inside it, `ρ` its
            // distance from the axis; one below that lies at most the margin inside.
            let floor = z + self.margin;
            let lo = Vec3::new(p[0] - r, p[1] - r, floor);
            let hi = Vec3::new(p[0] + r, p[1] + r, self.top.max(floor));
            self.bvh.for_each_overlapping(lo, hi, |t| {
                read += 1;
                let poly = clip(&t[..], floor, true);
                if poly.is_empty() {
                    return;
                }
                deepest = deepest.max(r - dist_to_polygon(p[0], p[1], &poly));
            });
            return (deepest, read);
        }
        let shape = self.tall(z);
        let tip = Vec3::new(p[0], p[1], z);
        let lo = Vec3::new(p[0] - r, p[1] - r, z);
        let hi = Vec3::new(p[0] + r, p[1] + r, self.top.max(z));
        self.bvh.for_each_overlapping(lo, hi, |t| {
            read += 1;
            deepest = deepest.max(depth_shape(t, tip, &shape));
        });
        (deepest, read)
    }

    /// Whether the cutter fits with its tip at `(p, z)`: no triangle more than the margin
    /// inside it, and its axis outside the part. The triangles read are added to `work`.
    pub(crate) fn fits(&self, p: [f64; 2], z: f64, work: &mut u64) -> bool {
        let (d, read) = self.penetration(p, z);
        *work = work.saturating_add(read);
        d <= self.margin
            && !self
                .bvh
                .inside(Vec3::new(p[0], p[1], z + self.radius / 2.0))
    }

    /// The placement within the cutter's radius of `centre`, searched from `start`, where
    /// the part reaches least into the cutter with its tip at `z`, by pattern search (the
    /// module note): its point and that depth, once the depth is at most `goal` or the step
    /// falls below a sixteenth of the margin. `None` once `budget` (triangles read) runs out,
    /// or once the search comes within its step of a point in `dead`, where an earlier search
    /// at this `z` ended without a fit (from there it would only end there again).
    #[allow(clippy::too_many_arguments)]
    fn minimize(
        &self,
        centre: [f64; 2],
        start: [f64; 2],
        z: f64,
        goal: f64,
        dead: &[[f64; 2]],
        budget: &mut u64,
        cancel: &Cancel,
    ) -> Result<Option<([f64; 2], f64)>, Cancelled> {
        // Sixteen directions, every 22.5°.
        let dirs: Vec<[f64; 2]> = (0..16)
            .map(|k| {
                let a = std::f64::consts::PI * k as f64 / 8.0;
                [pathcraft_geom::m::cos(a), pathcraft_geom::m::sin(a)]
            })
            .collect();
        let r = self.radius;
        let eval = |p: [f64; 2], budget: &mut u64| -> Option<f64> {
            if *budget == 0 {
                return None;
            }
            let (d, read) = self.penetration(p, z);
            *budget = budget.saturating_sub(read.max(1));
            Some(d)
        };
        let mut p = start;
        let Some(mut f) = eval(p, budget) else {
            return Ok(None);
        };
        let mut step = r / 2.0;
        while f > goal && step >= self.margin / 16.0 {
            cancel.check()?;
            let near = |d: &[f64; 2]| {
                let (dx, dy) = (d[0] - p[0], d[1] - p[1]);
                dx * dx + dy * dy <= step * step
            };
            if dead.iter().any(near) {
                return Ok(None);
            }
            let mut best: Option<([f64; 2], f64)> = None;
            for d in &dirs {
                let q = [p[0] + step * d[0], p[1] + step * d[1]];
                let (dx, dy) = (q[0] - centre[0], q[1] - centre[1]);
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let Some(fq) = eval(q, budget) else {
                    return Ok(None);
                };
                if fq < f && best.is_none_or(|(_, b)| fq < b) {
                    best = Some((q, fq));
                }
            }
            match best {
                Some((q, fq)) => {
                    p = q;
                    f = fq;
                }
                None => step /= 2.0,
            }
        }
        Ok(Some((p, f)))
    }

    /// A placement that reaches the cell centre `x` with the tip at `z`, and the radius about
    /// it within which it is credited, or `None` (the module note, "Credit"):
    /// - an exact fit (nothing of the part inside the cutter) within the cutter's radius of
    ///   `x` is credited with the radius less the margin;
    /// - else a fit within the margin within the cutter's radius of `x` is credited with the
    ///   radius less the margin too (it may then not reach `x` itself, but the cells about it),
    ///   but only when no exact fit lies within the cutter's
    ///   radius of it: where one does, the cutter fits the feature, and `x` lies beyond what a
    ///   cutter tangent to its walls reaches (a corner's fringe), which is never demanded.
    ///
    /// A search that ends without a credit joins `dead` (the tip heights' own list).
    pub(crate) fn place(
        &self,
        x: [f64; 2],
        z: f64,
        dead: &mut Vec<[f64; 2]>,
        budget: &mut u64,
        cancel: &Cancel,
    ) -> Result<Option<([f64; 2], f64)>, Cancelled> {
        let r = self.radius;
        if !(r.is_finite() && r > self.margin && self.margin > 0.0) {
            return Ok(None);
        }
        let Some((p, f)) = self.minimize(x, x, z, 0.0, dead, budget, cancel)? else {
            return Ok(None);
        };
        let mut spent = 0u64;
        let credit = if f <= 0.0 && self.fits(p, z, &mut spent) {
            Some((p, r - self.margin))
        } else if f <= self.margin && self.fits(p, z, &mut spent) {
            let exact_near = match self.minimize(p, p, z, 0.0, &[], budget, cancel)? {
                Some((_, f0)) => f0 <= 0.0,
                // Out of budget: nothing is shown, so nothing is credited.
                None => true,
            };
            (!exact_near).then_some((p, r - self.margin))
        } else {
            None
        };
        *budget = budget.saturating_sub(spent);
        if credit.is_none() {
            dead.push(p);
        }
        Ok(credit)
    }
}
