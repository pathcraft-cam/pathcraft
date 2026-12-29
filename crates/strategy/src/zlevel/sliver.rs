//! Sliver rings: a level's closed pass so small that the tool's sweep fills its inside (the inside
//! shrunk by the radius is empty), such as the ring an offset leaves in a corner between two
//! larger rings, is left out where the level's other passes remove all the material it would.
//! Each such ring would otherwise be a chain of its own, with its own entry and retract.
//!
//! Source: elementary geometry, as the edge ring's check (`edge`): the material the ring could
//! cut is the level's region within the radius of its inside (a superset of its sweep: its arcs
//! are taken as their chords within [`CHORD_TOL`] and the radius grown by that tolerance), less
//! the sweeps of the other passes' moves, compared with the exact boolean difference of
//! `pathcraft_geom` (`engagement::remove_swept`). The other passes' arcs are taken as their
//! chords, their sweeps with the radius less [`CHORD_TOL`] and [`edge::SWEEP_MARGIN`], so what
//! counts as cut is never more than what they cut. A ring is left out only where nothing of its
//! material is left (pieces smaller than [`edge::LEFT_TOL`]). The rings are checked in their order
//! against the passes still kept, so two rings never count on each other; the edge ring (`edge`)
//! is never counted, since its own check may leave it out after this one.

use super::CHORD_TOL;
use super::edge;
use super::segments;
use crate::track::Track;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;

/// The inside of the closed track `t`, its arcs as chords; `None` where it encloses no area.
fn inside(t: &Track) -> Option<Region> {
    let mut segs = Vec::new();
    segments(t, &mut segs);
    let pts: Vec<Vertex> = segs.iter().map(|&(a, _)| Vertex::line(a)).collect();
    let pl = Polyline::new(pts, true).ok()?;
    let r = Region::new(pl, Vec::new()).ok()?;
    (r.area() > 0.0).then_some(r)
}

/// The passes kept, how many rings were left out and the first point of the first.
pub(super) type Dropped = (Vec<(Track, f64)>, usize, Option<Vec2>);

/// Whether the move `a`–`b` comes within `reach` of the box `lo`–`hi`.
fn near(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2, reach: f64) -> bool {
    let (mn, mx) = (a.min(b), a.max(b));
    mn.x <= hi.x + reach && mx.x >= lo.x - reach && mn.y <= hi.y + reach && mx.y >= lo.y - reach
}

/// `paths` without the sliver rings the other passes make redundant (module note), and how
/// many were left out with the first point of the first. `region` is the level's region (its
/// material), `radius` the tool's; `counted(t)` is the part of a pass that may cover a ring
/// (`None`: none of it), and only a pass with all of it counted may be left out.
pub(super) fn drop(
    paths: Vec<(Track, f64)>,
    region: &Region,
    radius: f64,
    counted: &dyn Fn(&Track) -> Option<Track>,
) -> Dropped {
    let swept_r = radius - CHORD_TOL - edge::SWEEP_MARGIN;
    if swept_r <= 0.0 || paths.len() < 2 {
        return (paths, 0, None);
    }
    let mut keep = vec![true; paths.len()];
    let mut first = None;
    for (i, (t, _)) in paths.iter().enumerate() {
        if !t.is_closed() || counted(t).as_ref() != Some(t) {
            continue;
        }
        // A ring whose check fails on the geometry stays, as it would without the check.
        if redundant(i, t, &paths, &keep, region, radius, swept_r, counted).unwrap_or(false) {
            if let Some(k) = keep.get_mut(i) {
                *k = false;
            }
            first = first.or(t.first());
        }
    }
    let n = keep.iter().filter(|k| !**k).count();
    let out = paths
        .into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect();
    (out, n, first)
}

/// Whether the other passes still kept cut all the material the closed pass `t` (number `i`
/// of `paths`) could cut, where its inside shrunk by the radius is empty; `None` where the
/// geometry fails.
#[allow(clippy::too_many_arguments)]
fn redundant(
    i: usize,
    t: &Track,
    paths: &[(Track, f64)],
    keep: &[bool],
    region: &Region,
    radius: f64,
    swept_r: f64,
    counted: &dyn Fn(&Track) -> Option<Track>,
) -> Option<bool> {
    let ins = inside(t)?;
    if !ins
        .offset(-radius, OffsetLimits::default())
        .ok()?
        .is_empty()
    {
        return Some(false);
    }
    let grown = crate::rest::grow(std::slice::from_ref(&ins), radius + CHORD_TOL).ok()?;
    let outside = pathcraft_geom::difference(
        &grown,
        std::slice::from_ref(region),
        OffsetLimits::default(),
    )
    .ok()?;
    let mut material: Vec<Region> =
        pathcraft_geom::difference(&grown, &outside, OffsetLimits::default()).ok()?;
    let bb = ins.bbox();
    let reach = radius + CHORD_TOL + swept_r;
    for (j, (o, _)) in paths.iter().enumerate() {
        if j == i || !keep.get(j).copied().unwrap_or(false) {
            continue;
        }
        let Some(o) = counted(o) else { continue };
        let mut segs = Vec::new();
        segments(&o, &mut segs);
        for (a, b) in segs {
            material.retain(|r| r.area() >= edge::LEFT_TOL);
            if material.is_empty() {
                return Some(true);
            }
            if !near(a, b, bb.min, bb.max, reach) {
                continue;
            }
            let s = Segment { a, b, bulge: 0.0 };
            material = crate::engagement::remove_swept(&material, &s, swept_r).ok()?;
        }
    }
    material.retain(|r| r.area() >= edge::LEFT_TOL);
    Some(material.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Track {
        Track::lines(vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1), v(x0, y0)])
    }

    /// Lines across the region 2 mm apart, from y = 0 up to `top`.
    fn lines(top: f64) -> Track {
        let mut pts = Vec::new();
        let mut y = 0.0;
        let mut k = 0;
        while y <= top {
            if k % 2 == 0 {
                pts.extend([v(0.0, y), v(30.0, y)]);
            } else {
                pts.extend([v(30.0, y), v(0.0, y)]);
            }
            y += 2.0;
            k += 1;
        }
        Track::lines(pts)
    }

    fn region() -> Region {
        let pl = Polyline::new(
            [v(0.0, 0.0), v(30.0, 0.0), v(30.0, 30.0), v(0.0, 30.0)]
                .into_iter()
                .map(Vertex::line)
                .collect(),
            true,
        )
        .unwrap();
        Region::new(pl, Vec::new()).unwrap()
    }

    /// A small ring whose material the other passes cut is left out; one beside material no
    /// other pass reaches stays, as does a ring too large for the tool's sweep to fill; a pass
    /// that may not count (`counted`) covers nothing.
    #[test]
    fn only_rings_the_other_passes_make_redundant_are_left_out() {
        let all = |t: &Track| Some(t.clone());
        let small = square(10.0, 10.0, 10.5, 10.5);
        let paths = vec![(lines(30.0), 0.0), (small.clone(), 0.0)];
        let (out, n, first) = drop(paths, &region(), 3.0, &all);
        assert_eq!((out.len(), n, first), (1, 1, Some(v(10.0, 10.0))));

        // The lines stop at y = 18: the ring at y = 25 cuts what nothing else does.
        let high = square(10.0, 25.0, 10.5, 25.5);
        let paths = vec![(lines(18.0), 0.0), (high, 0.0)];
        let (out, n, _) = drop(paths, &region(), 3.0, &all);
        assert_eq!((out.len(), n), (2, 0));

        // A ring the tool's sweep does not fill is a pass of its own, never a sliver.
        let big = square(5.0, 5.0, 25.0, 25.0);
        let paths = vec![(lines(30.0), 0.0), (big, 0.0)];
        let (out, n, _) = drop(paths, &region(), 3.0, &all);
        assert_eq!((out.len(), n), (2, 0));

        // Lines that may not count leave the small ring standing.
        let none = |_: &Track| None;
        let paths = vec![(lines(30.0), 0.0), (small, 0.0)];
        let (out, n, _) = drop(paths, &region(), 3.0, &none);
        assert_eq!((out.len(), n), (2, 0));
    }
}
