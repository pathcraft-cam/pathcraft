//! Slope regions (D53, D160): a raster or a waterline limited to where the part has a slope in a
//! range, so that a raster finishes the shallow part of a surface and a waterline the steep rest.
//! A cutter position belongs to the region when its contact with the part lies on a facet whose
//! slope is in the range (D160).
//!
//! Source: a facet's slope is the angle between its normal (the cross product of two edges,
//! outward by the mesh's winding) and the tool axis, compared through its cosine. The contact is
//! the drop-cutter's (B. K. Choi, R. B. Jerard, "Sculptured Surface Machining: Theory and
//! Applications", Kluwer 1998, as in `pathcraft_mesh::dropcutter`).
//!
//! **Why the contact** (D160, the owner, 2026-12-27). A cutter shapes the part only where it
//! touches it, so the positions whose contact lies on a facet in the range make every cut on
//! those facets and none elsewhere. A position whose cutter touches no facet in the range (beside
//! the part, or over a facet outside it) is left out, so a slope range never cuts below the
//! part's surface beside it. A footprint rule (every position whose footprint covers a facet in
//! the range) would keep the positions beside the foot of a part whose lowest facets are in the
//! range, where the cutter touches nothing and rides down to the bottom: a slot round the part,
//! which can free it.
//!
//! **The range's border** (D166, the owner, 2026-12-28). A contact on an edge or corner between
//! a facet in the range and one outside it is the cutter rolling over a part's edge. It is kept
//! only where the cutter, beyond that edge, overlaps no material that stands before the
//! operation (the stock box, or the in-process material where earlier operations cut it;
//! `ContactMask::over_air`): over air it finishes the edge; beside stock it would go down beside
//! the out-of-range face and cut a slot round the part.
//!
//! **How each operation reads its contact.** A raster keeps a cutter location whose drop-cutter
//! contact lies on a facet in the range, or on an edge or corner every facet at which is in it
//! (`crate::contact`), or on the range's border over air.
//!
//! A waterline reads the contact of its vertex cutter dropped at a loop vertex, where the drop
//! lands on the level (within the waterline's face band, `waterline::faces::band`). A contact
//! in the range keeps the vertex. A contact out of it keeps the vertex while the cutter comes
//! within the band of a facet in the range below the level plus the band (the test of a face
//! selection, `waterline::faces`, with those facets as the faces), unless the contact lies on
//! the range's border, where the border's own rule decides: two ranges share the positions
//! near their dividing slope, as their loops between levels need, and the facets of a
//! tessellated surface, which scatter about the dividing slope, do not cut its loops into
//! pieces; but a cutter rolled off the range beside stock is left out. Beside a vertical
//! wall the loop lies where the cutter at the level just clears the wall, and a drop there lands
//! off the level (on the floor below, or the wall's top above): the band's test alone reads it.

//! Facets turned down (an overhang's underside, the part's base) are in no range: a cutter
//! dropped along +Z touches the part only on its upper envelope, which upward and vertical
//! facets make up.

use crate::StrategyError;
use crate::code;
use crate::contact::faces_down;
use pathcraft_geom::{Vec3, m};
use pathcraft_job::Slope;
use pathcraft_mesh::Mesh;
use std::sync::Arc;

/// A facet whose slope lies within this (in the cosine) of the range's end is in the range: the
/// ends are inclusive despite rounding.
pub(crate) const COS_TOL: f64 = 1e-12;

/// Whether a facet's slope against +Z lies in `slope` (the ends inclusive within
/// [`COS_TOL`]); a facet without area lies in no range. Unlike [`in_range`] it does not
/// leave out a facet turned down; a caller that needs that does it itself.
pub(crate) fn facet_filter(slope: &Slope) -> impl Fn(&[Vec3; 3]) -> bool + use<> {
    let (lo, hi) = slope.range();
    move |c: &[Vec3; 3]| sloped(c, lo, hi)
}

/// The facets of a part whose slope lies in a range.
pub struct SlopeRange {
    /// Each triangle's label in the mesh's order: `Some(0)` in the range, `None` outside it.
    labels: Arc<[Option<u32>]>,
    facets: usize,
}

impl SlopeRange {
    /// The facets of `part` whose slope against +Z lies in `slope`. `at` is the pointer of the
    /// `slope` field. A range no facet of the part lies in is `nothing_to_cut`.
    pub fn new(part: &Mesh, slope: &Slope, at: &str) -> Result<SlopeRange, StrategyError> {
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
        let labels: Arc<[Option<u32>]> = part
            .iter_triangles()
            .map(|t| in_range(&t, lo, hi).then_some(0))
            .collect();
        let facets = labels.iter().filter(|l| l.is_some()).count();
        if facets == 0 {
            return Err(StrategyError::new(
                code::NOTHING_TO_CUT,
                at,
                format!("no facet of the part has a slope from {lo}° to {hi}°"),
            ));
        }
        Ok(SlopeRange { labels, facets })
    }

    /// How many facets of the part lie in the range.
    pub fn facets(&self) -> usize {
        self.facets
    }

    /// Each triangle's label: `Some(0)` in the range, `None` outside it.
    pub fn labels(&self) -> &Arc<[Option<u32>]> {
        &self.labels
    }
}

/// Whether the slope of triangle `t` against +Z lies from `lo`° to `hi`° (a triangle without
/// area and one turned down: no).
pub(crate) fn in_range(t: &[Vec3; 3], lo: f64, hi: f64) -> bool {
    !faces_down(t) && sloped(t, lo, hi)
}

/// Whether the slope of triangle `t` against +Z lies from `lo`° to `hi`° (the ends inclusive
/// within [`COS_TOL`]; a triangle without area: no).
fn sloped(t: &[Vec3; 3], lo: f64, hi: f64) -> bool {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    if len.is_nan() || len <= 0.0 {
        return false;
    }
    // Slope θ in [lo, hi] is cos θ in [cos hi, cos lo].
    let (cos_lo, cos_hi) = (m::sin_cos_deg(lo).1, m::sin_cos_deg(hi).1);
    let cos = n.z / len;
    cos >= cos_hi - COS_TOL && cos <= cos_lo + COS_TOL
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Vec3;

    /// A unit square floor at z = 0 (x in 0..1) beside a 60° ramp (x in 1..2), both facing up,
    /// and a facet turned down under them.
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
        Mesh::new(
            v,
            vec![[0, 1, 2], [0, 2, 3], [1, 4, 5], [1, 5, 2], [0, 2, 1]],
        )
        .unwrap()
    }

    fn range(min: Option<f64>, max: Option<f64>) -> Result<SlopeRange, StrategyError> {
        let s = Slope {
            min_deg: min,
            max_deg: max,
        };
        SlopeRange::new(&floor_and_ramp(), &s, "/slope")
    }

    #[test]
    fn facets_are_chosen_by_their_slope_with_the_ends_inclusive() {
        let label = |r: Result<SlopeRange, StrategyError>| r.unwrap().labels().to_vec();
        let (s, n) = (Some(0), None);
        assert_eq!(label(range(None, Some(45.0))), [s, s, n, n, n]);
        assert_eq!(label(range(Some(45.0), None)), [n, n, s, s, n]);
        assert_eq!(label(range(Some(60.0), Some(60.0))), [n, n, s, s, n]);
        assert_eq!(label(range(Some(0.0), Some(0.0))), [s, s, n, n, n]);
        // The facet turned down is in no range, 180° from +Z or not.
        assert_eq!(range(None, None).unwrap().facets(), 4);
        let none = range(Some(70.0), None);
        assert_eq!(none.err().map(|e| e.code), Some(code::NOTHING_TO_CUT));
        let bad = SlopeRange::new(
            &floor_and_ramp(),
            &Slope {
                min_deg: Some(50.0),
                max_deg: Some(40.0),
            },
            "/x",
        );
        assert_eq!(
            bad.err().map(|e| (e.code, e.pointer)),
            Some((code::INVALID_VALUE, "/x".to_owned()))
        );
    }

    #[test]
    fn a_vertical_facet_is_at_90_degrees() {
        let v = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 1.0),
        ];
        let mesh = Mesh::new(v, vec![[0, 1, 2]]).unwrap();
        let s = |min: f64| Slope {
            min_deg: Some(min),
            max_deg: None,
        };
        assert_eq!(SlopeRange::new(&mesh, &s(80.0), "/s").unwrap().facets(), 1);
        assert_eq!(SlopeRange::new(&mesh, &s(90.0), "/s").unwrap().facets(), 1);
    }
}
