//! The length of a joint-linear move's tip path against a dense polyline through `kin::fk`.

use super::*;
use crate::dialects;
use crate::simultaneous::tests::q;
use crate::simultaneous::tests::with_ctx;

/// The length of the polyline through `n + 1` poses of the joint-linear move from `a` to `b`.
fn polyline(c: &MoveCtx<'_>, a: &Joints, b: &Joints, n: usize) -> f64 {
    let at = |t: f64| {
        let v = a.0.iter().zip(&b.0).map(|(x, y)| x + (y - x) * t).collect();
        pathcraft_kin::fk(c.chain, &Joints(v)).unwrap().p
    };
    (0..n)
        .map(|i| (at((i + 1) as f64 / n as f64) - at(i as f64 / n as f64)).length())
        .sum()
}

#[test]
fn the_tip_paths_length_matches_a_dense_polyline() {
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        for (a, b) in [
            // A helix about the axis, a turn alone, linear travel alone, and mixed moves across
            // the axis, one past a whole turn.
            (q(c, 10.0, 0.0, 24.0, 0.0), q(c, 20.0, 0.0, 24.0, 90.0)),
            (q(c, 0.0, 0.0, 30.0, 0.0), q(c, 0.0, 0.0, 30.0, -45.0)),
            (q(c, 0.0, 3.0, 30.0, 10.0), q(c, 25.0, -4.0, 12.0, 10.0)),
            (q(c, -5.0, 8.0, 20.0, 0.0), q(c, 15.0, -8.0, 26.0, 60.0)),
            (q(c, 0.0, -2.0, 6.0, 350.0), q(c, 40.0, 5.0, 15.0, 760.0)),
        ] {
            let l = path_length(c, &a, &b).unwrap();
            let dense = polyline(c, &a, &b, 200_000);
            assert!((l - dense).abs() <= 1e-6 * dense.max(1.0), "{l} vs {dense}");
        }
    });
}
