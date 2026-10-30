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
//! Source: golden-section search, J. Kiefer, "Sequential minimax search for a maximum", Proc.
//! AMS 4 (1953); concavity of partial maxima, S. Boyd and L. Vandenberghe, "Convex
//! Optimization" (2004), §3.2.5; polygon clipping, I. E. Sutherland and G. W. Hodgman,
//! "Reentrant polygon clipping", CACM 17(1), 1974; the point tests in [`crate::solid`].

use crate::fk::PoseSegment;
use crate::heightmap::Unsupported;
use crate::heightmap::require_z;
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
    pub fn gouge(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        tol: f64,
    ) -> Result<Option<ExactGouge>, Unsupported> {
        require_z(seg)?;
        let (a, b) = (seg.from.p, seg.to.p);
        let (r, l) = match *cutter {
            CutterShape::Flat {
                radius,
                flute_length,
                ..
            } => (radius, flute_length),
            CutterShape::Ball { .. } | CutterShape::Bull { .. } => {
                return Err(Unsupported {
                    code: crate::code::UNSUPPORTED,
                    message: "the exact part check for ball and bull-nose cutters is not built yet (M3.3)".into(),
                });
            }
        };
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
                let (t, d) = max_along(tri, a, b, r, l);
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
}

/// `max_t g(t)` and its argument for one triangle (golden-section on the concave `g`).
fn max_along(tri: &[Vec3; 3], a: Vec3, b: Vec3, r: f64, l: f64) -> (f64, f64) {
    let len = (b - a).length();
    let g = |t: f64| depth_static(tri, a + (b - a) * t, r, l);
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
