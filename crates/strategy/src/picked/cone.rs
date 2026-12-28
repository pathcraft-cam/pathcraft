//! A cone among the picked faces (M2j.11): a face whose triangles turn from the tool axis by
//! angles further apart than [`super::SLOPE_TOL_DEG`] is still a slope when its vertices lie on
//! one right circular cone about an axis parallel to the tool axis: a conical chamfer whose
//! tessellation tilts its small facets off the generators (the star plate's corner cones
//! spread 2.3°, its pocket's 0.6°).
//!
//! Source: the algebraic least-squares fit of a quadric (Golub & Van Loan, *Matrix
//! Computations*, 4th ed., §5.3, the normal equations, solved by Gaussian elimination with
//! partial pivoting, §3.4). A cone about an axis parallel to `a` through (cx, cy) in the plane
//! across `a`, with radius r = r0 + k·z along it, satisfies
//! x² + y² = 2cx·x + 2cy·y + (r0² − cx² − cy²) + 2r0k·z + k²·z², linear in its five
//! coefficients. The fit is taken in coordinates centred on the vertices' mean, so the
//! equations stay well scaled wherever the part lies.
//!
//! The fit is believed only by its own residual: every vertex must lie within
//! [`super::FLAT_TOL`] of the fitted cone. That tolerance holds because a STEP part's
//! tessellation puts its vertices on the B-rep surface (to rounding), and a mesh part's curved
//! facets are never faces (`pathcraft_mesh::planar`). An ill-conditioned fit (a short arc, a
//! few vertices, near-singular equations) either fails to solve or misses vertices by more than
//! that, and the face stays curved; so does a fit with k² ≤ 0 (no cone) or k = 0 (a cylinder).
//! The face's angle to the axis is its normal's, as for a planar slope: the generator lies
//! atan|k| from the axis, the normal 90° − atan|k| = atan(1/|k|).

use super::FLAT_TOL;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;

/// The number of coefficients the fit solves for.
const N: usize = 5;

/// The angle (degrees) between the axis `a` and the normal of the cone about an axis parallel
/// to `a` that the distinct points `points` lie on, within [`FLAT_TOL`]; `None` when they lie
/// on no such cone, are no more than the fit's coefficients, or the fit cannot tell.
pub(super) fn slope_deg(points: &[Vec3], a: Vec3) -> Option<f64> {
    // A basis across the axis.
    let helper = if a.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = a.cross(helper);
    let u = u * (1.0 / u.length());
    let v = a.cross(u);
    // More points than coefficients: an exactly determined fit passes through any points.
    if points.len() <= N {
        return None;
    }
    let n = points.len() as f64;
    let mean = points
        .iter()
        .fold(Vec3::new(0.0, 0.0, 0.0), |s, &p| s + p * (1.0 / n));
    let local: Vec<[f64; 3]> = points
        .iter()
        .map(|&p| {
            let d = p - mean;
            [d.dot(u), d.dot(v), d.dot(a)]
        })
        .collect();
    // The normal equations: Σ f fᵀ · c = Σ f · (x² + y²), f = (x, y, 1, z, z²).
    let mut rows = [[0.0; N + 1]; N];
    for &[x, y, z] in &local {
        let f = [x, y, 1.0, z, z * z];
        let t = x * x + y * y;
        for (row, &fi) in rows.iter_mut().zip(&f) {
            for (cell, &fj) in row.iter_mut().zip(f.iter().chain(std::iter::once(&t))) {
                *cell += fi * fj;
            }
        }
    }
    let [p, q, _, b, c] = solve(rows)?;
    if c.is_nan() || c <= 0.0 {
        return None;
    }
    let (cx, cy) = (0.5 * p, 0.5 * q);
    let k = c.sqrt();
    // r = r0 + k·z with r0 = b / (2k): the sign of k that keeps r positive at the points.
    [k, -k].into_iter().find_map(|k| {
        let r0 = b / (2.0 * k);
        let on = local.iter().all(|&[x, y, z]| {
            let r = r0 + k * z;
            let d = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
            r > 0.0 && (d - r).abs() <= FLAT_TOL
        });
        on.then(|| m::atan(1.0 / k.abs()).to_degrees())
    })
}

/// The solution of the augmented system `rows` by Gaussian elimination with partial pivoting;
/// `None` when a pivot is zero or the result is not finite.
fn solve(mut rows: [[f64; N + 1]; N]) -> Option<[f64; N]> {
    for i in 0..N {
        let pivot = (i..N).max_by(|&r, &s| {
            let at = |r: usize| {
                rows.get(r)
                    .and_then(|row| row.get(i))
                    .map_or(0.0, |v| v.abs())
            };
            at(r).total_cmp(&at(s))
        })?;
        rows.swap(i, pivot);
        let top = *rows.get(i)?;
        let d = *top.get(i)?;
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        for (r, row) in rows.iter_mut().enumerate() {
            if r == i {
                continue;
            }
            let f = row.get(i).copied()? / d;
            for (cell, &t) in row.iter_mut().zip(&top) {
                *cell -= f * t;
            }
        }
    }
    let mut out = [0.0; N];
    for (i, (o, row)) in out.iter_mut().zip(&rows).enumerate() {
        *o = row.get(N)? / row.get(i)?;
    }
    out.iter().all(|x| x.is_finite()).then_some(out)
}
