//! A part's outline as one simple polygon that holds it: what the packer places.
//!
//! Source: a conservative polygonal approximation (circumscribed polygons of arcs, M. de Berg,
//! O. Cheong, M. van Kreveld, M. Overmars, "Computational Geometry: Algorithms and
//! Applications", 3rd ed., Springer 2008, §1.1 for the convex hull, Andrew's monotone chain,
//! A. M. Andrew, "Another efficient algorithm for convex hulls in two dimensions", Information
//! Processing Letters 9(5), 1979).
//!
//! jagua-rs places simple polygons without holes. An outline (regions with holes, arcs, largest
//! first) becomes one by three rules, each of which only adds area, so the polygon is never
//! smaller than the outline:
//! - **Holes are filled.** A part placed in another part's hole is not supported
//!   (`pathcraft_strategy::outline::check_holes`), so the packer needs no holes.
//! - **Arcs become edges outside them**: an arc bending away from the region (convex) is
//!   replaced by a circumscribed polygon whose edges are tangent to it, an arc bending into it
//!   by its chords; either lies at most [`TOLERANCE`] outside the arc
//!   (`Polyline::linearize_avoiding` with the region's side to avoid).
//! - **Several regions are one rigid item**: the pieces of one part keep their places, joined
//!   by bridges [`BRIDGE_WIDTH`] wide between their nearest points ([`crate::bridge`]), so the
//!   room between the pieces stays free for other parts. A region inside another one's hole is
//!   covered by the filled hole. Where no bridge fits (pieces that touch after the arcs were
//!   replaced, a bridge that would touch a third piece), the item is the pieces' convex hull,
//!   which is simple and holds them all. The hull also stands in for a polygon with more than
//!   [`crate::MAX_VERTICES`] vertices, or one the packer refuses as not simple in its `f32`
//!   coordinates ([`Shape::hull`]).

use crate::MAX_COORD;
use crate::MAX_VERTICES;
use crate::NestError;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;

/// How far (mm) the polygon may lie outside an arc of the outline. It only costs room: a
/// fraction of the separation any tool gives (a laser's 0.1 mm spot included).
pub const TOLERANCE: f64 = 0.01;
/// The smallest width and height (mm) of a polygon the packer accepts: anything smaller has
/// no area to speak of in the packer's `f32` coordinates.
pub const MIN_SIZE: f64 = 0.01;
/// The width (mm) of a bridge between two regions of one part, or [`BRIDGE_RATIO`] of the
/// part's diagonal when that is more. It holds no material, so it only has to stay a strip in
/// the packer's `f32` coordinates.
pub const BRIDGE_WIDTH: f64 = 0.1;
/// The least width of a bridge as a fraction of the part's diagonal: ten times the edge length
/// below which jagua-rs drops a vertex (1e-5 of the diameter), so a bridge keeps its two sides.
pub const BRIDGE_RATIO: f64 = 1e-4;

/// An item's polygon in the job frame: counter-clockwise, without repeating its first point,
/// holding the outline it was made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub points: Vec<Vec2>,
    /// The convex hull of `points` (the same points when they are convex).
    pub hull: Vec<Vec2>,
}

/// The polygon of an outline's `regions` (see the module docs); `item` names it in errors.
pub fn shape(regions: &[Region], item: usize) -> Result<Shape, NestError> {
    let invalid = |message: String| NestError::Invalid {
        item: Some(item),
        message,
    };
    let mut rings = Vec::with_capacity(regions.len());
    let mut total = 0usize;
    for r in regions {
        // The outer boundary runs counter-clockwise, the region on its left: avoiding the left
        // keeps every point at or outside the boundary.
        let ring = r
            .outer()
            .linearize_avoiding(TOLERANCE, MAX_VERTICES.saturating_mul(16), Some(Side::Left))
            .map_err(|e| NestError::TooLarge {
                item: Some(item),
                message: format!("the outline has too many points as a polygon: {e}"),
            })?;
        total = total.saturating_add(ring.len());
        rings.push(ring);
    }
    if rings.is_empty() {
        return Err(invalid("the outline has no region".into()));
    }
    let all: Vec<Vec2> = rings.iter().flatten().copied().collect();
    if let Some(p) = all.iter().find(|p| !p.is_finite() || far(**p)) {
        return Err(invalid(format!(
            "the outline reaches {p}, beyond the {MAX_COORD} mm the packer works in"
        )));
    }
    let hull = convex_hull(&all);
    if hull.len() < 3 {
        return Err(invalid("the outline encloses no area".into()));
    }
    if hull.len() > MAX_VERTICES {
        return Err(NestError::TooLarge {
            item: Some(item),
            message: format!(
                "the outline's convex hull has {} vertices; the packer takes at most \
                 {MAX_VERTICES}",
                hull.len()
            ),
        });
    }
    let (lo, hi) = bounds(&hull);
    if hi.x - lo.x < MIN_SIZE || hi.y - lo.y < MIN_SIZE {
        return Err(invalid(format!(
            "the outline is {} by {} mm, smaller than the {MIN_SIZE} mm the packer places",
            hi.x - lo.x,
            hi.y - lo.y
        )));
    }
    let points = match rings.as_slice() {
        [one] if one.len() <= MAX_VERTICES => one.clone(),
        [_] => hull.clone(),
        _ => {
            let width = BRIDGE_WIDTH.max(BRIDGE_RATIO * (hi - lo).length());
            crate::bridge::bridged(&rings, width, MAX_VERTICES).unwrap_or_else(|| hull.clone())
        }
    };
    Ok(Shape { points, hull })
}

fn far(p: Vec2) -> bool {
    p.x.abs() > MAX_COORD || p.y.abs() > MAX_COORD
}

/// The smallest and largest X and Y of `points` (both zero for none).
pub fn bounds(points: &[Vec2]) -> (Vec2, Vec2) {
    let mut it = points.iter();
    let Some(&first) = it.next() else {
        return (Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0));
    };
    it.fold((first, first), |(lo, hi), &p| (lo.min(p), hi.max(p)))
}

/// The convex hull of `points`, counter-clockwise, without collinear points (Andrew's monotone
/// chain). Fewer than 3 points come back for points without area.
pub fn convex_hull(points: &[Vec2]) -> Vec<Vec2> {
    let mut p: Vec<Vec2> = points.iter().copied().filter(|q| q.is_finite()).collect();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).cross(b - o);
    let mut lower: Vec<Vec2> = Vec::with_capacity(p.len());
    for &q in &p {
        while let [.., a, b] = lower.as_slice()
            && cross(*a, *b, q) <= 0.0
        {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<Vec2> = Vec::with_capacity(p.len());
    for &q in p.iter().rev() {
        while let [.., a, b] = upper.as_slice()
            && cross(*a, *b, q) <= 0.0
        {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vertex;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
        let outer = Polyline::new(
            vec![
                Vertex::line(Vec2::new(x0, y0)),
                Vertex::line(Vec2::new(x1, y0)),
                Vertex::line(Vec2::new(x1, y1)),
                Vertex::line(Vec2::new(x0, y1)),
            ],
            true,
        )
        .unwrap();
        Region::new(outer, vec![]).unwrap()
    }

    fn area(p: &[Vec2]) -> f64 {
        let n = p.len();
        (0..n).map(|i| p[i].cross(p[(i + 1) % n])).sum::<f64>() / 2.0
    }

    /// Whether `q` lies inside or on the convex counter-clockwise polygon `p`.
    fn in_convex(p: &[Vec2], q: Vec2) -> bool {
        let n = p.len();
        (0..n).all(|i| (p[(i + 1) % n] - p[i]).cross(q - p[i]) >= -1e-9)
    }

    #[test]
    fn a_rectangle_stays_itself() {
        let s = shape(&[rect(0.0, 0.0, 30.0, 10.0)], 0).unwrap();
        assert_eq!(s.points.len(), 4);
        assert!((area(&s.points) - 300.0).abs() < 1e-9);
        assert_eq!(s.hull.len(), 4);
    }

    /// A disc's polygon lies outside the circle, by at most the tolerance.
    #[test]
    fn a_circle_becomes_a_circumscribed_polygon() {
        let c = Polyline::new(
            vec![
                Vertex::arc(Vec2::new(10.0, 0.0), 1.0),
                Vertex::arc(Vec2::new(-10.0, 0.0), 1.0),
            ],
            true,
        )
        .unwrap();
        let s = shape(&[Region::new(c, vec![]).unwrap()], 0).unwrap();
        let n = s.points.len();
        for i in 0..n {
            let (a, b) = (s.points[i], s.points[(i + 1) % n]);
            // Every edge stays at or outside the radius: its closest point to the centre.
            let d = b - a;
            let t = (-a.dot(d) / d.dot(d)).clamp(0.0, 1.0);
            let closest = (a + d * t).length();
            assert!(closest >= 10.0 - 1e-9, "edge {i} comes to {closest}");
            assert!(a.length() <= 10.0 + TOLERANCE + 1e-9);
        }
    }

    /// A notch (an arc bending into the region) is cut by chords, which stay outside the
    /// material.
    #[test]
    fn a_concave_arc_becomes_chords_outside_the_material() {
        // A 20 × 10 rectangle with a half-circle notch of radius 5 from its top edge.
        let outer = Polyline::new(
            vec![
                Vertex::line(Vec2::new(0.0, 0.0)),
                Vertex::line(Vec2::new(20.0, 0.0)),
                Vertex::line(Vec2::new(20.0, 10.0)),
                // From (15, 10) to (5, 10) clockwise, dipping to y = 5.
                Vertex::arc(Vec2::new(15.0, 10.0), -1.0),
                Vertex::line(Vec2::new(5.0, 10.0)),
                Vertex::line(Vec2::new(0.0, 10.0)),
            ],
            true,
        )
        .unwrap();
        let s = shape(&[Region::new(outer, vec![]).unwrap()], 0).unwrap();
        // Points of the notch lie on the circle (chords cut through the hollow, never the
        // material).
        for p in s.points.iter().filter(|p| p.y < 10.0 - 1e-9 && p.y > 1e-9) {
            if p.x > 1e-9 && p.x < 20.0 - 1e-9 {
                let r = (*p - Vec2::new(10.0, 10.0)).length();
                assert!((r - 5.0).abs() < 1e-9, "{p} at {r}");
            }
        }
        assert!(area(&s.points) > 200.0 - std::f64::consts::PI * 12.5);
    }

    #[test]
    fn holes_are_filled_and_several_regions_are_bridged() {
        let ring = Region::new(
            rect(0.0, 0.0, 10.0, 10.0).outer().clone(),
            vec![rect(2.0, 2.0, 8.0, 8.0).outer().clone()],
        )
        .unwrap();
        let s = shape(&[ring], 0).unwrap();
        assert!((area(&s.points) - 100.0).abs() < 1e-9);

        // Two pieces 10 mm apart: themselves and a bridge, not their hull of 250 mm².
        let two = [rect(0.0, 0.0, 10.0, 10.0), rect(20.0, 0.0, 30.0, 5.0)];
        let s = shape(&two, 0).unwrap();
        assert!((area(&s.hull) - 250.0).abs() < 1e-9);
        assert!((area(&s.points) - (150.0 + 10.0 * BRIDGE_WIDTH)).abs() < 1e-9);
        for r in &two {
            for v in r.outer().vertices() {
                assert!(in_convex(&s.hull, v.p));
                assert!(s.points.contains(&v.p));
            }
        }
        // A large part's bridge is wider: a ten-thousandth of its diagonal.
        let far = [rect(0.0, 0.0, 10.0, 10.0), rect(3000.0, 0.0, 4000.0, 5.0)];
        let s = shape(&far, 0).unwrap();
        let bridge = area(&s.points) - (100.0 + 5000.0);
        let diagonal = (4000.0f64 * 4000.0 + 100.0).sqrt();
        assert!(
            (bridge - 2990.0 * BRIDGE_RATIO * diagonal).abs() < 1e-6,
            "{bridge}"
        );
    }

    /// Pieces that touch take no bridge: the hull holds them.
    #[test]
    fn regions_without_a_bridge_become_their_hull() {
        let two = [rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 0.0, 30.0, 5.0)];
        let s = shape(&two, 0).unwrap();
        assert_eq!(s.points, s.hull);
        for r in &two {
            for v in r.outer().vertices() {
                assert!(in_convex(&s.points, v.p));
            }
        }
    }

    #[test]
    fn the_hull_drops_inner_and_collinear_points() {
        let pts = [
            Vec2::new(0.0, 0.0),
            Vec2::new(5.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(3.0, 3.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(f64::NAN, 1.0),
        ];
        let h = convex_hull(&pts);
        assert_eq!(h.len(), 4);
        assert!(area(&h) > 0.0);
        assert!(convex_hull(&[Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)]).len() < 3);
    }

    #[test]
    fn hostile_outlines_are_errors() {
        assert!(matches!(
            shape(&[], 3),
            Err(NestError::Invalid { item: Some(3), .. })
        ));
        let far = shape(&[rect(0.0, 0.0, 2e5, 1.0)], 1);
        assert!(
            matches!(far, Err(NestError::Invalid { item: Some(1), .. })),
            "{far:?}"
        );
        let thin = shape(&[rect(0.0, 0.0, 10.0, 0.001)], 2);
        assert!(
            matches!(thin, Err(NestError::Invalid { item: Some(2), .. })),
            "{thin:?}"
        );
    }
}
