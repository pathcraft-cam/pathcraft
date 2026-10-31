//! B-spline and NURBS curves and surfaces: points and derivatives up to the second order.
//!
//! Source: L. Piegl and W. Tiller, "The NURBS Book", 2nd ed., 1997: the knot span (A2.1), the
//! basis functions and their derivatives (A2.3), curve and surface derivatives in homogeneous
//! coordinates (§3.3, §3.5) and the rational quotient rule (§4.3, eqs. 4.8 and 4.20); ISO
//! 10303-42 §4.4 (`b_spline_curve_with_knots`, `b_spline_surface_with_knots`, the rational
//! variants' weights; knots with multiplicities).

use pathcraft_geom::Vec3;

/// Highest degree read (the basis functions of a span cost (degree + 1)²).
pub(super) const MAX_DEGREE: usize = 25;

/// A knot vector of a given degree, with its multiplicities expanded.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Knots {
    pub degree: usize,
    pub knots: Vec<f64>,
}

impl Knots {
    /// From the distinct knots and their multiplicities, for `n` control points. Errors are
    /// messages for the caller to attach to the entity.
    pub(super) fn new(
        degree: usize,
        mults: &[usize],
        values: &[f64],
        n: usize,
    ) -> Result<Knots, String> {
        if degree == 0 || degree > MAX_DEGREE {
            return Err(format!(
                "a B-spline of degree {degree} (1 to {MAX_DEGREE} are read)"
            ));
        }
        if mults.len() != values.len() || values.len() < 2 {
            return Err("knots and multiplicities do not match".into());
        }
        let mut knots = Vec::new();
        let mut last = f64::NEG_INFINITY;
        for (&m, &k) in mults.iter().zip(values) {
            if !k.is_finite() || k < last || m == 0 || m > degree + 1 {
                return Err("the knots are not a valid knot vector".into());
            }
            last = k;
            for _ in 0..m {
                knots.push(k);
            }
        }
        if knots.len() != n + degree + 1 || n < degree + 1 {
            return Err(format!(
                "{} knots for {n} control points of degree {degree}",
                knots.len()
            ));
        }
        let k = Knots { degree, knots };
        let (lo, hi) = k.domain();
        if hi.is_nan() || lo.is_nan() || hi <= lo {
            return Err("the knot vector spans no parameter range".into());
        }
        Ok(k)
    }

    /// Uniform (`clamped` false) or quasi-uniform (clamped) knots for `n` control points
    /// (ISO 10303-42: `uniform_curve`, `quasi_uniform_curve`, and Bézier, which is quasi-uniform
    /// with one span).
    pub(super) fn implicit(degree: usize, n: usize, clamped: bool) -> Result<Knots, String> {
        if degree == 0 || degree > MAX_DEGREE || n < degree + 1 {
            return Err(format!("{n} control points of degree {degree}"));
        }
        let knots: Vec<f64> = if clamped {
            let inner = n - degree;
            (0..n + degree + 1)
                .map(|i| (i.saturating_sub(degree)).min(inner) as f64)
                .collect()
        } else {
            (0..n + degree + 1)
                .map(|i| i as f64 - degree as f64)
                .collect()
        };
        Ok(Knots { degree, knots })
    }

    /// The parameter range `[u_p, u_n]`.
    pub(super) fn domain(&self) -> (f64, f64) {
        let p = self.degree;
        let n = self.knots.len().saturating_sub(p + 1);
        (
            self.knots.get(p).copied().unwrap_or(0.0),
            self.knots.get(n).copied().unwrap_or(0.0),
        )
    }

    /// The distinct knots inside and at the ends of the domain.
    pub(super) fn breaks(&self) -> Vec<f64> {
        let (lo, hi) = self.domain();
        let mut out: Vec<f64> = Vec::new();
        for &k in &self.knots {
            if k >= lo && k <= hi && out.last().is_none_or(|&l| k > l) {
                out.push(k);
            }
        }
        out
    }

    /// The span index `i` with `knots[i] <= u < knots[i + 1]` (A2.1), `u` clamped to the domain.
    fn span(&self, u: f64) -> usize {
        let p = self.degree;
        let n = self.knots.len().saturating_sub(p + 1); // number of control points
        let (lo, hi) = self.domain();
        let u = u.clamp(lo, hi);
        if u >= hi {
            // The last non-empty span.
            let mut i = n.saturating_sub(1);
            while i > p && self.knots.get(i).copied().unwrap_or(0.0) >= hi {
                i -= 1;
            }
            return i;
        }
        let (mut low, mut high) = (p, n);
        while high - low > 1 {
            let mid = (low + high) / 2;
            if u < self.knots.get(mid).copied().unwrap_or(0.0) {
                high = mid;
            } else {
                low = mid;
            }
        }
        low
    }

    /// The span and the non-zero basis functions with their first and second derivatives at
    /// `u` (A2.3): `ders[k][j]` is the k-th derivative of `N_{span - p + j}`.
    // Every index is below degree + 1, the length of the arrays (A2.3's loop bounds).
    #[allow(clippy::indexing_slicing, clippy::needless_range_loop)]
    fn basis(&self, u: f64) -> (usize, [Vec<f64>; 3]) {
        let p = self.degree;
        let span = self.span(u);
        let (lo, hi) = self.domain();
        let u = u.clamp(lo, hi);
        let k = |i: usize| self.knots.get(i).copied().unwrap_or(0.0);
        let mut ndu = vec![vec![0.0; p + 1]; p + 1];
        let mut left = vec![0.0; p + 1];
        let mut right = vec![0.0; p + 1];
        ndu[0][0] = 1.0;
        for j in 1..=p {
            left[j] = u - k(span + 1 - j);
            right[j] = k(span + j) - u;
            let mut saved = 0.0;
            for r in 0..j {
                ndu[j][r] = right[r + 1] + left[j - r];
                let temp = if ndu[j][r] != 0.0 {
                    ndu[r][j - 1] / ndu[j][r]
                } else {
                    0.0
                };
                ndu[r][j] = saved + right[r + 1] * temp;
                saved = left[j - r] * temp;
            }
            ndu[j][j] = saved;
        }
        let nders = 2.min(p);
        let mut ders = [vec![0.0; p + 1], vec![0.0; p + 1], vec![0.0; p + 1]];
        for j in 0..=p {
            ders[0][j] = ndu[j][p];
        }
        let mut a = [vec![0.0; p + 1], vec![0.0; p + 1]];
        for r in 0..=p {
            let (mut s1, mut s2) = (0usize, 1usize);
            a[0][0] = 1.0;
            for kk in 1..=nders {
                let mut d = 0.0;
                let rk = r as isize - kk as isize;
                let pk = p - kk;
                if r >= kk {
                    let rk = rk as usize;
                    a[s2][0] = if ndu[pk + 1][rk] != 0.0 {
                        a[s1][0] / ndu[pk + 1][rk]
                    } else {
                        0.0
                    };
                    d = a[s2][0] * ndu[rk][pk];
                }
                let j1 = if rk >= -1 { 1 } else { (-rk) as usize };
                let j2 = if (r as isize - 1) <= pk as isize {
                    kk - 1
                } else {
                    p - r
                };
                for j in j1..=j2 {
                    let idx = (rk + j as isize) as usize;
                    a[s2][j] = if ndu[pk + 1][idx] != 0.0 {
                        (a[s1][j] - a[s1][j - 1]) / ndu[pk + 1][idx]
                    } else {
                        0.0
                    };
                    d += a[s2][j] * ndu[idx][pk];
                }
                if r <= pk {
                    a[s2][kk] = if ndu[pk + 1][r] != 0.0 {
                        -a[s1][kk - 1] / ndu[pk + 1][r]
                    } else {
                        0.0
                    };
                    d += a[s2][kk] * ndu[r][pk];
                }
                ders[kk][r] = d;
                std::mem::swap(&mut s1, &mut s2);
            }
        }
        let mut f = p as f64;
        for kk in 1..=nders {
            for v in ders[kk].iter_mut() {
                *v *= f;
            }
            f *= (p - kk) as f64;
        }
        (span, ders)
    }
}

/// The `k`-th derivative of the `i`-th basis function of a span.
fn at(ders: &[Vec<f64>; 3], k: usize, i: usize) -> f64 {
    ders.get(k).and_then(|d| d.get(i)).copied().unwrap_or(0.0)
}

/// A homogeneous control point: `(w x, w y, w z, w)`.
pub(super) type Hom = [f64; 4];

fn add_scaled(acc: &mut Hom, p: &Hom, s: f64) {
    for (a, b) in acc.iter_mut().zip(p) {
        *a += s * b;
    }
}

/// Point and derivatives from homogeneous ones (A, A', A'' with weights w, w', w'').
fn rational(h: [Hom; 3]) -> Option<[Vec3; 3]> {
    let v = |a: &Hom| Vec3::new(a[0], a[1], a[2]);
    let [a0, a1, a2] = h;
    let w = a0[3];
    if w.is_nan() || w <= 0.0 {
        return None;
    }
    let c = v(&a0) * (1.0 / w);
    let c1 = (v(&a1) - c * a1[3]) * (1.0 / w);
    let c2 = (v(&a2) - c1 * (2.0 * a1[3]) - c * a2[3]) * (1.0 / w);
    Some([c, c1, c2])
}

/// A B-spline or NURBS curve.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BCurve {
    pub knots: Knots,
    pub ctrl: Vec<Hom>,
}

impl BCurve {
    /// The point and its first and second derivatives at `t`.
    pub(super) fn eval(&self, t: f64) -> [Vec3; 3] {
        let (span, ders) = self.knots.basis(t);
        let p = self.knots.degree;
        let mut h = [[0.0; 4]; 3];
        #[allow(clippy::needless_range_loop)] // j indexes the basis and the points.
        for j in 0..=p {
            let Some(cp) = (span + j).checked_sub(p).and_then(|i| self.ctrl.get(i)) else {
                continue;
            };
            for (k, hk) in h.iter_mut().enumerate() {
                add_scaled(hk, cp, at(&ders, k, j));
            }
        }
        rational(h).unwrap_or([Vec3::ZERO; 3])
    }

    pub(super) fn domain(&self) -> (f64, f64) {
        self.knots.domain()
    }
}

/// A B-spline or NURBS surface; `ctrl[i][j]` is the point of the i-th u and j-th v index.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BSurface {
    pub u: Knots,
    pub v: Knots,
    pub ctrl: Vec<Vec<Hom>>,
}

/// A surface point with its derivatives: `[S, Su, Sv, Suu, Suv, Svv]`.
pub(super) type D2 = [Vec3; 6];

impl BSurface {
    pub(super) fn eval(&self, u: f64, v: f64) -> D2 {
        let (su, du) = self.u.basis(u);
        let (sv, dv) = self.v.basis(v);
        let (p, q) = (self.u.degree, self.v.degree);
        // Homogeneous S, Su, Sv, Suu, Suv, Svv.
        let mut h = [[0.0; 4]; 6];
        #[allow(clippy::needless_range_loop)] // i and j index two arrays and the grid.
        for i in 0..=p {
            let Some(row) = (su + i).checked_sub(p).and_then(|r| self.ctrl.get(r)) else {
                continue;
            };
            for j in 0..=q {
                let Some(cp) = (sv + j).checked_sub(q).and_then(|c| row.get(c)) else {
                    continue;
                };
                let (n0, n1, n2) = (at(&du, 0, i), at(&du, 1, i), at(&du, 2, i));
                let (m0, m1, m2) = (at(&dv, 0, j), at(&dv, 1, j), at(&dv, 2, j));
                add_scaled(&mut h[0], cp, n0 * m0);
                add_scaled(&mut h[1], cp, n1 * m0);
                add_scaled(&mut h[2], cp, n0 * m1);
                add_scaled(&mut h[3], cp, n2 * m0);
                add_scaled(&mut h[4], cp, n1 * m1);
                add_scaled(&mut h[5], cp, n0 * m2);
            }
        }
        let vec = |a: &Hom| Vec3::new(a[0], a[1], a[2]);
        let w = h[0][3];
        if w.is_nan() || w <= 0.0 {
            return [Vec3::ZERO; 6];
        }
        let inv = 1.0 / w;
        let s = vec(&h[0]) * inv;
        let s_u = (vec(&h[1]) - s * h[1][3]) * inv;
        let s_v = (vec(&h[2]) - s * h[2][3]) * inv;
        let s_uu = (vec(&h[3]) - s_u * (2.0 * h[1][3]) - s * h[3][3]) * inv;
        let s_uv = (vec(&h[4]) - s_u * h[2][3] - s_v * h[1][3] - s * h[4][3]) * inv;
        let s_vv = (vec(&h[5]) - s_v * (2.0 * h[2][3]) - s * h[5][3]) * inv;
        [s, s_u, s_v, s_uu, s_uv, s_vv]
    }

    pub(super) fn domain(&self) -> ((f64, f64), (f64, f64)) {
        (self.u.domain(), self.v.domain())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn a_clamped_quadratic_is_a_parabola() {
        // Control points (0,0), (1,2), (2,0): C(t) = (2t, 4t(1 - t)) on [0, 1].
        let knots = Knots::new(2, &[3, 3], &[0.0, 1.0], 3).unwrap();
        let ctrl = vec![
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 2.0, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0],
        ];
        let c = BCurve { knots, ctrl };
        for t in [0.0, 0.25, 0.5, 0.9, 1.0] {
            let [p, d1, d2] = c.eval(t);
            assert!(
                close(p, Vec3::new(2.0 * t, 4.0 * t * (1.0 - t), 0.0)),
                "{t}"
            );
            assert!(close(d1, Vec3::new(2.0, 4.0 - 8.0 * t, 0.0)), "{t}");
            assert!(close(d2, Vec3::new(0.0, -8.0, 0.0)), "{t}");
        }
    }

    #[test]
    fn a_rational_quadratic_is_a_quarter_circle() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let knots = Knots::new(2, &[3, 3], &[0.0, 1.0], 3).unwrap();
        let ctrl = vec![[1.0, 0.0, 0.0, 1.0], [w, w, 0.0, w], [0.0, 1.0, 0.0, 1.0]];
        let c = BCurve { knots, ctrl };
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            let [p, d1, _] = c.eval(t);
            assert!((p.length() - 1.0).abs() < 1e-12, "{t}");
            assert!(p.dot(d1).abs() < 1e-9, "{t}");
        }
    }

    #[test]
    fn surface_derivatives_match_differences() {
        let knots = Knots::new(2, &[3, 1, 3], &[0.0, 0.5, 1.0], 4).unwrap();
        let ctrl: Vec<Vec<Hom>> = (0..4)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let w = 1.0 + 0.1 * f64::from(i * j);
                        let z = f64::from((i * 3 + j * 5) % 4);
                        [f64::from(i) * w, f64::from(j) * w, z * w, w]
                    })
                    .collect()
            })
            .collect();
        let s = BSurface {
            u: knots.clone(),
            v: knots,
            ctrl,
        };
        let h = 1e-5;
        for (u, v) in [(0.3, 0.7), (0.6, 0.2), (0.1, 0.1)] {
            let d = s.eval(u, v);
            let du = (s.eval(u + h, v)[0] - s.eval(u - h, v)[0]) * (0.5 / h);
            let dv = (s.eval(u, v + h)[0] - s.eval(u, v - h)[0]) * (0.5 / h);
            let duu = (s.eval(u + h, v)[1] - s.eval(u - h, v)[1]) * (0.5 / h);
            let duv = (s.eval(u, v + h)[1] - s.eval(u, v - h)[1]) * (0.5 / h);
            let dvv = (s.eval(u, v + h)[2] - s.eval(u, v - h)[2]) * (0.5 / h);
            for (a, b) in [
                (d[1], du),
                (d[2], dv),
                (d[3], duu),
                (d[4], duv),
                (d[5], dvv),
            ] {
                assert!((a - b).length() < 1e-5, "{a} {b}");
            }
        }
    }

    #[test]
    fn bad_knots_are_errors() {
        assert!(Knots::new(2, &[3, 3], &[1.0, 0.0], 3).is_err());
        assert!(Knots::new(2, &[3, 2], &[0.0, 1.0], 3).is_err());
        assert!(Knots::new(0, &[1, 1], &[0.0, 1.0], 1).is_err());
        assert!(Knots::new(2, &[3, 3], &[0.0, 0.0], 3).is_err());
        assert!(Knots::new(2, &[4, 3], &[0.0, 1.0], 4).is_err());
        assert!(Knots::new(2, &[3, 3], &[0.0, f64::NAN], 3).is_err());
    }
}
