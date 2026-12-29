//! The pass along the stock edge (review B6): a Z-level's region is the stock grown by the
//! tool's reach, so the zone a level pockets is bounded by the stock's outline itself, and the
//! pocket's boundary ring runs with the tool centre on the stock edge. The ring inside it lies
//! one stepover in (at most the radius, `MAX_STEPOVER`), so along the straight edges it already
//! reaches the edge, and the edge ring cuts nothing there. At the stock's corners the inner
//! ring's corner stands √2 times the stepover from the stock's corner, which can be more than
//! the radius: there the edge ring removes a sliver, which stacked over the levels would leave a
//! thin column of stock standing at each corner if it were not cut.
//!
//! So a level's ring that lies wholly on the stock outline is checked: the material it alone
//! could cut, the band within the radius inside the stock outline and inside the level's region,
//! less what the level's other passes sweep. Where nothing of it is left (pieces smaller than
//! [`LEFT_TOL`]), the ring is left out. Where what is left lies at the stock's corners, the
//! ring is replaced by a cut at each such corner: a detour of the nearest pass inside, from its
//! vertex (within [`DETOUR_REACH`] radii) straight to the corner and back, where the part's
//! keep-out (the region's holes, grown by the pocket's inset) stays clear of that line; else a
//! touch of its own, along one edge from `2r` away, through the corner, along the other edge to
//! `2r` away (the tool centre on the outline, as the ring's was). The check is run again on the
//! corner cuts. Otherwise the ring stays as it was.
//!
//! Source: elementary geometry; the regions are compared with the exact boolean difference of
//! `pathcraft_geom` and the sweep of a move as `engagement::swept` builds it. The other passes'
//! arcs are taken as their chords (`segments`, within `CHORD_TOL`), and their sweeps with the
//! radius less that tolerance and [`SWEEP_MARGIN`], so what counts as cut is never more than
//! what the passes cut.
//!
//! A detour adds no entry. The entry of a touch starts `2r` along the edge from the corner, where the passes inside have
//! cut the level already: the sliver lies within the stepover of the corner (less than the
//! radius), so the tool at the start reaches none of it.

use super::CHORD_TOL;
use super::segments;
use crate::track::Track;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;

/// Pieces of material left smaller than this (mm²) are the booleans' rounding, not material.
pub const LEFT_TOL: f64 = 1e-3;
/// How much less than the radius (mm, beyond `CHORD_TOL`) the other passes' sweeps are taken.
pub const SWEEP_MARGIN: f64 = 1e-3;
/// The farthest a pass's vertex may lie from a stock corner (in tool radii) to reach it with a
/// detour: the inner ring's corner is √2 times the stepover away, the stepover at most r.
pub const DETOUR_REACH: f64 = 1.5;
/// How far (mm) a point may lie from the stock outline and count as on it: the zone's corners
/// come from the grown stock's corner arcs, offset back and chorded, about 1e-4 mm inside.
const ON_TOL: f64 = 1e-3;

/// What became of a level's edge ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Outcome {
    /// Left out: the passes inside it cut all it would.
    Dropped,
    /// Replaced by cuts at this many corners.
    Corners(usize),
}

/// A level region's paths after [`reduce`], each marked when it is a corner touch (which enters
/// as it is, see the module docs), and what became of its edge ring with its first point.
pub(super) type Reduced = (Vec<(Track, bool)>, Option<(Outcome, Vec2)>);

/// Paths none of which is a touch.
fn untouched(paths: Vec<(Track, f64)>) -> Vec<(Track, bool)> {
    paths.into_iter().map(|(t, _)| (t, false)).collect()
}

/// The rectangle from `min` to `max`.
fn rect(min: Vec2, max: Vec2) -> Result<Region, GeomError> {
    Region::new(
        Polyline::new(
            vec![
                Vertex::line(min),
                Vertex::line(Vec2::new(max.x, min.y)),
                Vertex::line(max),
                Vertex::line(Vec2::new(min.x, max.y)),
            ],
            true,
        )?,
        Vec::new(),
    )
}

/// Whether `p` lies on the outline of the rectangle `(min, max)`.
fn on_outline(p: Vec2, min: Vec2, max: Vec2) -> bool {
    let inside = p.x >= min.x - ON_TOL
        && p.x <= max.x + ON_TOL
        && p.y >= min.y - ON_TOL
        && p.y <= max.y + ON_TOL;
    let edge = (p.x - min.x).abs() <= ON_TOL
        || (p.x - max.x).abs() <= ON_TOL
        || (p.y - min.y).abs() <= ON_TOL
        || (p.y - max.y).abs() <= ON_TOL;
    inside && edge
}

/// A closed ring, all straight, every point on the outline.
fn is_edge_ring(t: &Track, min: Vec2, max: Vec2) -> bool {
    let closed = match (t.pts.first(), t.pts.last()) {
        (Some(a), Some(b)) => (*a - *b).length() <= ON_TOL,
        _ => false,
    };
    closed
        && t.pts.len() >= 4
        && t.bends
            .iter()
            .all(|b| matches!(b, crate::track::Bend2::Straight))
        && t.pts.iter().all(|p| on_outline(*p, min, max))
}

/// A track that ends with a whole edge ring after passes inside it: the passes up to the link
/// onto the ring, and the ring.
fn split_tail(t: &Track, min: Vec2, max: Vec2) -> Option<(Track, Track)> {
    let n = t.pts.len();
    let off = t.pts.iter().rposition(|p| !on_outline(*p, min, max))?;
    // The ring starts after the last point off the outline; the link to it is left out.
    let start = off + 1;
    if start >= n || start == 0 {
        return None;
    }
    let tail = Track {
        pts: t.pts.get(start..)?.to_vec(),
        bends: t.bends.get(start..)?.to_vec(),
    };
    if !is_edge_ring(&tail, min, max) {
        return None;
    }
    let head = Track {
        pts: t.pts.get(..start)?.to_vec(),
        bends: t.bends.get(..off)?.to_vec(),
    };
    Some((head, tail))
}

/// The part of `t` that stays whatever [`reduce`] does with the edge ring: none of an edge ring,
/// the passes before an edge ring linked onto their end, else all of it.
pub(super) fn kept_part(t: &Track, min: Vec2, max: Vec2) -> Option<Track> {
    if is_edge_ring(t, min, max) {
        return None;
    }
    Some(match split_tail(t, min, max) {
        Some((head, _)) => head,
        None => t.clone(),
    })
}

fn area(set: &[Region]) -> f64 {
    set.iter().map(Region::area).sum()
}

/// The pieces of `set` with at least [`LEFT_TOL`] of area.
fn real(set: Vec<Region>) -> Vec<Region> {
    set.into_iter().filter(|r| r.area() >= LEFT_TOL).collect()
}

/// `material` less the sweeps (radius `r`) of the moves of `tracks` that can reach it.
fn sweep_out(
    mut material: Vec<Region>,
    tracks: &[&Track],
    r: f64,
    reach: (Vec2, Vec2),
) -> Result<Vec<Region>, String> {
    let (lo, hi) = reach;
    let far = |p: Vec2| p.x > lo.x && p.x < hi.x && p.y > lo.y && p.y < hi.y;
    for t in tracks {
        let mut segs = Vec::new();
        segments(t, &mut segs);
        for (a, b) in segs {
            if material.is_empty() {
                return Ok(material);
            }
            // Both ends deep inside (a convex box): the move cannot reach the band.
            if far(a) && far(b) {
                continue;
            }
            let s = Segment { a, b, bulge: 0.0 };
            material =
                crate::engagement::remove_swept(&material, &s, r).map_err(|e| e.to_string())?;
        }
    }
    Ok(real(material))
}

/// The corner touch at `c`: from `c + e1·len` through `c` to `c + e2·len`.
fn touch(c: Vec2, e1: Vec2, e2: Vec2, len: f64) -> Track {
    Track::lines(vec![c + e1 * len, c, c + e2 * len])
}

/// The paths of one level's region with its edge ring left out or reduced to corner touches
/// where the check allows it (see the module docs), and what became of it with its first point.
pub(super) fn reduce(
    paths: Vec<(Track, f64)>,
    face: &Region,
    min: Vec2,
    max: Vec2,
    radius: f64,
    keep: f64,
) -> Result<Reduced, String> {
    // An edge ring linked onto the end of the passes inside it (`offset_paths`) is taken off
    // with its link: the head ends where the link to the ring started.
    let original = paths.clone();
    let paths: Vec<(Track, f64)> = paths
        .into_iter()
        .flat_map(|(t, room)| match split_tail(&t, min, max) {
            Some((head, tail)) => vec![(head, room), (tail, 0.0)],
            None => vec![(t, room)],
        })
        .collect();
    let (edge, other): (Vec<_>, Vec<_>) = paths
        .iter()
        .enumerate()
        .partition(|(_, (t, _))| is_edge_ring(t, min, max));
    if edge.is_empty() {
        return Ok((untouched(original), None));
    }
    let at = edge
        .first()
        .and_then(|(_, (t, _))| t.first())
        .unwrap_or(min);
    let geo = |e: GeomError| e.to_string();
    let r = radius;
    let stock = rect(min, max).map_err(geo)?;
    let inner = Vec2::new(r, r);
    let band = if max.x - min.x > 2.0 * r && max.y - min.y > 2.0 * r {
        let core = rect(min + inner, max - inner).map_err(geo)?;
        pathcraft_geom::difference(&[stock], &[core], OffsetLimits::default()).map_err(geo)?
    } else {
        vec![stock]
    };
    let outside =
        pathcraft_geom::difference(&band, std::slice::from_ref(face), OffsetLimits::default())
            .map_err(geo)?;
    let material =
        real(pathcraft_geom::difference(&band, &outside, OffsetLimits::default()).map_err(geo)?);
    let swept_r = r - CHORD_TOL - SWEEP_MARGIN;
    if swept_r <= 0.0 {
        return Ok((untouched(original), None));
    }
    let reach = (min + inner * 2.0, max - inner * 2.0);
    let others: Vec<&Track> = other.iter().map(|(_, (t, _))| t).collect();
    let left = sweep_out(material, &others, swept_r, reach)?;
    let keep_other = |paths: &[(Track, f64)]| -> Vec<(Track, f64)> {
        other
            .iter()
            .filter_map(|(i, _)| paths.get(*i).cloned())
            .collect()
    };
    if area(&left) == 0.0 {
        return Ok((untouched(keep_other(&paths)), Some((Outcome::Dropped, at))));
    }
    // Touches at the corners within the radius of what is left.
    let corners = [
        (min, Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)),
        (
            Vec2::new(max.x, min.y),
            Vec2::new(0.0, 1.0),
            Vec2::new(-1.0, 0.0),
        ),
        (max, Vec2::new(-1.0, 0.0), Vec2::new(0.0, -1.0)),
        (
            Vec2::new(min.x, max.y),
            Vec2::new(0.0, -1.0),
            Vec2::new(1.0, 0.0),
        ),
    ];
    let len = (2.0 * r)
        .min((max.x - min.x) / 2.0)
        .min((max.y - min.y) / 2.0);
    let near = |c: Vec2, piece: &Region| {
        let b = piece.bbox();
        let dx = (b.min.x - c.x).max(c.x - b.max.x).max(0.0);
        let dy = (b.min.y - c.y).max(c.y - b.max.y).max(0.0);
        (dx * dx + dy * dy).sqrt() <= r
    };
    // Each corner as a detour of the nearest pass inside (from its vertex to the corner and
    // back) where the part keeps clear of that line, else as a touch of its own.
    let mut out = keep_other(&paths);
    let mut touches = Vec::new();
    let mut cuts: Vec<Track> = Vec::new();
    let mut n = 0;
    for (c, e1, e2) in corners {
        if !left.iter().any(|p| near(c, p)) {
            continue;
        }
        n += 1;
        let nearest = out
            .iter()
            .enumerate()
            .flat_map(|(ti, (t, _))| t.pts.iter().enumerate().map(move |(k, p)| (ti, k, *p)))
            .min_by(|a, b| (a.2 - c).length().total_cmp(&(b.2 - c).length()));
        let detour = nearest.filter(|&(_, _, v)| {
            let d = (v - c).length();
            // The line from the vertex to the corner lies in the stock (both are in it); the
            // part's keep-out (the region's holes) must stay `keep` from it.
            d <= DETOUR_REACH * r
                && face.holes().iter().all(|h| {
                    let b = h.bbox();
                    let dx = (b.min.x - c.x).max(c.x - b.max.x).max(0.0);
                    let dy = (b.min.y - c.y).max(c.y - b.max.y).max(0.0);
                    (dx * dx + dy * dy).sqrt() > keep + d
                })
        });
        match detour.and_then(|(ti, k, v)| out.get_mut(ti).map(|(t, _)| (t, k, v))) {
            Some((t, k, v)) => {
                t.pts.insert(k + 1, c);
                t.pts.insert(k + 2, v);
                let at = k.min(t.bends.len());
                t.bends.insert(at, crate::track::Bend2::Straight);
                t.bends.insert(at, crate::track::Bend2::Straight);
                cuts.push(Track::lines(vec![v, c]));
            }
            None => {
                let t = touch(c, e1, e2, len);
                cuts.push(t.clone());
                touches.push(t);
            }
        }
    }
    let refs: Vec<&Track> = cuts.iter().collect();
    let still = sweep_out(left, &refs, swept_r, reach)?;
    if n == 0 || area(&still) > 0.0 {
        return Ok((untouched(original), None));
    }
    let mut out = untouched(out);
    out.extend(touches.into_iter().map(|t| (t, true)));
    Ok((out, Some((Outcome::Corners(n), at))))
}
