//! The maths of `part.transform` (M2e.5): a part's transform changed by steps (move, turn,
//! mirror, uniform scale, lay flat), each an affine map composed onto it.
//!
//! Source: affine maps in homogeneous coordinates, their composition and a linear map about a
//! fixed point (Shirley and Marschner, *Fundamentals of Computer Graphics*, 3rd ed., §6.1–6.3);
//! the rotation by an angle about a unit axis, `R = cos θ I + sin θ [k]× + (1 − cos θ) k kᵀ`
//! (Rodrigues' formula, ibid. §6.2.4); the reflection in the plane with unit normal `n`,
//! `I − 2 n nᵀ` (Householder, "Unitary triangularization of a nonsymmetric matrix", J. ACM 5(4),
//! 1958); a map `M` given in a frame `R` (rows: the frame's axes in the job frame) is
//! `Rᵀ M R` in the job frame (change of basis, ibid. §6.5).
//!
//! **Exactness.** A turn by a multiple of 90° about a coordinate axis, a mirror in a coordinate
//! plane and a scale by a power of two give matrices of exact entries (`m::sin_cos_deg` is exact
//! there), so turning a part a quarter turn and back returns its transform byte for byte.
//! [`tidy`] then snaps every linear entry within [`SNAP`] of an integer to it (a picked face's
//! normal is a little off an axis) and rounds the moved column to the [`GRID`], the grid of the
//! placement presets, so the job file reads as typed.

use pathcraft_geom::m;

/// A row-major 3 × 4 affine transform, as a part's `transform`.
pub type Affine = [[f64; 4]; 3];
/// A row-major 3 × 3 matrix.
pub type Mat3 = [[f64; 3]; 3];

/// The grid the moved column is rounded to, mm (the placement presets' grid).
pub const GRID: f64 = 1e-4;
/// Grid steps per mm (exact in binary, unlike [`GRID`]).
const PER_MM: f64 = 1e4;
/// How close a linear entry must be to an integer to become it.
pub const SNAP: f64 = 1e-12;

pub const MAT_IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// `a ∘ b`: first `b`, then `a`.
pub fn compose(a: &Affine, b: &Affine) -> Affine {
    let mut out = [[0.0; 4]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            let mut s: f64 = (0..3).map(|k| a[i][k] * b[k][j]).sum();
            if j == 3 {
                s += a[i][3];
            }
            *v = s;
        }
    }
    out
}

/// A move by `d`.
pub fn translation(d: [f64; 3]) -> Affine {
    [
        [1.0, 0.0, 0.0, d[0]],
        [0.0, 1.0, 0.0, d[1]],
        [0.0, 0.0, 1.0, d[2]],
    ]
}

/// The linear map `l` about the fixed point `c`: `p ↦ l (p − c) + c`.
pub fn about(l: &Mat3, c: [f64; 3]) -> Affine {
    let mut out = [[0.0; 4]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        row[..3].copy_from_slice(&l[i]);
        let lc: f64 = (0..3).map(|k| l[i][k] * c[k]).sum();
        row[3] = c[i] - lc;
    }
    out
}

fn mul3(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn transpose(a: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = a[j][i];
        }
    }
    out
}

/// `m`, given in the frame whose rotation from the job frame is `r`, in the job frame:
/// `rᵀ m r`.
pub fn in_job_frame(r: &Mat3, m: &Mat3) -> Mat3 {
    mul3(&transpose(r), &mul3(m, r))
}

/// The vector `v`, given in the frame whose rotation from the job frame is `r`, in the job
/// frame: `rᵀ v`.
pub fn vector_in_job_frame(r: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| (0..3).map(|i| r[i][k] * v[i]).sum())
}

/// `v` scaled to length 1, or `None` for a zero or non-finite vector.
pub fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len.is_finite() && len > 0.0).then(|| v.map(|x| x / len))
}

/// Rodrigues' rotation by the angle of sine `s` and cosine `c` about the unit axis `k`.
fn rotation_sc(k: [f64; 3], s: f64, c: f64) -> Mat3 {
    let t = 1.0 - c;
    let [x, y, z] = k;
    [
        [c + t * x * x, t * x * y - s * z, t * x * z + s * y],
        [t * y * x + s * z, c + t * y * y, t * y * z - s * x],
        [t * z * x - s * y, t * z * y + s * x, c + t * z * z],
    ]
}

/// The turn by `degrees` (counter-clockwise looking against the axis) about the unit axis `k`.
pub fn turn(k: [f64; 3], degrees: f64) -> Mat3 {
    let (s, c) = m::sin_cos_deg(degrees);
    rotation_sc(k, s, c)
}

/// The mirror in the plane through the origin with unit normal `n`.
pub fn mirror(n: [f64; 3]) -> Mat3 {
    let mut out = MAT_IDENTITY;
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v -= 2.0 * n[i] * n[j];
        }
    }
    out
}

/// The uniform scale by `f`.
pub fn scale(f: f64) -> Mat3 {
    [[f, 0.0, 0.0], [0.0, f, 0.0], [0.0, 0.0, f]]
}

/// The turn that points the unit direction `d` down (−Z) by the shortest way: about the axis
/// `d × −Z`; half a turn about X when `d` points up; nothing when it already points down.
pub fn lay_flat(d: [f64; 3]) -> Mat3 {
    // cos θ = d · (0, 0, −1).
    let c = -d[2];
    // d × down = (−d_y, d_x, 0).
    let axis = [-d[1], d[0], 0.0];
    let s = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt();
    if s <= SNAP {
        return if c > 0.0 {
            MAT_IDENTITY
        } else {
            [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]
        };
    }
    rotation_sc(axis.map(|v| v / s), s, c)
}

/// `x` without a negative zero.
fn plus_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// `x` rounded to the [`GRID`]. Dividing the rounded count of grid steps by 10 000 gives the
/// double nearest the decimal, so 12.3456 prints as typed.
pub fn on_grid(x: f64) -> f64 {
    let steps = x * PER_MM;
    // Beyond 2⁵² steps a double has no finer digits to round away.
    if !steps.is_finite() || steps.abs() >= 4_503_599_627_370_496.0 {
        return plus_zero(x);
    }
    plus_zero(steps.round() / PER_MM)
}

/// The transform as it is stored: linear entries within [`SNAP`] of an integer snapped to it,
/// the moved column on the [`GRID`], no negative zeros.
pub fn tidy(t: &Affine) -> Affine {
    let mut out = *t;
    for row in out.iter_mut() {
        for v in row.iter_mut().take(3) {
            let r = v.round();
            if (*v - r).abs() <= SNAP {
                *v = r;
            }
            *v = plus_zero(*v);
        }
        row[3] = on_grid(row[3]);
    }
    out
}

/// Does `t` keep a drawing a drawing: does it only turn it about Z, mirror it in its plane,
/// scale it uniformly and move it (architecture §3, "Frames")? Its arcs then stay circular and
/// its plane level and its face up: a drawing is read along +Z, so one turned face down (a half
/// turn about X or Y, a mirror in its own plane's normal) would be read mirrored.
pub fn keeps_drawing_level(t: &Affine) -> bool {
    let [r0, r1, r2] = t;
    let (a, b, c, d) = (r0[0], r0[1], r1[0], r1[1]);
    let flat = r0[2] == 0.0 && r1[2] == 0.0 && r2[0] == 0.0 && r2[1] == 0.0;
    let s1 = (a * a + c * c).sqrt();
    let s2 = (b * b + d * d).sqrt();
    let similar = (s1 - s2).abs() <= 1e-9 * s1.max(s2) && (a * b + c * d).abs() <= 1e-9 * s1 * s2;
    let det = a * d - b * c;
    flat && similar && det != 0.0 && det.is_finite() && !faces_down(t)
}

/// Is a level drawing placed by `t` turned face down: does its normal point along −Z?
pub fn faces_down(t: &Affine) -> bool {
    t[2][2] < 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];
    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn apply(t: &Affine, p: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| (0..3).map(|k| t[i][k] * p[k]).sum::<f64>() + t[i][3])
    }

    fn lin(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| (0..3).map(|k| m[i][k] * v[k]).sum())
    }

    #[test]
    fn quarter_turns_are_exact_and_counter_clockwise() {
        assert_eq!(lin(&turn(Z, 90.0), X), Y);
        assert_eq!(lin(&turn(X, 90.0), Y), Z);
        assert_eq!(lin(&turn(Y, 90.0), Z), X);
        assert_eq!(
            turn(Z, 180.0),
            [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]]
        );
        // Four quarter turns are the identity, exactly.
        let q = turn(Y, 90.0);
        let full = mul3(&q, &mul3(&q, &mul3(&q, &q)));
        assert_eq!(full, MAT_IDENTITY);
    }

    #[test]
    fn a_general_turn_keeps_lengths() {
        let k = unit([1.0, 2.0, 3.0]).unwrap();
        let r = turn(k, 37.0);
        // The axis stays put; a vector keeps its length; the matrix is a rotation.
        let ka = lin(&r, k);
        assert!((0..3).all(|i| (ka[i] - k[i]).abs() < 1e-15));
        let p = lin(&r, [3.0, -1.0, 2.0]);
        let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((len - 14f64.sqrt()).abs() < 1e-14);
    }

    #[test]
    fn mirrors_flip_one_axis() {
        assert_eq!(
            mirror(X),
            [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
        let m = mirror(unit([1.0, 1.0, 0.0]).unwrap());
        let p = lin(&m, X);
        assert!((p[0]).abs() < 1e-15 && (p[1] + 1.0).abs() < 1e-15);
    }

    #[test]
    fn about_a_point_keeps_it_fixed() {
        let c = [10.0, 20.0, 5.0];
        let t = about(&turn(Z, 90.0), c);
        assert_eq!(apply(&t, c), c);
        assert_eq!(apply(&t, [11.0, 20.0, 5.0]), [10.0, 21.0, 5.0]);
    }

    #[test]
    fn compose_applies_the_right_one_first() {
        let t = compose(&translation([1.0, 0.0, 0.0]), &about(&scale(2.0), [0.0; 3]));
        assert_eq!(apply(&t, [1.0, 1.0, 1.0]), [3.0, 2.0, 2.0]);
    }

    #[test]
    fn lay_flat_points_the_direction_down() {
        for d in [X, Y, Z, [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]] {
            assert_eq!(lin(&lay_flat(d), d), [0.0, 0.0, -1.0], "{d:?}");
        }
        // Axis-aligned directions give exact quarter and half turns.
        assert_eq!(
            lay_flat(X),
            [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]
        );
        assert_eq!(lay_flat([0.0, 0.0, -1.0]), MAT_IDENTITY);
        let d = unit([1.0, -2.0, 0.5]).unwrap();
        let down = lin(&lay_flat(d), d);
        assert!(down[0].abs() < 1e-15 && down[1].abs() < 1e-15 && (down[2] + 1.0).abs() < 1e-15);
        // A face a little off an axis comes out exact after tidying.
        let d = unit([1e-14, 0.0, 1.0]).unwrap();
        let t = tidy(&about(&lay_flat(d), [0.0; 3]));
        assert_eq!(
            t,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, -1.0, 0.0, 0.0],
                [0.0, 0.0, -1.0, 0.0]
            ]
        );
    }

    #[test]
    fn a_frame_change_conjugates() {
        // A frame turned a quarter about Z: its X is the job's Y.
        let r = turn(Z, -90.0); // job → frame
        assert_eq!(vector_in_job_frame(&r, X), Y);
        // Mirroring in the frame's X mirrors in the job's Y.
        assert_eq!(in_job_frame(&r, &mirror(X)), mirror(Y));
    }

    #[test]
    fn tidy_snaps_and_rounds() {
        let t = tidy(&[
            [1.0 - 1e-15, 1e-17, -0.0, 12.345_600_000_1],
            [0.0, 1.0, 0.0, -0.000_04],
            [0.0, 0.0, 0.5, 1.0 / 3.0],
        ]);
        assert_eq!(
            t,
            [
                [1.0, 0.0, 0.0, 12.3456],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 0.5, 0.3333]
            ]
        );
        assert!(t[1][3].is_sign_positive() && t[0][2].is_sign_positive());
        assert_eq!(serde_json::to_string(&t[0][3]).unwrap(), "12.3456");
    }

    #[test]
    fn drawings_keep_level() {
        let id = about(&MAT_IDENTITY, [0.0; 3]);
        assert!(keeps_drawing_level(&id));
        assert!(keeps_drawing_level(&about(&turn(Z, 30.0), [1.0, 2.0, 0.0])));
        assert!(keeps_drawing_level(&about(&mirror(X), [1.0, 2.0, 0.0])));
        assert!(keeps_drawing_level(&about(&scale(3.0), [1.0, 2.0, 0.0])));
        assert!(!keeps_drawing_level(&about(&turn(X, 30.0), [0.0; 3])));
        assert!(!keeps_drawing_level(&about(&turn(Y, 90.0), [0.0; 3])));
        // Face down: half a turn about X or Y, or a mirror in the drawing's own plane.
        assert!(!keeps_drawing_level(&about(&turn(X, 180.0), [0.0; 3])));
        assert!(!keeps_drawing_level(&about(
            &turn(Y, 180.0),
            [1.0, 2.0, 0.0]
        )));
        assert!(!keeps_drawing_level(&about(&mirror(Z), [0.0; 3])));
        assert!(faces_down(&about(&turn(X, 180.0), [0.0; 3])));
        assert!(!faces_down(&about(&mirror(X), [0.0; 3])));
    }
}
