//! Slope regions (D53): the cutter positions whose footprint covers part of a facet whose slope
//! lies in a range, so that a raster finishes the shallow part of a surface and a waterline the
//! steep rest.
//!
//! Source: a facet's slope is the angle between its normal (the cross product of two edges,
//! outward by the mesh's winding) and the tool axis, compared through its cosine; the footprint
//! test is the distance in the plane from a point to a triangle's projection (C. Ericson,
//! "Real-Time Collision Detection", Morgan Kaufmann 2005, §5.1.5, closest point on a triangle,
//! and §5.1.2 on a segment), over the facets in range held in a bounding volume hierarchy (the
//! same book, ch. 6; `pathcraft_mesh::Bvh`).
//!
//! **Why the footprint.** A cutter touches the part only inside its footprint, the disc of its
//! radius about its axis. So every position whose contact lies on a facet in the range is in
//! the region: an operation limited to it still makes every cut it would make on those facets,
//! and the region is conservative. A position whose footprint covers facets of both ranges lies
//! in both, so a raster up to 45° and a waterline from 45° overlap: along the dividing slope
//! both cut a band up to a cutter diameter wide, and at the foot of a steep wall that rises from
//! a floor the raster also rides up the wall as long as its footprint still holds the floor.
//!
//! Facets turned down (an overhang's underside, the part's base) are in no range: a cutter
//! dropped along +Z touches the part only on its upper envelope, which upward and vertical
//! facets make up (a contact on an edge between such a facet and one turned down lies on the
//! former too). Counting them would put every position over the part's base into a range that
//! reaches 90°.

use crate::StrategyError;
use crate::code;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Slope;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::Mesh;

/// A facet whose slope lies within this (in the cosine) of the range's end is in the range: the
/// ends are inclusive despite rounding.
pub(crate) const COS_TOL: f64 = 1e-12;

/// Whether a facet's slope against +Z lies in `slope` (the ends inclusive within
/// [`COS_TOL`]); a facet without area lies in no range.
pub(crate) fn facet_filter(slope: &Slope) -> impl Fn(&[Vec3; 3]) -> bool + use<> {
    let (lo, hi) = slope.range();
    // Slope θ in [lo, hi] is cos θ in [cos hi, cos lo].
    let (cos_lo, cos_hi) = (m::sin_cos_deg(lo).1, m::sin_cos_deg(hi).1);
    move |c: &[Vec3; 3]| {
        let n = (c[1] - c[0]).cross(c[2] - c[0]);
        let len = n.length();
        if len.is_nan() || len <= 0.0 {
            return false;
        }
        let cos = n.z / len;
        cos >= cos_hi - COS_TOL && cos <= cos_lo + COS_TOL
    }
}

/// The cutter positions whose footprint covers part of a facet in a slope range.
pub struct SlopeRegion {
    bvh: Bvh,
    reach: f64,
    facets: usize,
}

impl SlopeRegion {
    /// The region of `part`'s facets whose slope against +Z lies in `slope`, for a cutter of
    /// footprint radius `reach` (mm). `at` is the pointer of the `slope` field. A range no facet
    /// of the part lies in is `nothing_to_cut`.
    pub fn new(
        part: &Mesh,
        slope: &Slope,
        reach: f64,
        at: &str,
    ) -> Result<SlopeRegion, StrategyError> {
        let (lo, hi) = slope.range();
        if !(lo.is_finite()
            && hi.is_finite()
            && (0.0..=90.0).contains(&lo)
            && lo <= hi
            && hi <= 90.0)
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!("{lo}° to {hi}° is not a range of slopes from 0° to 90°"),
            ));
        }
        if !(reach.is_finite() && reach > 0.0) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!("the cutter's footprint radius {reach} mm is not above 0"),
            ));
        }
        let in_range = facet_filter(slope);
        let tris: Vec<[u32; 3]> = part
            .triangles()
            .iter()
            .zip(part.iter_triangles())
            .filter(|(_, c)| in_range(c))
            .map(|(t, _)| *t)
            .collect();
        let facets = tris.len();
        if facets == 0 {
            return Err(StrategyError::new(
                code::NOTHING_TO_CUT,
                at,
                format!("no facet of the part has a slope from {lo}° to {hi}°"),
            ));
        }
        let mesh = Mesh::new(part.vertices().to_vec(), tris)
            .map_err(|e| StrategyError::new(code::INVALID_VALUE, at, e.to_string()))?;
        let bvh = Bvh::new(&mesh).map_err(|e| StrategyError::new(e.code(), at, e.to_string()))?;
        Ok(SlopeRegion { bvh, reach, facets })
    }

    /// How many facets of the part lie in the range.
    pub fn facets(&self) -> usize {
        self.facets
    }

    /// Whether the cutter with its axis through `c` covers part of a facet in the range: some
    /// point of the facet's projection lies within the footprint radius of `c`.
    pub fn contains(&self, c: Vec2) -> bool {
        let r = self.reach;
        let mut found = false;
        self.bvh
            .for_each_in_xy(c - Vec2::new(r, r), c + Vec2::new(r, r), |_, t| {
                if !found && tri_dist(c, t) <= r {
                    found = true;
                }
            });
        found
    }
}

/// The distance in the plane from `p` to the projection of the triangle `t` (0 inside it).
fn tri_dist(p: Vec2, t: &[Vec3; 3]) -> f64 {
    let [a, b, c] = [t[0].xy(), t[1].xy(), t[2].xy()];
    let (d1, d2, d3) = (
        (b - a).cross(p - a),
        (c - b).cross(p - b),
        (a - c).cross(p - c),
    );
    let area = (b - a).cross(c - a);
    let inside = if area > 0.0 {
        d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0
    } else if area < 0.0 {
        d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0
    } else {
        // A projection without area (a vertical facet): its edges hold it.
        false
    };
    if inside {
        return 0.0;
    }
    seg_dist(p, a, b)
        .min(seg_dist(p, b, c))
        .min(seg_dist(p, c, a))
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit square floor at z = 0 (x in 0..1) beside a 60° ramp (x in 1..2), both facing up.
    fn floor_and_ramp() -> Mesh {
        let h = m::tan(m::deg_to_rad(60.0));
        let v = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, h),
            Vec3::new(2.0, 1.0, h),
        ];
        Mesh::new(v, vec![[0, 1, 2], [0, 2, 3], [1, 4, 5], [1, 5, 2]]).unwrap()
    }

    fn region(min: Option<f64>, max: Option<f64>, reach: f64) -> SlopeRegion {
        let s = Slope {
            min_deg: min,
            max_deg: max,
        };
        SlopeRegion::new(&floor_and_ramp(), &s, reach, "/slope").unwrap()
    }

    #[test]
    fn facets_are_chosen_by_their_slope_with_the_ends_inclusive() {
        assert_eq!(region(None, Some(45.0), 0.1).facets(), 2);
        assert_eq!(region(Some(45.0), None, 0.1).facets(), 2);
        assert_eq!(region(Some(60.0), Some(60.0), 0.1).facets(), 2);
        assert_eq!(region(Some(0.0), Some(0.0), 0.1).facets(), 2);
        let none = SlopeRegion::new(
            &floor_and_ramp(),
            &Slope {
                min_deg: Some(70.0),
                max_deg: None,
            },
            0.1,
            "/slope",
        );
        assert_eq!(none.err().map(|e| e.code), Some(code::NOTHING_TO_CUT));
        let bad = SlopeRegion::new(
            &floor_and_ramp(),
            &Slope {
                min_deg: Some(50.0),
                max_deg: Some(40.0),
            },
            0.1,
            "/x",
        );
        assert_eq!(
            bad.err().map(|e| (e.code, e.pointer)),
            Some((code::INVALID_VALUE, "/x".to_owned()))
        );
    }

    #[test]
    fn a_position_is_in_the_region_when_its_footprint_covers_a_facet_in_range() {
        // The shallow region (the floor) seen by a cutter of radius 0.3: up to 0.3 beyond x = 1.
        let shallow = region(None, Some(45.0), 0.3);
        assert!(shallow.contains(Vec2::new(0.5, 0.5)));
        assert!(shallow.contains(Vec2::new(1.29, 0.5)));
        assert!(!shallow.contains(Vec2::new(1.31, 0.5)));
        // Beyond a corner the distance is to the corner.
        assert!(shallow.contains(Vec2::new(-0.2, -0.2)));
        assert!(!shallow.contains(Vec2::new(-0.22, -0.22)));
        // The steep region (the ramp) from 0.7 on: both overlap from 0.7 to 1.3.
        let steep = region(Some(45.0), None, 0.3);
        assert!(!steep.contains(Vec2::new(0.69, 0.5)));
        assert!(steep.contains(Vec2::new(0.71, 0.5)));
        assert!(steep.contains(Vec2::new(2.29, 0.5)));
        for x in [0.71, 1.0, 1.29] {
            let p = Vec2::new(x, 0.5);
            assert!(shallow.contains(p) && steep.contains(p), "{x}");
        }
    }

    #[test]
    fn a_vertical_facet_counts_along_its_projection() {
        // A wall in the plane x = 0 (slope 90°) and a floor far away.
        let v = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 1.0),
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::new(6.0, 1.0, 0.0),
        ];
        let mesh = Mesh::new(v, vec![[0, 1, 2], [3, 4, 5]]).unwrap();
        let s = Slope {
            min_deg: Some(80.0),
            max_deg: None,
        };
        let r = SlopeRegion::new(&mesh, &s, 0.5, "/s").unwrap();
        assert_eq!(r.facets(), 1);
        assert!(r.contains(Vec2::new(0.49, 0.5)));
        assert!(r.contains(Vec2::new(-0.49, 0.5)));
        assert!(!r.contains(Vec2::new(0.51, 0.5)));
        assert!(!r.contains(Vec2::new(5.5, 0.2)));
    }
}
