//! Exact-sign predicates on points: the orientation of three, and whether a fourth lies inside
//! the circle through three. A triangulation decided by rounded signs can cross or lose
//! edges; boundary samples are full of collinear and co-circular points (every arc), so
//! [`crate::medial_axis`] decides its triangulation with these.
//!
//! Source: J. R. Shewchuk, "Adaptive Precision Floating-Point Arithmetic and Fast Robust
//! Geometric Predicates" (Discrete & Computational Geometry 18, 1997): the error bounds of the
//! floating-point determinants (§4.3 `ccwerrboundA`, §4.4 `iccerrboundA`), Two-Sum
//! (Theorem 7), Two-Product with Dekker's split (Theorem 18), Grow-Expansion (Theorem 10)
//! and the in-circle determinant on the points' own coordinates (§4.4). Only the first
//! (rounded, with its error bound) and the last (exact) stage of the adaptive scheme are
//! implemented; the sign of a nonoverlapping expansion is the sign of its largest component.
//!
//! `crates/import/src/step/predicates.rs` holds the same orientation test for the STEP
//! tessellator; this copy exists because `geom` is the lower layer and the importer's is
//! private to it.

use crate::Vec2;

const EPSILON: f64 = f64::EPSILON / 2.0;
/// Shewchuk's `ccwerrboundA`.
const CCW_BOUND: f64 = (3.0 + 16.0 * EPSILON) * EPSILON;
/// Shewchuk's `iccerrboundA`.
const ICC_BOUND: f64 = (10.0 + 96.0 * EPSILON) * EPSILON;
/// 2^27 + 1, Dekker's splitter for 53-bit significands.
const SPLITTER: f64 = 134_217_729.0;

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    let bv = x - a;
    let av = x - bv;
    (x, (a - av) + (b - bv))
}

fn two_diff(a: f64, b: f64) -> (f64, f64) {
    let x = a - b;
    let bv = a - x;
    let av = x + bv;
    (x, (a - av) + (bv - b))
}

fn split(a: f64) -> (f64, f64) {
    let c = SPLITTER * a;
    let big = c - a;
    let hi = c - big;
    (hi, a - hi)
}

fn two_product(a: f64, b: f64) -> (f64, f64) {
    let x = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    let err = x - ah * bh - al * bh - ah * bl;
    (x, al * bl - err)
}

/// A nonoverlapping expansion: components of increasing magnitude whose exact sum is the
/// value. Zero components are dropped.
#[derive(Debug, Clone, Default)]
struct Exp(Vec<f64>);

impl Exp {
    /// Grow-Expansion: adds one double exactly.
    fn add(&mut self, b: f64) {
        let mut q = b;
        let mut w = 0;
        for i in 0..self.0.len() {
            let Some(&x) = self.0.get(i) else { break };
            let (s, err) = two_sum(q, x);
            q = s;
            if err != 0.0 {
                if let Some(slot) = self.0.get_mut(w) {
                    *slot = err;
                }
                w += 1;
            }
        }
        self.0.truncate(w);
        if q != 0.0 {
            self.0.push(q);
        }
    }

    fn add_exp(&mut self, o: &Exp, sign: f64) {
        for &x in &o.0 {
            self.add(sign * x);
        }
    }

    /// The exact product of two doubles.
    fn product(a: f64, b: f64) -> Exp {
        let mut e = Exp::default();
        let (hi, lo) = two_product(a, b);
        e.add(lo);
        e.add(hi);
        e
    }

    /// The exact product with another expansion.
    fn mul(&self, o: &Exp) -> Exp {
        let mut e = Exp::default();
        for &x in &self.0 {
            for &y in &o.0 {
                let (hi, lo) = two_product(x, y);
                e.add(lo);
                e.add(hi);
            }
        }
        e
    }

    /// `a·b − c·d`, exactly.
    fn minor(a: f64, b: f64, c: f64, d: f64) -> Exp {
        let mut e = Exp::product(a, b);
        e.add_exp(&Exp::product(c, d), -1.0);
        e
    }

    /// `a² + b²`, exactly.
    fn lift(a: f64, b: f64) -> Exp {
        let mut e = Exp::product(a, a);
        e.add_exp(&Exp::product(b, b), 1.0);
        e
    }

    /// The largest component: it has the sign of the sum.
    fn sign(&self) -> f64 {
        self.0.last().copied().unwrap_or(0.0)
    }
}

/// Twice the signed area of `a b c`: positive when counter-clockwise, negative when clockwise,
/// zero exactly when collinear. The value is the rounded determinant where its sign is certain
/// and otherwise the largest component of the exact one.
pub(crate) fn orient(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let left = (a.x - c.x) * (b.y - c.y);
    let right = (a.y - c.y) * (b.x - c.x);
    let det = left - right;
    let sum = left.abs() + right.abs();
    if det.abs() > CCW_BOUND * sum {
        return det;
    }
    // det = ax by − ax cy − bx ay + bx cy + cx ay − cx by.
    let mut e = Exp::minor(a.x, b.y, a.x, c.y);
    e.add_exp(&Exp::minor(b.x, c.y, b.x, a.y), 1.0);
    e.add_exp(&Exp::minor(c.x, a.y, c.x, b.y), 1.0);
    e.sign()
}

/// Positive when `d` lies strictly inside the circle through `a`, `b`, `c` (which must run
/// counter-clockwise), negative when outside, zero exactly when the four are co-circular. The
/// value is the rounded determinant where its sign is certain and otherwise the largest
/// component of the exact one.
pub(crate) fn incircle(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    let (adx, ady) = (a.x - d.x, a.y - d.y);
    let (bdx, bdy) = (b.x - d.x, b.y - d.y);
    let (cdx, cdy) = (c.x - d.x, c.y - d.y);
    let (bc1, bc2) = (bdx * cdy, cdx * bdy);
    let (ca1, ca2) = (cdx * ady, adx * cdy);
    let (ab1, ab2) = (adx * bdy, bdx * ady);
    let alift = adx * adx + ady * ady;
    let blift = bdx * bdx + bdy * bdy;
    let clift = cdx * cdx + cdy * cdy;
    let det = alift * (bc1 - bc2) + blift * (ca1 - ca2) + clift * (ab1 - ab2);
    let permanent = (bc1.abs() + bc2.abs()) * alift
        + (ca1.abs() + ca2.abs()) * blift
        + (ab1.abs() + ab2.abs()) * clift;
    if det.abs() > ICC_BOUND * permanent {
        return det;
    }
    // When every difference is exact (the usual case for points near each other), the
    // determinant of the differences is the cheaper exact form.
    let diffs = [
        two_diff(a.x, d.x),
        two_diff(a.y, d.y),
        two_diff(b.x, d.x),
        two_diff(b.y, d.y),
        two_diff(c.x, d.x),
        two_diff(c.y, d.y),
    ];
    if diffs.iter().all(|t| t.1 == 0.0) {
        let mut e = Exp::lift(adx, ady).mul(&Exp::minor(bdx, cdy, cdx, bdy));
        e.add_exp(
            &Exp::lift(bdx, bdy).mul(&Exp::minor(cdx, ady, adx, cdy)),
            1.0,
        );
        e.add_exp(
            &Exp::lift(cdx, cdy).mul(&Exp::minor(adx, bdy, bdx, ady)),
            1.0,
        );
        return e.sign();
    }
    // The 4×4 determinant on the coordinates themselves, expanded along the lifted column:
    // det = alift·bcd − blift·cda + clift·dab − dlift·abc, each a sum of 2×2 minors.
    let ab = Exp::minor(a.x, b.y, b.x, a.y);
    let bc = Exp::minor(b.x, c.y, c.x, b.y);
    let cd = Exp::minor(c.x, d.y, d.x, c.y);
    let da = Exp::minor(d.x, a.y, a.x, d.y);
    let ac = Exp::minor(a.x, c.y, c.x, a.y);
    let bd = Exp::minor(b.x, d.y, d.x, b.y);
    let sum3 = |x: &Exp, y: &Exp, z: &Exp, sz: f64| {
        let mut e = x.clone();
        e.add_exp(y, 1.0);
        e.add_exp(z, sz);
        e
    };
    let cda = sum3(&cd, &da, &ac, 1.0);
    let dab = sum3(&da, &ab, &bd, 1.0);
    let abc = sum3(&ab, &bc, &ac, -1.0);
    let bcd = sum3(&bc, &cd, &bd, -1.0);
    let mut e = Exp::lift(a.x, a.y).mul(&bcd);
    e.add_exp(&Exp::lift(b.x, b.y).mul(&cda), -1.0);
    e.add_exp(&Exp::lift(c.x, c.y).mul(&dab), 1.0);
    e.add_exp(&Exp::lift(d.x, d.y).mul(&abc), -1.0);
    e.sign()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn orientation_signs_are_exact() {
        let d = v(0.25, 0.75);
        assert_eq!(orient(Vec2::ZERO, d, v(0.5, 1.5)), 0.0);
        assert!(orient(Vec2::ZERO, d, v(0.5, 1.5 + 1e-15)) > 0.0);
        assert!(orient(Vec2::ZERO, d, v(0.5, 1.5 - 1e-15)) < 0.0);
        assert!(orient(Vec2::ZERO, v(1.0, 0.0), v(0.0, 1.0)) > 0.0);
        // Far from the origin the rounded determinant is noise; the exact sign is not.
        let o = v(1e7 + 0.1, 1e7 + 0.1);
        let p = v(1e7 + 0.3, 1e7 + 0.3);
        assert_eq!(orient(o, p, v(1e7 + 0.5, 1e7 + 0.5)), 0.0);
    }

    /// The in-circle sign by integer arithmetic, for points on a grid of 2⁻²⁰.
    fn incircle_int(p: [Vec2; 4]) -> i128 {
        let s = |x: f64| (x * (1u64 << 20) as f64) as i128;
        let [a, b, c, d] = p.map(|q| (s(q.x), s(q.y)));
        let (adx, ady) = (a.0 - d.0, a.1 - d.1);
        let (bdx, bdy) = (b.0 - d.0, b.1 - d.1);
        let (cdx, cdy) = (c.0 - d.0, c.1 - d.1);
        (adx * adx + ady * ady) * (bdx * cdy - cdx * bdy)
            + (bdx * bdx + bdy * bdy) * (cdx * ady - adx * cdy)
            + (cdx * cdx + cdy * cdy) * (adx * bdy - bdx * ady)
    }

    #[test]
    fn incircle_signs_are_exact() {
        let (a, b, c) = (v(1.0, 0.0), v(0.0, 1.0), v(-1.0, 0.0));
        assert!(incircle(a, b, c, v(0.0, 0.0)) > 0.0);
        assert!(incircle(a, b, c, v(0.0, -2.0)) < 0.0);
        assert_eq!(incircle(a, b, c, v(0.0, -1.0)), 0.0);
        assert!(incircle(a, b, c, v(0.0, -1.0 + 1e-15)) > 0.0);
        assert!(incircle(a, b, c, v(0.0, -1.0 - 1e-15)) < 0.0);
        // Co-circular and nearly co-circular points on a grid, near and far from the origin
        // (far ones have inexact differences and take the 4×4 form), against integers.
        let unit = 1.0 / (1u64 << 20) as f64;
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) % n
        };
        let mut zeros = 0;
        for round in 0..4000 {
            let off = if round % 2 == 0 { 0.0 } else { 3.0e6 + 0.5 };
            // Points of the circle x² + y² = 25·k² on the grid, moved by a few units.
            let k = (1 + next(1000)) as f64;
            let ring = [
                (3.0, 4.0),
                (-4.0, 3.0),
                (-3.0, -4.0),
                (4.0, -3.0),
                (5.0, 0.0),
                (0.0, 5.0),
                (0.0, -5.0),
                (-5.0, 0.0),
            ];
            let mut pick = |jitter: bool| {
                let (x, y) = ring[next(8) as usize];
                let j = if jitter { next(3) as f64 - 1.0 } else { 0.0 };
                v(off + (x * k + j) * unit, off + (y * k) * unit)
            };
            let (p, q, r) = (pick(false), pick(false), pick(false));
            let o = orient(p, q, r);
            if o == 0.0 {
                continue;
            }
            let (p, q) = if o > 0.0 { (p, q) } else { (q, p) };
            let d = pick(true);
            let want = incircle_int([p, q, r, d]);
            let got = incircle(p, q, r, d);
            assert_eq!(
                got.partial_cmp(&0.0),
                want.partial_cmp(&0),
                "{p} {q} {r} {d}: {got} vs {want}"
            );
            zeros += usize::from(want == 0);
        }
        assert!(zeros > 100, "{zeros}");
    }
}
