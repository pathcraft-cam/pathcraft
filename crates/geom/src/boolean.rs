//! The boolean difference of regions with arcs.
//!
//! Source: boundary evaluation by classification, A. A. G. Requicha and H. B. Voelcker,
//! "Boolean operations in solid modeling: boundary evaluation and merging algorithms",
//! Proceedings of the IEEE 73 (1985) 30–44: the boundary of A − B is the part of A's boundary
//! outside B, the part of B's boundary inside A (reversed), and the part of A's boundary that
//! lies on B's where the two bound their sets from opposite sides. Each boundary is split where
//! it meets the other set's (`isect`, which reports the ends of collinear and co-circular
//! overlaps, one touching point where a line or circle is within `POINT_EPS` of tangent to a
//! circle, and every end of a segment that lies within `ON_EPS` of the other, which near
//! tangency the computed crossings can miss, taking a crossing computed within twice that of
//! such an end, along a stretch where the two run within that of each other, for that end;
//! each segment is split at its own point there, and the two are joined within the stitching
//! tolerance); where two segments overlap, each one's split points on the overlap split the
//! other too. So the two boundaries are split
//! alike along every stretch they share, and a piece lies on the other boundary exactly when a
//! piece of it has the same ends and runs along it (its points at a quarter, a half and three
//! quarters within `ON_EPS`); the two directions give the orientation. A piece that merely
//! comes within `ON_EPS` of the other boundary (a tangent leaving it, a curve that nearly
//! touches) is not on it. Every other piece is in or out by point containment at its middle.
//! The kept pieces are joined end to end; where several leave one point the one turning
//! furthest left is taken, which traces the boundary of a face of a subdivision with the face
//! on its left (M. de Berg, O. Cheong, M. van Kreveld, M. Overmars, "Computational Geometry:
//! Algorithms and Applications", 3rd ed., Springer 2008, §2.2), so regions that touch at a
//! point stay apart. Pieces shorter than the stitching tolerance are dropped and their ends
//! joined across the gap; where two in a row leave a gap wider than that (a segment about
//! that long, split inside), the chain runs on along the dropped pieces the result keeps, at
//! most twice the tolerance along them; a longer run of them is an error. The closed curves become regions as offsets do: counter-clockwise curves
//! are outer boundaries, clockwise ones holes. Arcs stay arcs.

use crate::Aabb2;
use crate::GeomError;
use crate::OffsetLimits;
use crate::Polyline;
use crate::Region;
use crate::Vec2;
use crate::Vertex;
use crate::isect::Grid;
use crate::isect::POINT_EPS;
use crate::isect::Points;
use crate::isect::Seg;
use crate::isect::intersections_touching;
use crate::offset::group;

/// A piece whose sample points all lie this close (mm) to a piece of the other set's boundary
/// with the same ends lies on it.
const ON_EPS: f64 = 1e-6;
/// Pieces whose ends are this close (mm) are joined; shorter pieces are dropped.
const STITCH_EPS: f64 = 1e-6;
/// Dropped pieces in a row that a chain may run along to cross one gap: their lengths add up to
/// at most this (mm). Two, the most one split inside a segment about `STITCH_EPS` long leaves
/// (the case this exists for); a longer run of short segments is a shape, not a gap, and
/// crossing it would move the boundary, so it stays an error.
const MAX_BRIDGE: f64 = 2.0 * STITCH_EPS;
/// A meeting point farther (mm) than this from a segment is moved onto it to split it (`on`);
/// crossings computed in the usual way lie within the rounding of both segments, far closer.
const OFF_SEGMENT: f64 = 1e-10;
/// Closed curves enclosing less area (mm²) are dropped.
const MIN_LOOP_AREA: f64 = 1e-9;
/// Tangent directions closer than this (radians) are the same when choosing the next piece.
const SAME_TURN: f64 = 1e-9;

/// The points of `a` that are not in `b`, as regions: `a` and `b` are each a set of valid
/// regions (no crossing boundaries, as [`crate::regions_from_loops`] and [`Region::offset`]
/// give). Regions of `a` whose boxes miss `b` come back unchanged and first, in their order;
/// the pieces of the others follow. Boundaries that coincide are handled (a piece of `a`'s
/// boundary on `b`'s stays where the two sets lie on opposite sides of it). Curves that cannot
/// be closed are [`GeomError::BooleanFailed`], never a wrong region; `limits` caps the
/// segments and the intersections ([`GeomError::TooComplex`]).
pub fn difference(
    a: &[Region],
    b: &[Region],
    limits: OffsetLimits,
) -> Result<Vec<Region>, GeomError> {
    difference_in(a, b, limits, true)
}

/// [`difference`]; `narrow` skips the work that cannot change the result far from `b`'s box
/// (the tests compare the two).
fn difference_in(
    a: &[Region],
    b: &[Region],
    limits: OffsetLimits,
    narrow: bool,
) -> Result<Vec<Region>, GeomError> {
    let pad = |bb: Aabb2| Aabb2 {
        min: bb.min - Vec2::new(ON_EPS, ON_EPS),
        max: bb.max + Vec2::new(ON_EPS, ON_EPS),
    };
    let Some(b_box) = b.iter().map(|r| pad(r.bbox())).reduce(Aabb2::union) else {
        return Ok(a.to_vec());
    };
    let (touched, mut out): (Vec<&Region>, Vec<Region>) = {
        let mut t = Vec::new();
        let mut o = Vec::new();
        for r in a {
            if overlap(pad(r.bbox()), b_box) {
                t.push(r);
            } else {
                o.push(r.clone());
            }
        }
        (t, o)
    };
    let Some(a_box) = touched.iter().map(|r| pad(r.bbox())).reduce(Aabb2::union) else {
        return Ok(out);
    };
    let others: Vec<&Region> = b.iter().filter(|r| overlap(pad(r.bbox()), a_box)).collect();
    let a_segs = segments(&touched, limits.max_segments)?;
    let b_segs = segments(&others, limits.max_segments)?;
    if a_segs.len().saturating_add(b_segs.len()) > limits.max_segments {
        return Err(GeomError::TooComplex {
            limit: limits.max_segments,
        });
    }

    // Split points per segment: (parameter, point).
    let ends = |s: &Seg| vec![(0.0, s.a), (1.0, s.b)];
    let mut a_splits: Vec<Vec<(f64, Vec2)>> = a_segs.iter().map(ends).collect();
    let mut b_splits: Vec<Vec<(f64, Vec2)>> = b_segs.iter().map(ends).collect();
    let b_boxes: Vec<Aabb2> = b_segs.iter().map(Seg::bbox).collect();
    let b_grid = Grid::new(&b_boxes, ON_EPS, 0.0);
    let mut count = 0usize;
    let too_many = GeomError::TooComplex {
        limit: limits.max_intersections,
    };
    // Pairs that meet more than once, which includes every pair that overlaps.
    let mut overlapping: Vec<(usize, usize)> = Vec::new();
    for (i, s) in a_segs.iter().enumerate() {
        // Every point two segments meet at lies within `END_SNAP` (= `ON_EPS`) of both, so a
        // segment whose box misses `b`'s box (both padded by `ON_EPS`) meets none of `b`'s.
        if narrow && !overlap(pad(rough_box(s)), b_box) {
            continue;
        }
        for j in b_grid.query(pad(s.bbox())) {
            let j = j as usize;
            let Some(t) = b_segs.get(j) else { continue };
            let points = intersections_touching(s, t);
            if points.len() > 1 {
                overlapping.push((i, j));
            }
            for (p, u, v) in points {
                count += 1;
                if count > limits.max_intersections {
                    return Err(too_many);
                }
                if let Some(sp) = a_splits.get_mut(i) {
                    sp.push((u, on(s, u, p)));
                }
                if let Some(sp) = b_splits.get_mut(j) {
                    sp.push((v, on(t, v, p)));
                }
            }
        }
    }
    // Where two segments overlap, each one's split points on the overlap split the other too
    // (a third boundary meeting one of them there, such as two regions of a set touching at a
    // point of the shared stretch), so the pieces along the overlap pair up end to end.
    let mut shared: Vec<(bool, usize, f64, Vec2)> = Vec::new();
    for &(i, j) in &overlapping {
        let (Some(s), Some(t), Some(s_sp), Some(t_sp)) = (
            a_segs.get(i),
            b_segs.get(j),
            a_splits.get(i),
            b_splits.get(j),
        ) else {
            continue;
        };
        for (to_a, seg, k, from, own) in [(true, s, i, t_sp, s_sp), (false, t, j, s_sp, t_sp)] {
            for &(_, p) in from {
                if seg.distance(p) <= POINT_EPS
                    && !own.iter().any(|q| (q.1 - p).length() <= POINT_EPS)
                    && let Some(u) = seg.param(p)
                {
                    count += 1;
                    if count > limits.max_intersections {
                        return Err(too_many);
                    }
                    shared.push((to_a, k, u, on(seg, u, p)));
                }
            }
        }
    }
    for (to_a, k, u, p) in shared {
        let splits = if to_a { &mut a_splits } else { &mut b_splits };
        if let Some(sp) = splits.get_mut(k) {
            sp.push((u, p));
        }
    }

    // Pieces shorter than `STITCH_EPS`, dropped by `split`.
    let mut a_short: Vec<Seg> = Vec::new();
    let mut b_short: Vec<Seg> = Vec::new();
    let a_pieces: Vec<Seg> = a_segs
        .iter()
        .zip(a_splits.iter_mut())
        .flat_map(|(s, sp)| split(s, sp, &mut a_short))
        .collect();
    let b_pieces: Vec<Seg> = b_segs
        .iter()
        .zip(b_splits.iter_mut())
        .flat_map(|(s, sp)| split(s, sp, &mut b_short))
        .collect();
    // Only `b`'s pieces near `a` are classified against `a`, and a piece of `a` is found
    // along one only when its start lies within `STITCH_EPS` of the other's: `a`'s pieces
    // starting farther from `b`'s box are never found, so they are left out of the index.
    let reach = Aabb2 {
        min: b_box.min - Vec2::new(STITCH_EPS, STITCH_EPS),
        max: b_box.max + Vec2::new(STITCH_EPS, STITCH_EPS),
    };
    let a_near: Vec<Seg> = a_pieces
        .iter()
        .filter(|p| !narrow || overlap(Aabb2 { min: p.a, max: p.a }, reach))
        .copied()
        .collect();
    let a_side = SetSide::new(&a_near, &touched);
    let b_side = SetSide::new(&b_pieces, &others);
    // Whether a piece of `a` or of `b` belongs to the result's boundary, by the other set's
    // side.
    let keep_a = |piece: &Seg, side: &SetSide| {
        if (narrow && !overlap(pad(rough_box(piece)), b_box)) || !overlap(pad(piece.bbox()), b_box)
        {
            true
        } else {
            match side.classify(piece) {
                Class::Out => true,
                Class::In => false,
                Class::On { same } => !same,
            }
        }
    };
    let keep_b = |piece: &Seg, side: &SetSide| {
        overlap(pad(piece.bbox()), a_box) && side.classify(piece) == Class::In
    };
    let mut pieces: Vec<Seg> = Vec::new();
    for piece in &a_pieces {
        if keep_a(piece, &b_side) {
            pieces.push(*piece);
        }
    }
    for piece in &b_pieces {
        if keep_b(piece, &a_side) {
            pieces.push(reversed(piece));
        }
    }
    // The short pieces the result's boundary would keep, classified as the others are, against
    // the other set's pieces short ones included (two boundaries that run together are split
    // alike, so a short piece of one lies along a short piece of the other): `a`'s as they run,
    // `b`'s reversed. `stitch` may cross a gap along them.
    let mut short: Vec<Seg> = Vec::new();
    if !a_short.is_empty() || !b_short.is_empty() {
        let with = |long: &[Seg], short: &[Seg]| -> Vec<Seg> {
            long.iter().chain(short).copied().collect()
        };
        let b_all = with(&b_pieces, &b_short);
        let a_all = with(&a_near, &a_short);
        let b_all_side = SetSide::new(&b_all, &others);
        let a_all_side = SetSide::new(&a_all, &touched);
        short.extend(a_short.iter().filter(|p| keep_a(p, &b_all_side)));
        short.extend(
            b_short
                .iter()
                .filter(|p| keep_b(p, &a_all_side))
                .map(reversed),
        );
    }
    let loops = stitch(&pieces, &short)?;
    let regions = group(loops).map_err(|e| match e {
        GeomError::OffsetFailed { at } => GeomError::BooleanFailed { at },
        other => other,
    })?;
    out.extend(regions);
    Ok(out)
}

/// A split point of `s` at parameter `u` for the meeting point `p`: `p` itself, or the point of
/// `s` at `u` where `p` lies off `s` (a touching point or another segment's end, up to
/// `ON_EPS` away), so that every piece lies on its segment; the two segments' points are
/// joined within `STITCH_EPS` like any others.
fn on(s: &Seg, u: f64, p: Vec2) -> Vec2 {
    if s.distance(p) > OFF_SEGMENT {
        s.at(u)
    } else {
        p
    }
}

/// A box holding [`Seg::bbox`], found without its angle tests: the chord's box, for an arc
/// widened to its circle's box. The circle's extreme points are computed as `Seg::bbox`
/// computes them, so the box holds them exactly.
fn rough_box(s: &Seg) -> Aabb2 {
    let mut bb = Aabb2 {
        min: s.a.min(s.b),
        max: s.a.max(s.b),
    };
    if let Some((c, r, _, _)) = s.arc {
        bb.add(c + Vec2::new(r, r));
        bb.add(c - Vec2::new(r, r));
    }
    bb
}

fn overlap(x: Aabb2, y: Aabb2) -> bool {
    x.min.x <= y.max.x && y.min.x <= x.max.x && x.min.y <= y.max.y && y.min.y <= x.max.y
}

/// Every boundary segment of `regions`, at most `limit` of them.
fn segments(regions: &[&Region], limit: usize) -> Result<Vec<Seg>, GeomError> {
    let mut out = Vec::new();
    for r in regions {
        for b in std::iter::once(r.outer()).chain(r.holes()) {
            for s in b.segments() {
                if out.len() >= limit {
                    return Err(GeomError::TooComplex { limit });
                }
                out.push(Seg::new(s));
            }
        }
    }
    Ok(out)
}

/// The pieces of `s` between its sorted split points; pieces shorter than `STITCH_EPS` are
/// left out (their ends are joined across the gap) and go to `short`.
fn split(s: &Seg, sp: &mut Vec<(f64, Vec2)>, short: &mut Vec<Seg>) -> Vec<Seg> {
    sp.sort_by(|x, y| x.0.total_cmp(&y.0));
    sp.dedup_by(|x, y| (x.1 - y.1).length() <= POINT_EPS);
    let mut out = Vec::new();
    for w in sp.windows(2) {
        let (Some(&(t0, p0)), Some(&(t1, p1))) = (w.first(), w.get(1)) else {
            continue;
        };
        let piece = s.sub(t0, t1, p0, p1);
        if (p1 - p0).length() <= STITCH_EPS {
            if (p1 - p0).length() >= crate::MIN_SEGMENT {
                short.push(Seg::new(piece));
            }
            continue;
        }
        out.push(Seg::new(piece));
    }
    out
}

fn reversed(s: &Seg) -> Seg {
    Seg::new(crate::Segment {
        a: s.b,
        b: s.a,
        bulge: -s.bulge,
    })
}

/// Where a piece lies relative to a set of regions.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Class {
    Out,
    In,
    /// On the set's boundary; `same` when the set lies on the piece's left too.
    On {
        same: bool,
    },
}

/// One set's boundary pieces (its segments split where the other set's boundary meets them),
/// indexed by their start points, and its regions.
struct SetSide<'a> {
    pieces: &'a [Seg],
    starts: Points,
    regions: &'a [&'a Region],
}

impl<'a> SetSide<'a> {
    fn new(pieces: &'a [Seg], regions: &'a [&'a Region]) -> Self {
        SetSide {
            pieces,
            starts: Points::new(pieces.iter().map(|p| p.a), STITCH_EPS),
            regions,
        }
    }

    /// The pieces from `from` to `to` (ends within `STITCH_EPS`) along which `piece` runs: its
    /// points at a quarter, a half and three quarters lie within `ON_EPS` of them.
    fn along(&self, piece: &Seg, from: Vec2, to: Vec2) -> impl Iterator<Item = &Seg> {
        self.starts
            .near(from)
            .into_iter()
            .filter_map(|k| self.pieces.get(k as usize))
            .filter(move |q| (q.a - from).length() <= STITCH_EPS)
            .filter(move |q| (q.b - to).length() <= STITCH_EPS)
            .filter(move |q| {
                [0.25, 0.5, 0.75]
                    .iter()
                    .all(|&f| q.distance(piece.at(f)) <= ON_EPS)
            })
    }

    /// On the set's boundary when one of its pieces has the same ends and runs along `piece`
    /// (both directions: the set lies on both sides, so `piece` is inside); otherwise in or out
    /// by containment of its middle. A piece that only comes within `ON_EPS` of the boundary
    /// (a tangent, a curve that nearly touches) is not on it: the ends must coincide too, as
    /// `isect` makes them for boundaries that overlap.
    fn classify(&self, piece: &Seg) -> Class {
        let same = self.along(piece, piece.a, piece.b).next().is_some();
        let opposite = self.along(piece, piece.b, piece.a).next().is_some();
        let mid = piece.at(0.5);
        match (same, opposite) {
            (true, true) => Class::In,
            (true, false) => Class::On { same: true },
            (false, true) => Class::On { same: false },
            (false, false) => {
                if self.regions.iter().any(|r| r.contains(mid)) {
                    Class::In
                } else {
                    Class::Out
                }
            }
        }
    }
}

/// Signed curvature: positive turning left.
fn curvature(s: &Seg) -> f64 {
    match s.arc {
        None => 0.0,
        Some((_, r, _, sweep)) => sweep.signum() / r,
    }
}

/// The unused piece of `set` leaving `end` (its start within `STITCH_EPS`) that turns furthest
/// left from the direction `t_in` (ties: curving furthest left, then the earlier piece).
fn leaving(set: &[Seg], starts: &Points, used: &[bool], end: Vec2, t_in: Vec2) -> Option<usize> {
    starts
        .near(end)
        .into_iter()
        .map(|c| c as usize)
        .filter(|&c| !used.get(c).copied().unwrap_or(true))
        .filter_map(|c| Some((c, set.get(c)?)))
        .filter(|(_, p)| (p.a - end).length() <= STITCH_EPS)
        .map(|(c, p)| {
            let t = p.tangents().0;
            let turn = crate::m::atan2(t_in.cross(t), t_in.dot(t));
            (c, turn, curvature(p))
        })
        .reduce(|best, cand| {
            let better = if (cand.1 - best.1).abs() > SAME_TURN {
                cand.1 > best.1
            } else {
                cand.2 > best.2
            };
            if better { cand } else { best }
        })
        .map(|(c, _, _)| c)
}

/// Joins pieces end to end into closed curves; at a point several pieces leave, the one
/// turning furthest left (ties: curving furthest left, then the earlier piece). Where no piece
/// leaves the end of a chain, the gap is one that pieces shorter than `STITCH_EPS` left when
/// `split` dropped them: several in a row (a segment of the input about `STITCH_EPS` long,
/// split inside) leave a gap wider than one. The chain then runs on along the `short` pieces
/// (those the result's boundary keeps), chosen by the same rule, until a piece leaves where
/// they end, at most `MAX_BRIDGE` along them; they add no vertex, so the curve crosses the gap
/// as it crosses any other. A chain that cannot close even so is an error; curves without area
/// are dropped.
fn stitch(pieces: &[Seg], short: &[Seg]) -> Result<Vec<Polyline>, GeomError> {
    let starts = Points::new(pieces.iter().map(|p| p.a), STITCH_EPS);
    let short_starts = Points::new(short.iter().map(|p| p.a), STITCH_EPS);
    let mut used = vec![false; pieces.len()];
    let mut short_used = vec![false; short.len()];
    let mut out = Vec::new();
    for first in 0..pieces.len() {
        if used.get(first).copied().unwrap_or(true) {
            continue;
        }
        let Some(p0) = pieces.get(first) else {
            continue;
        };
        if let Some(u) = used.get_mut(first) {
            *u = true;
        }
        let mut chain = vec![*p0];
        let mut end = p0.b;
        let mut t_in = p0.tangents().1;
        // How far the chain has run along short pieces since the last piece.
        let mut bridged = 0.0;
        // Every step uses up one piece or one short piece, so this ends.
        loop {
            if (end - p0.a).length() <= STITCH_EPS {
                break;
            }
            if let Some(next) = leaving(pieces, &starts, &used, end, t_in) {
                if let Some(u) = used.get_mut(next) {
                    *u = true;
                }
                let Some(p) = pieces.get(next) else {
                    break;
                };
                chain.push(*p);
                end = p.b;
                t_in = p.tangents().1;
                bridged = 0.0;
            } else if let Some(next) = leaving(short, &short_starts, &short_used, end, t_in)
                && let Some(p) = short.get(next)
                && bridged + (p.b - p.a).length() <= MAX_BRIDGE
            {
                if let Some(u) = short_used.get_mut(next) {
                    *u = true;
                }
                bridged += (p.b - p.a).length();
                end = p.b;
                t_in = p.tangents().1;
            } else {
                return Err(GeomError::BooleanFailed { at: end });
            }
        }
        let vertices: Vec<Vertex> = chain.iter().map(|p| Vertex::arc(p.a, p.bulge)).collect();
        if let Ok(p) = Polyline::new(vertices, true)
            && p.signed_area().is_some_and(|a| a.abs() > MIN_LOOP_AREA)
        {
            out.push(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
