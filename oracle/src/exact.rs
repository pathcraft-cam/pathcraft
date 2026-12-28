//! The exact part check (docs/oracle.md §2 step 3b): how deep a feed move's swept cutter
//! reaches into the part solid, measured without the heightmap grid.
//!
//! Two cases cover a gouge:
//! * **The cutter crosses the part surface.** Per triangle `T` and position `t` along the move,
//!   `g(t) = max_{y∈T} min(R − |y_xy − c(t)|, y_z − z(t), z(t) + L − y_z)` is how deep a point
//!   of the part surface lies inside the cutter (a cylinder of radius `R` from the tip `z(t)` up
//!   to the flute length `L`). The expression is jointly concave in `(y, t)` because the cutter
//!   translates along a line, so `g` is concave in `t`: per triangle a 1-D convex problem,
//!   solved by golden-section search on `t` to 1e-7 mm of tip travel, with `g(t)` itself found
//!   by bisection on the depth `r` (feasibility: the triangle clipped to the slab
//!   `[z + r, z + L − r]` comes within `R − r` of the axis). A BVH limits the candidates to
//!   triangles that meet the swept cutter's box shrunk by `tol.gouge`.
//! * **The cutter lies wholly inside the part.** A point-in-solid test of the tip at the
//!   move's start (and end) finds it; the depth is the tip's distance to the surface.
//!
//! A cone cutter (V-bit, chamfer mill, engraver) is a convex solid of revolution whose section
//! is a convex polygon: tip flat, flank, side and flute top. A point's depth in it is the
//! smallest of its distances to those edges' lines in its meridian plane,
//! `min(z, (a − r) cos θ + z sin θ, R − r, L − z)` (`z` above the tip, `r` from the axis, `a`
//! the tip radius, `θ` the half angle): concave, so the same golden-section and bisection apply. The cone shrunk by a
//! depth `d` (every point at least `d` inside) is again such a solid, the hull of up to three
//! coaxial discs, and the feasibility test asks GJK whether the triangle meets it.
//!
//! Source: golden-section search, J. Kiefer, "Sequential minimax search for a maximum", Proc.
//! AMS 4 (1953); concavity of partial maxima, S. Boyd and L. Vandenberghe, "Convex
//! Optimization" (2004), §3.2.5; polygon clipping, I. E. Sutherland and G. W. Hodgman,
//! "Reentrant polygon clipping", CACM 17(1), 1974; the point tests in [`crate::solid`].

use crate::fk::PoseSegment;
use crate::heightmap::Unsupported;
use crate::heightmap::require_z;
use crate::holder::Frustum;
use crate::profile::Cone;
use crate::profile::CutterShape;
use crate::solid::Bvh;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// The deepest point of a gouge found by the exact check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExactGouge {
    pub depth: f64,
    /// The tool tip where the depth occurs.
    pub at: Vec3,
    /// `true` when found by the point-in-solid case.
    pub inside: bool,
}

/// The part prepared for the exact check.
#[derive(Debug, Clone)]
pub struct ExactPart {
    bvh: Bvh,
}

const GOLDEN_STEPS: usize = 120;
const BISECT_STEPS: usize = 80;

/// Halvings per side when a swept piece's contact is located in a rapid's box: 2^-40 of the
/// box's side, below 1e-7 mm on a 1e5 mm move. A place for the finding, not a tolerance.
const LOCATE_STEPS: usize = 40;
const T_ACCURACY_MM: f64 = 1e-7;

impl ExactPart {
    /// Build for a closed mesh (the caller checks closedness first).
    pub fn new(mesh: &Mesh) -> ExactPart {
        ExactPart {
            bvh: Bvh::new(mesh),
        }
    }

    pub fn bvh(&self) -> &Bvh {
        &self.bvh
    }

    /// The deepest reach of the cutter into the part along `seg`, if it exceeds `tol`.
    ///
    /// It gives what [`ExactPart::gouge_reference`] gives and leaves out only triangles the
    /// cutter cannot enter by more than `tol` anywhere along the move ([`out_of_reach`]), whose
    /// depth the reference computes and then discards.
    pub fn gouge(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        tol: f64,
    ) -> Result<Option<ExactGouge>, Unsupported> {
        self.gouge_with(cutter, seg, tol, true)
    }

    /// [`ExactPart::gouge`] with the depth of every triangle in the swept cutter's box
    /// computed: the reference the tests hold `gouge` to.
    pub fn gouge_reference(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        tol: f64,
    ) -> Result<Option<ExactGouge>, Unsupported> {
        self.gouge_with(cutter, seg, tol, false)
    }

    fn gouge_with(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        tol: f64,
        prune: bool,
    ) -> Result<Option<ExactGouge>, Unsupported> {
        require_z(seg)?;
        let (a, b) = (seg.from.p, seg.to.p);
        let (r, l) = (cutter.radius(), cutter.flute_length());
        let mut best: Option<ExactGouge> = None;
        let mut take = |g: ExactGouge| {
            if g.depth > tol && best.is_none_or(|b| g.depth > b.depth) {
                best = Some(g);
            }
        };
        // Case 1: triangles inside the swept cutter's box shrunk by `tol`.
        let min = Vec3::new(
            a.x.min(b.x) - r + tol,
            a.y.min(b.y) - r + tol,
            a.z.min(b.z) + tol,
        );
        let max = Vec3::new(
            a.x.max(b.x) + r - tol,
            a.y.max(b.y) + r - tol,
            a.z.max(b.z) + l - tol,
        );
        if min.x <= max.x && min.y <= max.y && min.z <= max.z {
            self.bvh.for_each_overlapping(min, max, |tri| {
                if prune && out_of_reach(tri, a, b, cutter, tol) {
                    return;
                }
                let (t, d) = match cutter {
                    CutterShape::Flat { .. } => {
                        max_along(a, b, &|c: Vec3| depth_static(tri, c, r, l))
                    }
                    CutterShape::Cone { .. } => {
                        max_along(a, b, &|c: Vec3| depth_cone(tri, c, cutter))
                    }
                    CutterShape::Ball { .. } | CutterShape::Bull { .. } => {
                        max_along(a, b, &|c: Vec3| depth_shape(tri, c, cutter))
                    }
                };
                take(ExactGouge {
                    depth: d,
                    at: a + (b - a) * t,
                    inside: false,
                });
            });
        }
        // Case 2: the tip inside the solid.
        for p in [a, b] {
            let d = self.bvh.distance(p);
            if d > tol && self.bvh.inside(p) {
                take(ExactGouge {
                    depth: d,
                    at: p,
                    inside: true,
                });
            }
        }
        Ok(best)
    }

    /// The deepest reach of a holder or shank piece (M6.9, [`crate::holder`]) into the solid
    /// while the tip moves along `seg` (tool axis +Z; the caller turns the frame), if it exceeds
    /// `tol`. As [`ExactPart::gouge`]: per triangle in the swept piece's box, the depth by
    /// bisection on the shrunk piece (two discs, GJK) and golden section along the move; and
    /// the piece wholly inside the solid, found at its axis point at the move's start.
    pub(crate) fn piece_contact(
        &self,
        piece: &Frustum,
        seg: &PoseSegment,
        tol: f64,
    ) -> Result<Option<ExactGouge>, Unsupported> {
        require_z(seg)?;
        let (a, b) = (seg.from.p, seg.to.p);
        let r = piece.rmax();
        let mut best: Option<ExactGouge> = None;
        let min = Vec3::new(
            a.x.min(b.x) - r + tol,
            a.y.min(b.y) - r + tol,
            a.z.min(b.z) + piece.z0 + tol,
        );
        let max = Vec3::new(
            a.x.max(b.x) + r - tol,
            a.y.max(b.y) + r - tol,
            a.z.max(b.z) + piece.z1 - tol,
        );
        if min.x <= max.x && min.y <= max.y && min.z <= max.z {
            let (lo_tip, hi_tip) = (a.min(b), a.max(b));
            self.bvh.for_each_overlapping(min, max, |tri| {
                // A triangle that cannot reach deeper than the tolerance, or than the deepest
                // found so far, by more than the search's own accuracy is not searched (#276).
                // The search can read a triangle a few 1e-9 mm deeper than it is (the GJK
                // tolerance); the margin keeps every triangle it could read past the
                // tolerance, so the verdict is the same, and the reported depth stays within
                // that accuracy.
                let bound = piece_bound(tri, piece, lo_tip, hi_tip) + T_ACCURACY_MM;
                let floor = best.map_or(tol, |w| w.depth.max(tol) + T_ACCURACY_MM);
                if bound <= floor {
                    return;
                }
                let (t, d) = max_along(a, b, &|c: Vec3| depth_frustum(tri, c, piece));
                if d > tol && best.is_none_or(|w| d > w.depth) {
                    best = Some(ExactGouge {
                        depth: d,
                        at: a + (b - a) * t,
                        inside: false,
                    });
                }
            });
        }
        let mut take = |g: ExactGouge| {
            if g.depth > tol && best.is_none_or(|b| g.depth > b.depth) {
                best = Some(g);
            }
        };
        let mid = a + Vec3::new(
            0.0,
            0.0,
            0.5 * (piece.z0 + piece.z1.min(piece.z0 + 2.0 * r)),
        );
        let d = self.bvh.distance(mid);
        if d > tol && self.bvh.inside(mid) {
            take(ExactGouge {
                depth: d.min(piece.rmax()),
                at: a,
                inside: true,
            });
        }
        Ok(best)
    }

    /// [`ExactPart::piece_contact`] for a rapid: the tip anywhere in the parallelepiped whose
    /// eight `corners` are given in the order of their bits (`corners[m]` with bit `k` of `m`
    /// set lies along the `k`-th side), tool axis +Z (the caller turns the frame). Per triangle
    /// in the swept piece's box, the depth by bisection on the shrunk piece swept over the box
    /// ([`depth_frustum_hull`]); the place is a tip in the box where the triangle reaches that
    /// deep. And the piece wholly inside the solid, found at `corners[0]`. The deepest reach
    /// over the box, which an edge sweep misses on a narrowing stack or one with gaps (review of
    /// #605, B2).
    pub(crate) fn piece_contact_box(
        &self,
        piece: &Frustum,
        corners: &[Vec3; 8],
        tol: f64,
    ) -> Option<ExactGouge> {
        let r = piece.rmax();
        let o = corners[0];
        let e = [corners[1] - o, corners[2] - o, corners[4] - o];
        let (mut min, mut max) = (o, o);
        for c in corners {
            min = Vec3::new(min.x.min(c.x), min.y.min(c.y), min.z.min(c.z));
            max = Vec3::new(max.x.max(c.x), max.y.max(c.y), max.z.max(c.z));
        }
        let mut best: Option<(f64, [Vec3; 3])> = None;
        let qmin = Vec3::new(min.x - r + tol, min.y - r + tol, min.z + piece.z0 + tol);
        let qmax = Vec3::new(max.x + r - tol, max.y + r - tol, max.z + piece.z1 - tol);
        if qmin.x <= qmax.x && qmin.y <= qmax.y && qmin.z <= qmax.z {
            self.bvh.for_each_overlapping(qmin, qmax, |tri| {
                let d = depth_frustum_hull(tri, corners, piece);
                if d > tol && best.is_none_or(|(b, _)| d > b) {
                    best = Some((d, *tri));
                }
            });
        }
        let mut out = best.map(|(d, tri)| ExactGouge {
            depth: d,
            at: locate_in_box(&tri, piece, d, o, e),
            inside: false,
        });
        let mid = o + Vec3::new(
            0.0,
            0.0,
            0.5 * (piece.z0 + piece.z1.min(piece.z0 + 2.0 * r)),
        );
        let d = self.bvh.distance(mid);
        if d > tol && self.bvh.inside(mid) {
            let g = ExactGouge {
                depth: d.min(r),
                at: o,
                inside: true,
            };
            if out.is_none_or(|b| g.depth > b.depth) {
                out = Some(g);
            }
        }
        out
    }

    /// The opening at one XY (oracle.md §2, "Opening at one XY"): the lowest tip height at
    /// which the cutter, its axis +Z through `(x, y)`, touches the part's surface without
    /// entering it. The cutter is its profile continued upward without end by the cylinder of
    /// its radius (flute length and shank do not limit it). `None` when no triangle lies within
    /// the radius of `(x, y)`.
    ///
    /// Computed without the heightmap and without `pathcraft-mesh`'s drop-cutter: per
    /// triangle in reach, bisection on the tip height `z` (to 1e-9 mm) of "the cutter at `z`
    /// meets the triangle", which holds exactly for `z` up to the triangle's contact height
    /// because the cutter only grows as it descends. A ball or bull-nose cutter meets it when
    /// the triangle comes within `ρ` of the core ([`depth_shape`]; GJK), a flat end mill when
    /// the triangle clipped to `z ≥ tip` comes within `R` of the axis, a cone cutter when GJK
    /// finds the triangle meeting the cone continued by its body ([`ConeBody`]). An undecided
    /// GJK counts as a meeting, which can only raise the opening.
    pub fn opening(
        &self,
        cutter: &CutterShape,
        x: f64,
        y: f64,
    ) -> Result<Option<f64>, Unsupported> {
        let r = cutter.radius();
        // The highest point of the profile: the cone height, or the corner radius.
        let rho = cutter
            .cone()
            .map_or(cutter.corner().unwrap_or(0.0), |k| k.height);
        if !(x.is_finite() && y.is_finite()) {
            return Err(invalid(format!(
                "the opening at ({x}, {y}): not a finite XY"
            )));
        }
        if !(r.is_finite()
            && r > 0.0
            && rho.is_finite()
            && rho >= 0.0
            && (rho <= r || cutter.cone().is_some()))
        {
            return Err(invalid(format!(
                "the opening for a cutter of radius {r} and corner {rho}: not a valid cutter"
            )));
        }
        let min = Vec3::new(x - r, y - r, f64::NEG_INFINITY);
        let max = Vec3::new(x + r, y + r, f64::INFINITY);
        let mut best: Option<f64> = None;
        self.bvh.for_each_overlapping(min, max, |tri| {
            let top = tri[0].z.max(tri[1].z).max(tri[2].z);
            // The contact height never exceeds the triangle's top.
            if best.is_some_and(|b| top <= b) {
                return;
            }
            if let Some(z) = contact_height(tri, x, y, cutter) {
                best = Some(best.map_or(z, |b| b.max(z)));
            }
        });
        Ok(best)
    }
}

/// The slack of [`out_of_reach`] (mm): far above the rounding of its distances (below 1e-9 mm
/// at the coordinates the reader accepts for a part), far below `tol.gouge`.
const REACH_MARGIN: f64 = 1e-6;

/// Whether no point of the triangle can lie more than `tol` inside the cutter at any position
/// of the move `a → b`: its depth is then at most `tol`, which [`ExactPart::gouge`] discards.
///
/// With `D` the distance in XY between the triangle and the move (0 where they overlap):
/// * Every point of a cutter lies within `R` of its axis, and a point at XY distance `ρ` is at
///   most `R − ρ` deep in it. For a flat end mill the depth is computed by clipping and a
///   polygon distance alone, so `D ≥ R − tol` (plus the slack) bounds the computed depth by
///   `tol`. For a ball or bull-nose cutter the depth test is the GJK of [`within`], which
///   answers "meets" when its steps run out; the triangle is left out only when `D ≥ R` (plus
///   the slack), where it is at least `tol` farther from the core than any depth above `tol`
///   asks, a separation the search establishes long before its steps run out.
/// * A point at XY distance `ρ ≤ R` from the axis is outside the cutter when it lies below
///   `tip + profile(ρ)`, and the profile does not decrease with `ρ`. A triangle whose top is
///   below `lowest tip + profile(D)` (less the slack) is outside the cutter all along the move.
/// * A ball, bull-nose or cone cutter that passes these is asked once more, exactly
///   ([`clear_of_sweep`]).
pub fn out_of_reach(tri: &[Vec3; 3], a: Vec3, b: Vec3, cutter: &CutterShape, tol: f64) -> bool {
    let d = xy_distance(tri, a, b);
    if !d.is_finite() {
        return false;
    }
    let r = cutter.radius();
    let flat = matches!(cutter, CutterShape::Flat { .. });
    let side = if flat { r - tol } else { r };
    if d >= side + REACH_MARGIN {
        return true;
    }
    let top = tri[0].z.max(tri[1].z).max(tri[2].z);
    let rho = (d - REACH_MARGIN).clamp(0.0, r);
    if crate::profile::height(cutter, rho).is_some_and(|h| top <= a.z.min(b.z) + h - REACH_MARGIN) {
        return true;
    }
    !flat && clear_of_sweep(tri, a, b, cutter, tol)
}

/// For a ball or bull-nose cutter: whether the triangle stays farther than `ρ − tol` from the
/// cutter's core at every position of the move. A point is `ρ − dist(point, core)` deep in the
/// cutter at most (the flute top can only lessen it), so no point is then deeper than `tol`.
/// The cores along the move sweep a convex body, the hull of the cores at its two ends (a
/// convex body moved along a line), whose support in a direction is the farther of the two
/// ends' supports: one distance query ([`within_body`]) answers for the whole move, where the
/// depth search asks one per position and depth tried. "Not within" is only answered on a
/// lower bound of the distance, so a triangle is left out only when it is truly clear.
/// For a cone cutter: whether the triangle misses the cone shrunk by `tol` ([`ConeBody`]) at
/// every position of the move. A point deeper than `tol` lies in that shrunk cone, and the
/// shrunk cones along the move sweep the hull of the two at its ends, so one GJK query
/// answers for the whole move. "Misses" is only answered on a lower bound of the distance.
fn clear_of_sweep(tri: &[Vec3; 3], a: Vec3, b: Vec3, cutter: &CutterShape, tol: f64) -> bool {
    let (r, l) = (cutter.radius(), cutter.flute_length());
    let Some(rho) = cutter.corner() else {
        let Some(k) = cutter.cone() else {
            return false;
        };
        let (Some(ca), Some(cb)) = (ConeBody::new(a, &k, l, tol), ConeBody::new(b, &k, l, tol))
        else {
            // Nothing of the cutter lies `tol` inside it: no depth can exceed `tol`.
            return true;
        };
        let swept = |d: Vec3| {
            let (pa, pb) = (ca.support(d), cb.support(d));
            if pb.dot(d) > pa.dot(d) { pb } else { pa }
        };
        return !within_body(tri, &swept, REACH_MARGIN);
    };
    let core = |c: Vec3| Core {
        x: c.x,
        y: c.y,
        a: (r - rho).max(0.0),
        z0: c.z + rho,
        z1: (c.z + l).max(c.z + rho),
    };
    let (ca, cb) = (core(a), core(b));
    let swept = |d: Vec3| {
        let (pa, pb) = (ca.support(d), cb.support(d));
        if pb.dot(d) > pa.dot(d) { pb } else { pa }
    };
    let reach = rho - tol + REACH_MARGIN;
    reach >= 0.0 && !within_body(tri, &swept, reach)
}

/// The distance in XY between the triangle and the segment `a b`, 0 where their projections
/// overlap. The projections are convex, so they overlap when an edge of the triangle crosses
/// the segment or an end of the segment lies in the triangle; otherwise the distance is the
/// smallest between the segment and an edge.
fn xy_distance(tri: &[Vec3; 3], a: Vec3, b: Vec3) -> f64 {
    let p = |v: Vec3| (v.x, v.y);
    let (a, b) = (p(a), p(b));
    let t = [p(tri[0]), p(tri[1]), p(tri[2])];
    if in_triangle(a, &t) || in_triangle(b, &t) {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
        best = best.min(segment_distance(a, b, u, v));
    }
    best
}

type P2 = (f64, f64);

fn cross2(o: P2, p: P2, q: P2) -> f64 {
    (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0)
}

/// Whether `p` lies in the closed triangle (false for a triangle without area).
fn in_triangle(p: P2, t: &[P2; 3]) -> bool {
    let c = [
        cross2(t[0], t[1], p),
        cross2(t[1], t[2], p),
        cross2(t[2], t[0], p),
    ];
    let pos = c.iter().any(|&x| x > 0.0);
    let neg = c.iter().any(|&x| x < 0.0);
    cross2(t[0], t[1], t[2]) != 0.0 && !(pos && neg)
}

fn point_segment(p: P2, a: P2, b: P2) -> f64 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let ee = ex * ex + ey * ey;
    let s = if ee > 0.0 {
        (((p.0 - a.0) * ex + (p.1 - a.1) * ey) / ee).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (a.0 + s * ex - p.0, a.1 + s * ey - p.1);
    (dx * dx + dy * dy).sqrt()
}

/// The distance between the segments `a b` and `u v`: 0 where they cross, else the smallest
/// from an end of one to the other.
fn segment_distance(a: P2, b: P2, u: P2, v: P2) -> f64 {
    let (d1, d2) = (cross2(a, b, u), cross2(a, b, v));
    let (d3, d4) = (cross2(u, v, a), cross2(u, v, b));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return 0.0;
    }
    point_segment(a, u, v)
        .min(point_segment(b, u, v))
        .min(point_segment(u, a, b))
        .min(point_segment(v, a, b))
}

fn invalid(message: String) -> Unsupported {
    Unsupported {
        code: crate::report::code::INVALID_INPUT,
        message,
    }
}

/// The highest tip height at which the cutter, axis +Z through `(x, y)` and without upper end,
/// meets the triangle: `max p_z − profile(|p_xy − (x, y)|)` over its points within its radius.
/// `None` when none is within the radius.
fn contact_height(tri: &[Vec3; 3], x: f64, y: f64, cutter: &CutterShape) -> Option<f64> {
    let r = cutter.radius();
    let lowest = tri[0].z.min(tri[1].z).min(tri[2].z);
    let top = tri[0].z.max(tri[1].z).max(tri[2].z);
    // Any height above the triangle stands in for the cutter's missing upper end.
    let above = top + r + 1.0;
    let cone = cutter.cone();
    let rho = cone.map_or(cutter.corner().unwrap_or(0.0), |k| k.height);
    let meets = |z: f64| -> bool {
        if let Some(k) = cone {
            return ConeBody::new(Vec3::new(x, y, z), &k, above - z, 0.0)
                .is_some_and(|body| within_body(tri, &|d: Vec3| body.support(d), 0.0));
        }
        if rho <= 0.0 {
            feasible(tri, Vec3::new(x, y, z), r, above - z, 0.0)
        } else {
            let core = Core {
                x,
                y,
                a: (r - rho).max(0.0),
                z0: z + rho,
                z1: above.max(z + rho),
            };
            within(tri, &core, rho)
        }
    };
    // The profile lies between 0 and ρ (the cone height for a cone cutter), so the contact is
    // within [lowest − ρ, top].
    let mut lo = lowest - rho;
    let mut hi = top;
    if !meets(lo) {
        return None;
    }
    if meets(hi) {
        return Some(hi);
    }
    for _ in 0..BISECT_STEPS {
        if hi - lo <= 1e-9 {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if meets(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// A bound from above on a triangle's positive depth into `piece` (axis +Z) for every tip in
/// the box from `lo` to `hi`: no point of it lies deeper than its height above the piece's
/// bottom at the lowest tip, half the piece's height, or the piece's larger radius less the
/// horizontal gap between the triangle's box and the tips' box ([`Frustum::depth`]: the depth
/// is the least of those three terms, and the flank term is at most the radius less the
/// distance from the axis).
fn piece_bound(tri: &[Vec3; 3], piece: &Frustum, lo: Vec3, hi: Vec3) -> f64 {
    let (mut t0, mut t1) = (tri[0], tri[0]);
    for &p in &tri[1..] {
        t0 = t0.min(p);
        t1 = t1.max(p);
    }
    let dx = (t0.x - hi.x).max(lo.x - t1.x).max(0.0);
    let dy = (t0.y - hi.y).max(lo.y - t1.y).max(0.0);
    (t1.z - lo.z - piece.z0)
        .min(0.5 * (piece.z1 - piece.z0))
        .min(piece.rmax() - (dx * dx + dy * dy).sqrt())
}

/// `max_t g(t)` and its argument for one triangle (golden-section on the concave `g`), with
/// `depth(c)` the triangle's depth into the cutter with its tip at `c`.
fn max_along(a: Vec3, b: Vec3, depth: &dyn Fn(Vec3) -> f64) -> (f64, f64) {
    let len = (b - a).length();
    let g = |t: f64| depth(a + (b - a) * t);
    let (g0, g1) = (g(0.0), g(1.0));
    let (mut best_t, mut best) = if g1 > g0 { (1.0, g1) } else { (0.0, g0) };
    if len <= 0.0 || !len.is_finite() {
        return (best_t, best);
    }
    let phi = (5.0f64.sqrt() - 1.0) / 2.0;
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    let mut x1 = hi - phi * (hi - lo);
    let mut x2 = lo + phi * (hi - lo);
    let (mut f1, mut f2) = (g(x1), g(x2));
    for _ in 0..GOLDEN_STEPS {
        if (hi - lo) * len < T_ACCURACY_MM {
            break;
        }
        if f1 < f2 {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + phi * (hi - lo);
            f2 = g(x2);
        } else {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - phi * (hi - lo);
            f1 = g(x1);
        }
    }
    for (t, f) in [(x1, f1), (x2, f2)] {
        if f > best {
            best = f;
            best_t = t;
        }
    }
    (best_t, best)
}

/// `max_{y∈T} min(R − |y_xy − c_xy|, y_z − c_z, c_z + L − y_z)` for a cutter with its tip at `c`.
pub fn depth_static(tri: &[Vec3; 3], c: Vec3, r: f64, l: f64) -> f64 {
    let value = |y: Vec3| {
        let rho = ((y.x - c.x) * (y.x - c.x) + (y.y - c.y) * (y.y - c.y)).sqrt();
        (r - rho).min(y.z - c.z).min(c.z + l - y.z)
    };
    let centroid = (tri[0] + tri[1] + tri[2]) * (1.0 / 3.0);
    let mut lo = value(centroid)
        .max(value(tri[0]))
        .max(value(tri[1]))
        .max(value(tri[2]));
    let mut hi = r.min(l / 2.0);
    if lo >= hi {
        return hi;
    }
    for _ in 0..BISECT_STEPS {
        if hi - lo <= 1e-10 {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if feasible(tri, c, r, l, mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// `max_{y∈T} depth(y)` for any cutter with its tip at `c` (oracle.md §2 step 3b). Every
/// supported cutter is its core grown by its corner radius `ρ`: the core is the vertical solid
/// cylinder of radius `R − ρ` from `c_z + ρ` up (a segment for a ball, `ρ = R`; the cylinder of
/// radius `R` from the tip for a flat end mill, `ρ = 0`), cut off at the flute top `c_z + L`.
/// A point's depth is `min(ρ − dist(y, core), c_z + L − y_z)`, with `dist` negative inside the
/// core: concave in `y` (and, as the cutter moves along a line, in `(y, t)`). Bisection on the
/// depth `d`, as [`depth_static`] does: above `ρ` the feasibility test is the flat one (the core
/// shrunk by `d − ρ`); up to `ρ` it asks whether the triangle, clipped to `z ≤ c_z + L − d`,
/// comes within `ρ − d` of the core ([`within`], GJK).
pub fn depth_shape(tri: &[Vec3; 3], c: Vec3, shape: &CutterShape) -> f64 {
    if shape.cone().is_some() {
        return depth_cone(tri, c, shape);
    }
    let (r, l) = (shape.radius(), shape.flute_length());
    let rho = shape.corner().unwrap_or(0.0);
    let core = Core {
        x: c.x,
        y: c.y,
        a: (r - rho).max(0.0),
        z0: c.z + rho,
        z1: (c.z + l).max(c.z + rho),
    };
    let top = c.z + l;
    let value = |y: Vec3| {
        let rr = ((y.x - c.x) * (y.x - c.x) + (y.y - c.y) * (y.y - c.y)).sqrt();
        let e = rr - core.a;
        let v = core.z0 - y.z;
        let dist = if e <= 0.0 && v <= 0.0 {
            e.max(v)
        } else {
            (e.max(0.0) * e.max(0.0) + v.max(0.0) * v.max(0.0)).sqrt()
        };
        (rho - dist).min(top - y.z)
    };
    let centroid = (tri[0] + tri[1] + tri[2]) * (1.0 / 3.0);
    let mut lo = value(centroid)
        .max(value(tri[0]))
        .max(value(tri[1]))
        .max(value(tri[2]));
    let mut hi = r.min(l / 2.0);
    if lo >= hi {
        return hi;
    }
    let feasible_at = |d: f64| -> bool {
        if d > rho {
            feasible(tri, c, r, l, d)
        } else {
            let poly = clip(tri, top - d, false);
            !poly.is_empty() && within(&poly, &core, rho - d)
        }
    };
    for _ in 0..BISECT_STEPS {
        if hi - lo <= 1e-10 {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if feasible_at(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// `max_{y∈T} depth(y)` for a cone cutter with its tip at `c` (module docs): a point `z`
/// above the tip and `r` from the axis lies `min(z, (a − r) cos θ + z sin θ, R − r, L − z)`
/// inside it, the smallest distance to the lines of its section's edges (the section is
/// convex, so that is the distance to its boundary). The expression is concave in the point,
/// and in `(y, t)` as the cutter moves along a line. Bisection on the depth `d`: feasible when
/// the triangle meets the cone shrunk by `d` ([`ConeBody`], GJK; an undecided search counts as
/// a meeting, a deeper reading, on the safe side).
pub fn depth_cone(tri: &[Vec3; 3], c: Vec3, shape: &CutterShape) -> f64 {
    let Some(k) = shape.cone() else {
        return depth_shape(tri, c, shape);
    };
    let l = shape.flute_length();
    let (cos, sin) = cos_sin(k.tan);
    let value = |y: Vec3| {
        let r = ((y.x - c.x) * (y.x - c.x) + (y.y - c.y) * (y.y - c.y)).sqrt();
        let z = y.z - c.z;
        z.min((k.tip - r) * cos + z * sin)
            .min(k.radius - r)
            .min(l - z)
    };
    let centroid = (tri[0] + tri[1] + tri[2]) * (1.0 / 3.0);
    let mut lo = value(centroid)
        .max(value(tri[0]))
        .max(value(tri[1]))
        .max(value(tri[2]));
    let mut hi = k.radius.min(l / 2.0);
    if lo >= hi {
        return hi;
    }
    let feasible_at = |d: f64| -> bool {
        ConeBody::new(c, &k, l, d)
            .is_some_and(|body| within_body(tri, &|v: Vec3| body.support(v), 0.0))
    };
    for _ in 0..BISECT_STEPS {
        if hi - lo <= 1e-10 {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if feasible_at(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// How deep the triangle reaches into the piece with the tip at `c` (axis +Z): the largest `d`
/// whose shrunk piece ([`Frustum::shrunk`], two discs) the triangle still meets, by bisection.
/// Negative when it does not meet the piece: then the depth of the triangle's nearest point,
/// as [`Frustum::depth`] measures it, so the value is concave in `c` inside and outside.
pub(crate) fn depth_frustum(tri: &[Vec3; 3], c: Vec3, piece: &Frustum) -> f64 {
    depth_frustum_hull(tri, &[c], piece)
}

/// [`depth_frustum`] with the tip anywhere in the hull of `tips` (axis +Z): the largest `d`
/// for which the triangle meets the shrunk piece swept over the hull, the Minkowski sum of two
/// convex sets whose support is the sum of theirs (review of #605, B2: a rapid's box).
pub(crate) fn depth_frustum_hull(tri: &[Vec3; 3], tips: &[Vec3], piece: &Frustum) -> f64 {
    let z = Vec3::new(0.0, 0.0, 1.0);
    let centroid = (tri[0] + tri[1] + tri[2]) * (1.0 / 3.0);
    // Feasible: the piece grown by `-lo` with its tip at that place reaches that point.
    let mut lo = f64::NEG_INFINITY;
    for &c in tips {
        for y in [centroid, tri[0], tri[1], tri[2]] {
            lo = lo.max(piece.depth_at(y, c, z));
        }
    }
    let mut hi = piece.rmax().min((piece.z1 - piece.z0) / 2.0);
    if !lo.is_finite() || lo >= hi {
        return hi.min(lo);
    }
    // `lo` is feasible: the piece grown by `-lo` reaches the point that set it. Bisecting from
    // there, outside the piece too, keeps the value concave along a move (review of #605, B1):
    // a vertex's depth alone is a lower bound that can mislead the golden section.
    for _ in 0..BISECT_STEPS {
        if hi - lo <= 1e-10 {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if meets_swept(tri, piece, mid, tips) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Whether the triangle meets the piece shrunk by `d` and swept over the hull of `tips` (axis
/// +Z), by GJK on the sum of the supports (undecided counts as a meeting).
fn meets_swept(tri: &[Vec3; 3], piece: &Frustum, d: f64, tips: &[Vec3]) -> bool {
    piece.shrunk(d).is_some_and(|discs| {
        let support = |v: Vec3| {
            let h = (v.x * v.x + v.y * v.y).sqrt();
            let (ux, uy) = if h > 0.0 {
                (v.x / h, v.y / h)
            } else {
                (0.0, 0.0)
            };
            let mut best = Vec3::ZERO;
            let mut bv = f64::NEG_INFINITY;
            for &(zh, r) in &discs {
                let p = Vec3::new(r * ux, r * uy, zh);
                if p.dot(v) > bv {
                    bv = p.dot(v);
                    best = p;
                }
            }
            best + poly_support(tips, v)
        };
        within_body(tri, &support, 0.0)
    })
}

/// A tip in the parallelepiped `o + Σ s_k e_k` (`s_k` in `[0, 1]`) at which the triangle meets
/// the piece shrunk by `d`, which it meets somewhere in it: each `s_k` halved
/// [`LOCATE_STEPS`] times, keeping a half it still meets. Only where a finding is reported.
fn locate_in_box(tri: &[Vec3; 3], piece: &Frustum, d: f64, o: Vec3, e: [Vec3; 3]) -> Vec3 {
    let mut lo = [0.0f64; 3];
    let mut hi = [1.0f64; 3];
    let point = |s: [f64; 3]| o + e[0] * s[0] + e[1] * s[1] + e[2] * s[2];
    for k in 0..3 {
        for _ in 0..LOCATE_STEPS {
            let (Some(&l), Some(&h)) = (lo.get(k), hi.get(k)) else {
                break;
            };
            let mid = 0.5 * (l + h);
            let mut tips = Vec::with_capacity(8);
            for m in 0..8usize {
                let mut s = [0.0f64; 3];
                for (j, sj) in s.iter_mut().enumerate() {
                    let (lj, hj) = (
                        lo.get(j).copied().unwrap_or(0.0),
                        hi.get(j).copied().unwrap_or(1.0),
                    );
                    let (lj, hj) = if j == k { (l, mid) } else { (lj, hj) };
                    *sj = if m & (1 << j) == 0 { lj } else { hj };
                }
                tips.push(point(s));
            }
            let lower = meets_swept(tri, piece, d, &tips);
            if let (Some(lk), Some(hk)) = (lo.get_mut(k), hi.get_mut(k)) {
                if lower {
                    *hk = mid;
                } else {
                    *lk = mid;
                }
            }
        }
    }
    let mut s = [0.0f64; 3];
    for (j, sj) in s.iter_mut().enumerate() {
        *sj = 0.5 * (lo.get(j).copied().unwrap_or(0.0) + hi.get(j).copied().unwrap_or(1.0));
    }
    point(s)
}

/// `cos θ` and `sin θ` of the half angle whose tangent is `tan` (exact for 45°: both √½).
fn cos_sin(tan: f64) -> (f64, f64) {
    let cos = 1.0 / (1.0 + tan * tan).sqrt();
    (cos, tan * cos)
}

/// A cone cutter with its tip at `c` and flutes `l` long, shrunk by `d` (every point at least
/// `d` inside the cutter): the points `z` above the tip with `d ≤ z ≤ l − d` and `r ≤ min(R −
/// d, a + z tan θ − d / cos θ)` (the section's edge lines moved inward by `d`). The bound on `r`
/// is concave in `z`, so the solid is the hull of the discs at the ends of its `z` range and at
/// the bend: up to three coaxial discs.
#[derive(Debug, Clone, Copy)]
struct ConeBody {
    c: Vec3,
    /// `(height above the tip, radius)` of each disc.
    discs: [(f64, f64); 3],
}

impl ConeBody {
    /// `None` when nothing of the cutter lies `d` inside it.
    fn new(c: Vec3, k: &Cone, l: f64, d: f64) -> Option<ConeBody> {
        let (cos, _) = cos_sin(k.tan);
        let side = k.radius - d;
        let lin = |z: f64| k.tip + z * k.tan - d / cos;
        let rad = |z: f64| side.min(lin(z)).max(0.0);
        let (z_lo, z_hi) = (d, l - d);
        let z0 = z_lo.max((d / cos - k.tip) / k.tan);
        if !(side >= 0.0 && z0 <= z_hi && lin(z0) >= -1e-12) {
            return None;
        }
        let z1 = ((side - k.tip + d / cos) / k.tan).clamp(z0, z_hi);
        Some(ConeBody {
            c,
            discs: [(z0, rad(z0)), (z1, rad(z1)), (z_hi, rad(z_hi))],
        })
    }

    fn support(&self, v: Vec3) -> Vec3 {
        let h = (v.x * v.x + v.y * v.y).sqrt();
        let (ux, uy) = if h > 0.0 {
            (v.x / h, v.y / h)
        } else {
            (0.0, 0.0)
        };
        let mut best = self.c;
        let mut bv = f64::NEG_INFINITY;
        for &(z, r) in &self.discs {
            let p = Vec3::new(self.c.x + r * ux, self.c.y + r * uy, self.c.z + z);
            let pv = p.dot(v);
            if pv > bv {
                bv = pv;
                best = p;
            }
        }
        best
    }
}

/// A vertical solid cylinder of radius `a` around `(x, y)` from `z0` to `z1` (a segment when
/// `a = 0`).
#[derive(Debug, Clone, Copy)]
struct Core {
    x: f64,
    y: f64,
    a: f64,
    z0: f64,
    z1: f64,
}

impl Core {
    fn support(&self, d: Vec3) -> Vec3 {
        let h = (d.x * d.x + d.y * d.y).sqrt();
        let (ox, oy) = if h > 0.0 {
            (self.a * d.x / h, self.a * d.y / h)
        } else {
            (0.0, 0.0)
        };
        Vec3::new(
            self.x + ox,
            self.y + oy,
            if d.z > 0.0 { self.z1 } else { self.z0 },
        )
    }
}

fn poly_support(p: &[Vec3], d: Vec3) -> Vec3 {
    let mut best = p.first().copied().unwrap_or(Vec3::ZERO);
    let mut bv = f64::NEG_INFINITY;
    for &q in p {
        let v = q.dot(d);
        if v > bv {
            bv = v;
            best = q;
        }
    }
    best
}

const GJK_STEPS: usize = 64;

/// Whether the convex polygon `p` comes within `delta` of the core: GJK on the Minkowski
/// difference `p − core` (Gilbert, Johnson and Keerthi, "A fast procedure for computing the
/// distance between complex objects in three-dimensional space", IEEE J. Robotics and
/// Automation 4(2), 1988). It stops as soon as the current point of the difference is within
/// `delta` of the origin (an upper bound of the distance: true) or its support plane is farther
/// than `delta` (a lower bound: false). Undecided after its steps, it answers true: a deeper
/// gouge, on the safe side.
fn within(p: &[Vec3], core: &Core, delta: f64) -> bool {
    within_body(p, &|d: Vec3| core.support(d), delta)
}

/// [`within`] for any convex body given by its support function.
fn within_body(p: &[Vec3], body: &dyn Fn(Vec3) -> Vec3, delta: f64) -> bool {
    if delta < 0.0 {
        return false;
    }
    let support = |d: Vec3| poly_support(p, d) - body(-d);
    let mut v = support(Vec3::new(1.0, 0.0, 0.0));
    let mut simplex: Vec<Vec3> = vec![v];
    let eps = 1e-12;
    for _ in 0..GJK_STEPS {
        let vv = v.dot(v);
        if vv <= delta * delta {
            return true;
        }
        let w = support(-v);
        let vw = v.dot(w);
        // Lower bound of the distance: the support plane's distance from the origin.
        if vw > 0.0 && vw * vw > delta * delta * vv {
            return false;
        }
        if vv - vw <= eps * vv.max(1e-18) {
            // No progress: |v| is the distance (within eps).
            return vv <= delta * delta;
        }
        simplex.push(w);
        let (q, keep) = closest_on_simplex(&simplex);
        simplex = keep;
        v = q;
        if simplex.len() == 4 {
            return true; // the origin is inside the tetrahedron
        }
    }
    true
}

/// The point of the convex hull of 1 to 4 points nearest the origin, and the smallest subset
/// of the points whose hull holds it. Every face, edge and vertex is a candidate (plain and
/// robust for at most four points); a tetrahedron holding the origin returns it whole.
fn closest_on_simplex(s: &[Vec3]) -> (Vec3, Vec<Vec3>) {
    if s.len() == 4
        && let (Some(&a), Some(&b), Some(&c), Some(&d)) = (s.first(), s.get(1), s.get(2), s.get(3))
        && contains_origin(a, b, c, d)
    {
        return (Vec3::ZERO, s.to_vec());
    }
    let n = s.len();
    let mut best: Option<(f64, Vec3, Vec<Vec3>)> = None;
    let mut consider = |q: Vec3, sub: Vec<Vec3>| {
        let d = q.dot(q);
        if best
            .as_ref()
            .is_none_or(|(bd, _, bs)| d < *bd || (d == *bd && sub.len() < bs.len()))
        {
            best = Some((d, q, sub));
        }
    };
    for i in 0..n {
        let Some(&a) = s.get(i) else { continue };
        consider(a, vec![a]);
        for j in i + 1..n {
            let Some(&b) = s.get(j) else { continue };
            if let Some(q) = closest_on_segment(a, b) {
                consider(q, vec![a, b]);
            }
            for k in j + 1..n {
                let Some(&c) = s.get(k) else { continue };
                if let Some(q) = closest_in_triangle(a, b, c) {
                    consider(q, vec![a, b, c]);
                }
            }
        }
    }
    best.map_or(
        (s.first().copied().unwrap_or(Vec3::ZERO), s.to_vec()),
        |(_, q, sub)| (q, sub),
    )
}

/// The origin's projection onto segment `ab` when it falls strictly inside it.
fn closest_on_segment(a: Vec3, b: Vec3) -> Option<Vec3> {
    let e = b - a;
    let ee = e.dot(e);
    if ee <= 0.0 {
        return None;
    }
    let t = -a.dot(e) / ee;
    (t > 0.0 && t < 1.0).then(|| a + e * t)
}

/// The origin's projection onto the plane of triangle `abc` when it falls strictly inside it.
fn closest_in_triangle(a: Vec3, b: Vec3, c: Vec3) -> Option<Vec3> {
    let n = (b - a).cross(c - a);
    let nn = n.dot(n);
    if nn <= 0.0 {
        return None;
    }
    let q = n * (a.dot(n) / nn);
    // Barycentric coordinates of q.
    let u = (b - q).cross(c - q).dot(n) / nn;
    let v = (c - q).cross(a - q).dot(n) / nn;
    let w = 1.0 - u - v;
    (u > 0.0 && v > 0.0 && w > 0.0).then_some(q)
}

/// Whether the tetrahedron `abcd` holds the origin (signed volumes all of one sign).
fn contains_origin(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> bool {
    let vol = |p: Vec3, q: Vec3, r: Vec3, s: Vec3| (q - p).cross(r - p).dot(s - p);
    let total = vol(a, b, c, d);
    if total == 0.0 {
        return false;
    }
    let o = Vec3::ZERO;
    let parts = [
        vol(o, b, c, d),
        vol(a, o, c, d),
        vol(a, b, o, d),
        vol(a, b, c, o),
    ];
    parts.iter().all(|&x| x * total >= 0.0)
}

/// Is some point of the triangle at least `d` inside the cutter?
fn feasible(tri: &[Vec3; 3], c: Vec3, r: f64, l: f64, d: f64) -> bool {
    let (zlo, zhi) = (c.z + d, c.z + l - d);
    if zlo > zhi {
        return false;
    }
    let poly = clip(&clip(tri, zlo, true), zhi, false);
    if poly.is_empty() {
        return false;
    }
    dist_to_polygon(c.x, c.y, &poly) <= r - d
}

/// Sutherland–Hodgman against `z ≥ k` (`keep_above`) or `z ≤ k`.
fn clip(poly: &[Vec3], k: f64, keep_above: bool) -> Vec<Vec3> {
    let inside = |p: &Vec3| if keep_above { p.z >= k } else { p.z <= k };
    let mut out = Vec::with_capacity(poly.len() + 2);
    let n = poly.len();
    for i in 0..n {
        let (Some(&p), Some(&q)) = (poly.get(i), poly.get((i + 1) % n)) else {
            continue;
        };
        let (pi, qi) = (inside(&p), inside(&q));
        if pi {
            out.push(p);
        }
        if pi != qi {
            let s = (k - p.z) / (q.z - p.z);
            let mut x = p + (q - p) * s;
            x.z = k;
            out.push(x);
        }
    }
    out
}

/// XY distance from `(x, y)` to the convex polygon's projection (0 inside; degenerate
/// polygons are their edges).
fn dist_to_polygon(x: f64, y: f64, poly: &[Vec3]) -> f64 {
    let n = poly.len();
    if n == 1 {
        return poly.first().map_or(f64::INFINITY, |p| {
            let (dx, dy) = (p.x - x, p.y - y);
            (dx * dx + dy * dy).sqrt()
        });
    }
    let mut pos = false;
    let mut neg = false;
    let mut best = f64::INFINITY;
    for i in 0..n {
        let (Some(p), Some(q)) = (poly.get(i), poly.get((i + 1) % n)) else {
            continue;
        };
        let (ex, ey) = (q.x - p.x, q.y - p.y);
        let cross = ex * (y - p.y) - ey * (x - p.x);
        if cross > 0.0 {
            pos = true;
        } else if cross < 0.0 {
            neg = true;
        }
        let ll = ex * ex + ey * ey;
        let s = if ll > 0.0 {
            (((x - p.x) * ex + (y - p.y) * ey) / ll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dy) = (p.x + ex * s - x, p.y + ey * s - y);
        best = best.min((dx * dx + dy * dy).sqrt());
    }
    let area2: f64 = (0..n)
        .filter_map(|i| Some((poly.get(i)?, poly.get((i + 1) % n)?)))
        .map(|(p, q)| p.x * q.y - q.x * p.y)
        .sum();
    if area2 != 0.0 && !(pos && neg) {
        return 0.0;
    }
    best
}

#[cfg(test)]
mod frustum_tests {
    use super::*;
    use crate::holder::Kind;

    /// The depth of a triangle in a frustum, by bisection on the shrunk piece, against the
    /// largest depth over a fine sampling of the triangle: never below it, and within the
    /// sampling's reach above it, for a widening and a narrowing section.
    #[test]
    fn the_frustum_depth_matches_a_sampled_triangle() {
        let c = Vec3::new(1.0, -2.0, 5.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        for (r0, r1) in [(4.0, 9.0), (9.0, 4.0), (6.0, 6.0)] {
            let piece = Frustum {
                kind: Kind::Holder(0),
                z0: 10.0,
                z1: 22.0,
                r0,
                r1,
            };
            for tri in [
                [
                    Vec3::new(-8.0, -4.0, 16.0),
                    Vec3::new(9.0, -1.0, 17.0),
                    Vec3::new(2.0, 6.0, 18.0),
                ],
                [
                    Vec3::new(4.0, -2.0, 12.0),
                    Vec3::new(4.5, -2.0, 30.0),
                    Vec3::new(14.0, 3.0, 20.0),
                ],
            ] {
                let d = depth_frustum(&tri, c, &piece);
                let n = 300;
                let mut sampled = f64::NEG_INFINITY;
                for i in 0..=n {
                    for j in 0..=(n - i) {
                        let (a, b) = (f64::from(i) / f64::from(n), f64::from(j) / f64::from(n));
                        let y = tri[0] + (tri[1] - tri[0]) * a + (tri[2] - tri[0]) * b;
                        sampled = sampled.max(piece.depth_at(y, c, z));
                    }
                }
                assert!(
                    d >= sampled - 1e-9 && d <= sampled + 0.05,
                    "{r0}->{r1}: {d} vs sampled {sampled}"
                );
            }
        }
    }

    fn holder0(r0: f64, r1: f64) -> Frustum {
        Frustum {
            kind: Kind::Holder(0),
            z0: 3.0,
            z1: 15.0,
            r0,
            r1,
        }
    }

    /// A contact strictly inside a long move, where the triangle misses the piece at both
    /// golden-section probes and the vertices' depth is flat along the move (review of #605,
    /// B1): the edge `(s, 9, s)` of the tetrahedron enters the piece (radius 10) by 1 mm with
    /// the tip near x = 9. Found over the whole move as at the tip held there.
    #[test]
    fn a_narrow_contact_inside_a_long_move_is_found() {
        let mesh = Mesh::new(
            vec![
                Vec3::new(-100.0, 9.0, -100.0),
                Vec3::new(100.0, 9.0, 100.0),
                Vec3::new(-60.0, 60.0, 0.0),
                Vec3::new(-60.0, 60.0, 40.0),
            ],
            vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]],
        )
        .expect("a tetrahedron");
        let part = ExactPart::new(&mesh);
        let piece = holder0(10.0, 10.0);
        let z = pathcraft_geom::UnitVec3::Z;
        let seg = |x0: f64, x1: f64| PoseSegment {
            from: pathcraft_geom::Pose::new(Vec3::new(x0, 0.0, 0.0), z),
            to: pathcraft_geom::Pose::new(Vec3::new(x1, 0.0, 0.0), z),
        };
        let held = part
            .piece_contact(&piece, &seg(9.0, 9.0), 0.0)
            .expect("+Z")
            .expect("the tip held at x = 9 meets it");
        assert!((held.depth - 1.0).abs() < 1e-6, "{}", held.depth);
        let long = part
            .piece_contact(&piece, &seg(-100.0, 100.0), 0.0)
            .expect("+Z")
            .expect("the long move meets it");
        assert!((long.depth - held.depth).abs() < 1e-6, "{}", long.depth);
    }

    /// The depth over a box of tips (review of #605, B2) against the largest depth over a grid
    /// of tips in it: never below, and within the grid's reach above, for a narrowing section
    /// and a box that moves along the axis and across it at once.
    #[test]
    fn the_depth_over_a_box_bounds_a_grid_of_tips() {
        let piece = holder0(20.0, 5.0);
        let o = Vec3::new(-40.0, 0.0, 30.0);
        let e = [
            Vec3::new(80.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 15.0),
        ];
        let corners: [Vec3; 8] = std::array::from_fn(|m| {
            o + e[0] * ((m & 1) as f64)
                + e[1] * (((m >> 1) & 1) as f64)
                + e[2] * (((m >> 2) & 1) as f64)
        });
        let tri = [
            Vec3::new(-2.0, 10.5, 43.0),
            Vec3::new(2.0, 10.5, 46.0),
            Vec3::new(0.0, 12.0, 44.0),
        ];
        let hull = depth_frustum_hull(&tri, &corners, &piece);
        let mut grid = f64::NEG_INFINITY;
        let n = 200;
        for i in 0..=n {
            for k in 0..=n {
                let c =
                    o + e[0] * (f64::from(i) / f64::from(n)) + e[2] * (f64::from(k) / f64::from(n));
                grid = grid.max(depth_frustum(&tri, c, &piece));
            }
        }
        assert!(grid > 0.0, "the box reaches the triangle: {grid}");
        assert!(hull >= grid - 1e-9, "{hull} < {grid}");
        assert!(hull <= grid + 0.5, "{hull} far above {grid}");
        // Along the box's twelve edges alone the triangle stays out of the piece.
        let mut edges = f64::NEG_INFINITY;
        for m in 0..8usize {
            for bit in [1usize, 2, 4] {
                if m & bit == 0 {
                    let (Some(&p), Some(&q)) = (corners.get(m), corners.get(m | bit)) else {
                        continue;
                    };
                    edges = edges.max(max_along(p, q, &|c| depth_frustum(&tri, c, &piece)).1);
                }
            }
        }
        assert!(edges <= 0.0, "an edge already meets it: {edges}");
    }

    /// The bound that skips a triangle in `piece_contact` (#276) is never below the depth the
    /// search finds along a move, for widening, narrowing and straight sections and
    /// triangles inside, across the flank, beside and above the piece.
    #[test]
    fn the_piece_bound_holds_every_found_depth() {
        let moves = [
            (Vec3::new(0.0, 0.0, -4.0), Vec3::new(20.0, 0.0, -4.0)),
            (Vec3::new(3.0, 3.0, 2.0), Vec3::new(3.0, 3.0, -6.0)),
            (Vec3::new(-6.0, 5.0, -1.0), Vec3::new(8.0, -9.0, -3.0)),
        ];
        let tris = [
            [
                Vec3::new(-5.0, -5.0, 0.0),
                Vec3::new(25.0, -5.0, 0.0),
                Vec3::new(0.0, 25.0, 0.0),
            ],
            [
                Vec3::new(10.0, 2.0, -2.0),
                Vec3::new(12.0, 2.0, 4.0),
                Vec3::new(11.0, 6.0, 1.0),
            ],
            [
                Vec3::new(30.0, 0.0, -1.0),
                Vec3::new(31.0, 1.0, -1.0),
                Vec3::new(30.0, 2.0, 0.5),
            ],
            [
                Vec3::new(-2.0, -2.0, 20.0),
                Vec3::new(2.0, -2.0, 20.0),
                Vec3::new(0.0, 2.0, 30.0),
            ],
        ];
        let mut found = 0;
        for (r0, r1) in [(20.0, 20.0), (4.0, 20.0), (20.0, 4.0)] {
            let piece = Frustum {
                kind: Kind::Holder(0),
                z0: 3.0,
                z1: 15.0,
                r0,
                r1,
            };
            for (a, b) in moves {
                for tri in &tris {
                    let (_, d) = max_along(a, b, &|c: Vec3| depth_frustum(tri, c, &piece));
                    let bound = piece_bound(tri, &piece, a.min(b), a.max(b));
                    if d > 0.0 {
                        found += 1;
                        assert!(
                            d <= bound + T_ACCURACY_MM,
                            "{piece:?} {a:?}->{b:?} {tri:?}: {d} > {bound}"
                        );
                    }
                }
            }
        }
        assert!(found >= 10, "{found}");
    }
}
