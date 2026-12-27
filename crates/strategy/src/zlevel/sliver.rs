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
) -> Result<(Vec<(Track, f64)>, usize, Option<Vec2>), String> {
    let swept_r = radius - CHORD_TOL - edge::SWEEP_MARGIN;
    if swept_r <= 0.0 || paths.len() < 2 {
        return Ok((paths, 0, None));
    }
    let geo = |e: pathcraft_geom::GeomError| e.to_string();
    let mut keep = vec![true; paths.len()];
    let mut first = None;
    for (i, (t, _)) in paths.iter().enumerate() {
        if !t.is_closed() || counted(t).as_ref() != Some(t) {
            continue;
        }
        let Some(ins) = inside(t) else { continue };
        if !ins
            .offset(-radius, OffsetLimits::default())
            .map_err(geo)?
            .is_empty()
        {
            continue;
        }
        let grown =
            crate::rest::grow(std::slice::from_ref(&ins), radius + CHORD_TOL).map_err(geo)?;
        let outside = pathcraft_geom::difference(
            &grown,
            std::slice::from_ref(region),
            OffsetLimits::default(),
        )
        .map_err(geo)?;
        let mut material: Vec<Region> =
            pathcraft_geom::difference(&grown, &outside, OffsetLimits::default()).map_err(geo)?;
        let bb = ins.bbox();
        let reach = radius + CHORD_TOL + swept_r;
        'others: for (j, (o, _)) in paths.iter().enumerate() {
            if j == i || !keep.get(j).copied().unwrap_or(false) {
                continue;
            }
            let Some(o) = counted(o) else { continue };
            let mut segs = Vec::new();
            segments(&o, &mut segs);
            for (a, b) in segs {
                material.retain(|r| r.area() >= edge::LEFT_TOL);
                if material.is_empty() {
                    break 'others;
                }
                if !near(a, b, bb.min, bb.max, reach) {
                    continue;
                }
                let s = Segment { a, b, bulge: 0.0 };
                material = crate::engagement::remove_swept(&material, &s, swept_r)
                    .map_err(|e| e.to_string())?;
            }
        }
        material.retain(|r| r.area() >= edge::LEFT_TOL);
        if material.is_empty() {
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
    Ok((out, n, first))
}
