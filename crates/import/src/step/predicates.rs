//! The orientation of three points with the exact sign, whatever the rounding: the boundary of
//! a face in its parameter domain is full of collinear and nearly collinear samples (a circle
//! on a cylinder is a line of constant v), and a triangulation decided by rounded signs can
//! drop or cross them.
//!
//! Source: J. R. Shewchuk, "Adaptive Precision Floating-Point Arithmetic and Fast Robust
//! Geometric Predicates" (Discrete & Computational Geometry 18, 1997): the error bound of the
//! floating-point determinant (§4.3, `ccwerrboundA`), Two-Sum (Theorem 7), Two-Product with
//! Dekker's split (Theorem 18) and Grow-Expansion (Theorem 10); the sign of a nonoverlapping
//! expansion is the sign of its largest component.

use pathcraft_geom::Vec2;

const EPSILON: f64 = f64::EPSILON / 2.0;
/// Shewchuk's `ccwerrboundA`.
const CCW_BOUND: f64 = (3.0 + 16.0 * EPSILON) * EPSILON;
/// 2^27 + 1, Dekker's splitter for 53-bit significands.
const SPLITTER: f64 = 134_217_729.0;

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    let bv = x - a;
    let av = x - bv;
    (x, (a - av) + (b - bv))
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

/// Twice the signed area of `a b c`: positive when counter-clockwise, negative when clockwise,
/// zero exactly when collinear. The value is the rounded determinant where its sign is certain
/// and otherwise the largest component of the exact one.
pub(super) fn orient(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let left = (a.x - c.x) * (b.y - c.y);
    let right = (a.y - c.y) * (b.x - c.x);
    let det = left - right;
    let sum = left.abs() + right.abs();
    if det.abs() > CCW_BOUND * sum {
        return det;
    }
    // det = ax by - ax cy - bx ay + bx cy + cx ay - cx by, each product exact as two doubles.
    let mut e: Vec<f64> = Vec::with_capacity(13);
    let mut grow = |b: f64| {
        let mut q = b;
        for x in e.iter_mut() {
            let (s, err) = two_sum(q, *x);
            *x = err;
            q = s;
        }
        e.push(q);
    };
    for (p, q, sign) in [
        (a.x, b.y, 1.0),
        (a.x, c.y, -1.0),
        (b.x, a.y, -1.0),
        (b.x, c.y, 1.0),
        (c.x, a.y, 1.0),
        (c.x, b.y, -1.0),
    ] {
        let (hi, lo) = two_product(p, q);
        grow(sign * lo);
        grow(sign * hi);
    }
    e.iter().rev().copied().find(|&x| x != 0.0).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_are_exact_near_collinear() {
        let a = Vec2::new(0.1, 0.1);
        let b = Vec2::new(0.3, 0.3);
        // Exactly on the line through a and b in binary? Not for 0.1-steps: decide exactly.
        let c = Vec2::new(0.5, 0.5);
        let o = orient(a, b, c);
        // The rounded inputs are not collinear; the exact sign must match rational arithmetic
        // on the stored values: (b - a) x (c - a).
        let exact = {
            // Compute with i128 on the binary representations scaled by 2^60.
            let s = |x: f64| (x * (1u64 << 60) as f64) as i128;
            let (ax, ay, bx, by, cx, cy) = (s(a.x), s(a.y), s(b.x), s(b.y), s(c.x), s(c.y));
            (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
        };
        assert_eq!(o.partial_cmp(&0.0), (exact as f64).partial_cmp(&0.0));
        // Truly collinear points are zero.
        let d = Vec2::new(0.25, 0.75);
        let e = Vec2::new(0.5, 1.5);
        assert_eq!(orient(Vec2::ZERO, d, e), 0.0);
        assert!(orient(Vec2::ZERO, d, Vec2::new(0.5, 1.5 + 1e-15)) > 0.0);
        assert!(orient(Vec2::ZERO, d, Vec2::new(0.5, 1.5 - 1e-15)) < 0.0);
        assert!(orient(Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)) > 0.0);
    }
}
