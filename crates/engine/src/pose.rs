//! A part's pose expressed by its anchor (D87, M2g.15): the anchor is a point of the part's own
//! frame, its position is where the part's `transform` puts that point in the job frame, and a
//! turn of the pose keeps it there. `transform` alone places the part; the anchor only says how
//! its place is read and typed, so no geometry, plan or program depends on it.
//!
//! Source: an affine map `p ↦ M p + t` in homogeneous coordinates and its fixed point under a
//! linear map about a point (Shirley and Marschner, *Fundamentals of Computer Graphics*, 3rd
//! ed., §6.1–6.3). `M` is the whole linear part of the transform (rotation, scale and mirror),
//! never assumed to be a rotation, and nothing here singles out an axis (AGENTS.md rule 7).

use crate::transform::Affine;
use crate::transform::Mat3;

/// A box `(min, max)`, mm.
pub type Box3 = ([f64; 3], [f64; 3]);

/// Where the transform `t` puts the point `a` of the part's own frame: `M a + t`, the position
/// of a part whose anchor is `a`.
pub fn position(t: &Affine, a: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| (0..3).map(|k| t[i][k] * a[k]).sum::<f64>() + t[i][3])
}

/// The transform `t` moved so that its point `a` lands at `p`: its linear part kept, its move
/// `p − M a`.
pub fn with_position(t: &Affine, a: [f64; 3], p: [f64; 3]) -> Affine {
    let mut out = *t;
    let ma = [0, 1, 2].map(|i| (0..3).map(|k| t[i][k] * a[k]).sum::<f64>());
    for (i, row) in out.iter_mut().enumerate() {
        row[3] = p[i] - ma[i];
    }
    out
}

/// The transform `t` with the linear part `m` in place of its own, its point `a` kept where
/// it is: the pose turned (scaled, mirrored) about its anchor.
pub fn with_linear(t: &Affine, a: [f64; 3], m: &Mat3) -> Affine {
    let p = position(t, a);
    let mut out = *t;
    for (row, l) in out.iter_mut().zip(m) {
        row[..3].copy_from_slice(l);
    }
    with_position(&out, a, p)
}

/// The linear part of `t`.
pub fn linear(t: &Affine) -> Mat3 {
    [0, 1, 2].map(|i| [t[i][0], t[i][1], t[i][2]])
}

/// The anchor's point in the part's own frame, for a part whose own box (file coordinates
/// after unit conversion) runs from `own.0` to `own.1` and which `t` places. This is the one
/// place the frame of the anchor's box is chosen (D87): the own frame, so that the anchor is a
/// point of the part, moving and turning with it, and a change of `t` leaves it the same point.
/// A flat part's box is flat, so its levels along that axis are one point.
pub fn anchor_point(anchor: &pathcraft_job::Anchor, own: Box3, _t: &Affine) -> [f64; 3] {
    anchor.point(own.0, own.1)
}
