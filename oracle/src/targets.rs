//! The part's target faces (M2h.13, docs/oracle.md §2 step 4): which leftover the program was
//! asked to remove when the job finishes only some faces of the part.
//!
//! A leftover cell's stock top is attributed to the part triangle nearest to it, the point the
//! normal leftover measure (D54) is taken from. It belongs to the target unless a non-target
//! triangle is nearer than every target triangle by more than the margin (`tol.gouge`): a tie,
//! and anything within the margin of a target triangle, counts as target, the side that reports.
//!
//! Source: closest point on a triangle, C. Ericson, "Real-Time Collision Detection" (2005),
//! §5.1.5, through [`crate::solid::Bvh`] (median-split BVH, Ericson §6.2), one tree over the
//! target triangles and one over the rest.

use crate::solid::Bvh;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// The part split into its target triangles and the rest.
pub(crate) struct Targets {
    target: Bvh,
    /// `None` when every triangle is a target: nothing is excused.
    other: Option<Bvh>,
    margin: f64,
}

impl Targets {
    /// The split of `part` by `mask` (one entry per triangle, `true`: target); the caller has
    /// checked its length. `margin` is the distance by which a non-target triangle must be
    /// nearer than every target one.
    pub(crate) fn new(part: &Mesh, mask: &[bool], margin: f64) -> Targets {
        let (mut target, mut other) = (Vec::new(), Vec::new());
        for (t, &m) in part.iter_triangles().zip(mask) {
            if m { target.push(t) } else { other.push(t) }
        }
        Targets {
            target: Bvh::from_triangles(target),
            other: (!other.is_empty()).then(|| Bvh::from_triangles(other)),
            margin,
        }
    }

    /// Whether stock at `p` is leftover on a non-target face: some non-target triangle is
    /// nearer to `p` than every target triangle by more than the margin.
    pub(crate) fn excuses(&self, p: Vec3) -> bool {
        let Some(other) = &self.other else {
            return false;
        };
        let to_target = self.target.distance(p);
        let to_other = other.distance_within(p, to_target);
        to_other + self.margin < to_target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10 mm square floor at z = 0 (two triangles) and a wall on x = 10 (two triangles).
    fn floor_and_wall() -> Mesh {
        let v = Vec3::new;
        let vertices = vec![
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            v(0.0, 10.0, 0.0),
            v(10.0, 10.0, 10.0),
            v(10.0, 0.0, 10.0),
        ];
        Mesh::new(vertices, vec![[0, 1, 2], [0, 2, 3], [1, 2, 4], [1, 4, 5]]).expect("a valid mesh")
    }

    #[test]
    fn the_nearest_face_decides_and_a_tie_reports() {
        let m = floor_and_wall();
        let wall_only = Targets::new(&m, &[false, false, true, true], 0.01);
        // 1 mm above the floor, 5 mm from the wall: the floor's, excused.
        assert!(wall_only.excuses(Vec3::new(5.0, 5.0, 1.0)));
        // 1 mm from the wall, 5 mm above the floor: the wall's, judged.
        assert!(!wall_only.excuses(Vec3::new(9.0, 5.0, 5.0)));
        // As far from both (2 mm): a tie, judged.
        assert!(!wall_only.excuses(Vec3::new(8.0, 5.0, 2.0)));
        // Nearer the floor by less than the margin: judged.
        assert!(!wall_only.excuses(Vec3::new(8.0, 5.0, 1.995)));
        // Nearer the floor by more than the margin: excused.
        assert!(wall_only.excuses(Vec3::new(8.0, 5.0, 1.985)));
        // Every triangle a target: nothing is excused.
        let all = Targets::new(&m, &[true; 4], 0.01);
        assert!(!all.excuses(Vec3::new(5.0, 5.0, 1.0)));
    }
}
