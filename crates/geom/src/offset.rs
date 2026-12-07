//! Offsetting closed curves with arcs, and building regions from loops.
//!
//! Source: X.-Z. Liu, J.-H. Yong, G.-Q. Zheng, J.-G. Sun, "An offset algorithm for polyline
//! curves", Computers in Industry 58 (2007) 240–254: offset every line and arc segment (an arc
//! keeps its centre, its radius changes by the offset distance, and it degenerates when the
//! radius would reach zero), close the gaps at convex corners with arcs around the original
//! vertex, split the raw offset curves at all their mutual intersections, discard every piece
//! closer to the original curves than the offset distance, and join the rest end to end into
//! closed curves. Where two lines meet at a reflex corner, the overlap of their raw offsets past
//! their crossing is discarded by its parameters, not by its distance: at a nearly straight
//! corner it is too close to the offset distance for the distance test to see. Where the region
//! pinches to zero width (two sides exactly twice the distance apart), the kept pieces along the
//! pinch come in pairs running opposite ways along one path; they bound nothing and are dropped,
//! so the curves on either side join across the pinch and meet at cusps. A cusp turns the way
//! the curvatures of its two segments say (differential geometry of plane curves: two curves
//! leaving a point with one tangent separate as (κ₁ − κ₂)s²/2). The same parameter cut trims
//! a nearly straight reflex corner of a line and an arc or of two arcs, and the corner the two
//! neighbours of an arc inverted past its centre make (no point of an inverted arc's raw offset
//! lies on the offset curve, which drops it there; where no cut spans it, its raw offset stays
//! for the distance test). Where the cuts at both corners of a short segment overlap on it,
//! both are dropped and the distance test judges the pieces. What is left of such an overlap
//! is dropped, within a stated bound: pieces of a closed curve that run back along their
//! neighbour (within 10°), at most 4·STITCH_EPS (4e-6 mm) in all at one junction, tips totalling
//! that much at the dead ends of one curve, and an open chain at most twice that long. A dropped
//! piece runs out and back along the curve, so it encloses no area; the curve moves by at most
//! the bound. A step back that the bound leaves where a longer needle was cut part of the way (a
//! piece that runs back along the one before it, and the next runs on over it again) goes
//! whatever its length: the three run along one path, which the curve covers without it. A
//! closed curve that bounds no area (within 1e-9 mm²) is left out; one that bounds an area is
//! never left out: a piece shorter than a segment can be goes from it, and if it still cannot
//! be built the offset is an error. Regions from loops use the even-odd nesting rule (a loop
//! inside an even number of other loops is an outer boundary).

use crate::Aabb2;
use crate::GeomError;
use crate::Polyline;
use crate::Region;
use crate::Segment;
use crate::Vec2;
use crate::Vertex;
use crate::curve::MIN_SEGMENT;
use crate::isect::Grid;
use crate::isect::POINT_EPS;
use crate::isect::Seg;
use crate::isect::intersections;
use crate::m;

/// Pieces whose ends are this close (mm) are joined when stitching; shorter pieces are dropped.
const STITCH_EPS: f64 = 1e-6;

/// A kept piece at least this close to the offset distance (mm) is certainly valid: its
/// shortfall is rounding. Pieces between this and the keep tolerance (1e-6 mm) are uncertain:
/// at a very shallow corner the invalid overlap of two raw offsets falls short of the distance
/// by only about d·θ²/8 for a turn of θ, which no fixed tolerance separates from rounding.
const ROUNDING: f64 = 1e-9;

/// A piece of a raw offset curve that survived pruning.
#[derive(Debug, Clone, Copy)]
struct Piece {
    seg: Segment,
    /// Position of its raw segment in the raw curve.
    seq: usize,
    certain: bool,
}

/// Work limits for offsetting and for [`crate::difference`]; exceeding one is
/// [`GeomError::TooComplex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetLimits {
    /// Raw offset segments, joins included (for a difference: the boundary segments taking
    /// part).
    pub max_segments: usize,
    pub max_intersections: usize,
}

impl Default for OffsetLimits {
    fn default() -> Self {
        OffsetLimits {
            max_segments: 1_000_000,
            max_intersections: 5_000_000,
        }
    }
}

/// A raw offset segment and its place in the raw curve (for stitching preferences).
struct Raw {
    seg: Seg,
    seq: usize,
    /// The range of its parameter that pruning may keep: all of it, or less where a corner
    /// cut ([`corner_cuts`]) takes the rest away; an empty range for the join at such a corner.
    keep: (f64, f64),
}

/// The raw offset of one segment to the left by `dl`; `None` when an arc shrinks to its centre.
fn offset_segment(s: &Seg, dl: f64) -> Option<Seg> {
    match s.arc {
        None => {
            let d = s.b - s.a;
            let n = d.perp() * (dl / d.length());
            Some(Seg::new(Segment {
                a: s.a + n,
                b: s.b + n,
                bulge: 0.0,
            }))
        }
        Some((c, r, _, sweep)) => {
            // Left of a counter-clockwise arc is towards its centre.
            let r2 = r - dl * sweep.signum();
            let k = r2 / r;
            let a = c + (s.a - c) * k;
            let b = c + (s.b - c) * k;
            if r2 > POINT_EPS {
                Some(Seg::new(Segment {
                    a,
                    b,
                    bulge: s.bulge,
                }))
            } else if r2 < -POINT_EPS && (b - a).length() > POINT_EPS {
                // Inverted past the centre: a placeholder line, which pruning removes.
                Some(Seg::new(Segment { a, b, bulge: 0.0 }))
            } else {
                None
            }
        }
    }
}

/// Whether `boundary` encloses no area: at most [`ROUNDING`] times its length, two sides that
/// run along each other (a lens of two coincident arcs, its sign rounding). Such a loop is
/// offset as plain raw curves are, without the rules for inverted arcs and arc corners
/// ([`raw_curve`]): its coincident sides keep each other's raw offsets exactly at the distance,
/// so the curve they close bounds nothing again and is dropped, whereas without the inverted
/// arcs' placeholders its pieces would not close.
fn zero_area(boundary: &Polyline) -> bool {
    boundary
        .signed_area()
        .is_some_and(|a| a.abs() <= ROUNDING * boundary.length())
}

/// Whether `o`, the raw offset of `s`, is the placeholder line of an arc inverted past its
/// centre ([`offset_segment`]). No point of it lies on the offset: the point opposite the arc's
/// point at angle φ lies |r₂| + r = d from it but strictly closer to the rest of the arc, by
/// about |r₂|·r·Δ²/(2d) for an arc Δ away. At a short arc that is below any rounding tolerance,
/// so the distance test alone kept it, as a needle running back along the curve.
fn inverted(s: &Seg, o: &Seg) -> bool {
    s.arc.is_some() && o.arc.is_none()
}

/// The raw offset curve of one closed boundary: offset segments and the joins between them.
fn raw_curve(
    boundary: &Polyline,
    dl: f64,
    out: &mut Vec<Raw>,
    limit: usize,
) -> Result<(), GeomError> {
    let segs: Vec<Seg> = boundary.segments().map(Seg::new).collect();
    let n = segs.len();
    let offs: Vec<Option<Seg>> = segs.iter().map(|s| offset_segment(s, dl)).collect();
    // The rules for inverted arcs and arc corners hold except on a loop of zero area.
    let plain = zero_area(boundary);
    let inv: Vec<bool> = segs
        .iter()
        .zip(&offs)
        .map(|(s, o)| !plain && o.as_ref().is_some_and(|o| inverted(s, o)))
        .collect();
    let is_inv = |k: usize| inv.get(k).copied().unwrap_or(false);
    // Start and end of each raw segment; a collapsed arc is a point at its centre.
    let ends = |i: usize| -> Option<(Vec2, Vec2)> {
        let s = segs.get(i)?;
        match offs.get(i)? {
            Some(o) => Some((o.a, o.b)),
            None => s.arc.map(|(c, ..)| (c, c)),
        }
    };
    // The corner after segment `i` (the one whose cut ends it): `i + 1`, or `i + 2` across an
    // inverted arc ([`before`]).
    let after = |i: usize| {
        let j = (i + 1) % n;
        let k = (i + 2) % n;
        if n >= 3 && is_inv(j) && before(&inv, k) == i {
            k
        } else {
            j
        }
    };
    let mut cuts = corner_cuts(&segs, &offs, &inv, !plain, dl);
    // The cuts at the two corners of a segment are found apart; on a short segment between two
    // cut corners they can overlap and leave it nothing, and its neighbours would end on a piece
    // that is not there. Both cuts are then dropped and the pieces left to the distance test.
    // Each round drops two cuts or ends, so this takes at most `n` rounds.
    for _ in 0..n {
        let empty = (0..n).find(|&i| {
            !is_inv(i)
                && match (
                    cuts.get(i).copied().flatten(),
                    cuts.get(after(i)).copied().flatten(),
                ) {
                    (Some(lo), Some(hi)) => lo.on_next >= hi.on_prev,
                    _ => false,
                }
        });
        let Some(i) = empty else {
            break;
        };
        for c in [i, after(i)] {
            if let Some(cut) = cuts.get_mut(c) {
                *cut = None;
            }
        }
    }
    let cut_at = |c: usize| cuts.get(c).copied().flatten();
    for i in 0..n {
        if let Some(Some(o)) = offs.get(i) {
            // Kept between the cuts of its corners: `i` before it, `i + 1` after it. An arc
            // inverted past its centre (`inverted`) is dropped where its neighbours' cut across
            // it exists. Where none does (at a sharp corner, where the cut does not apply, or in
            // a run of inverted arcs), it is kept whole, for the distance test to judge:
            // dropped, it would leave a gap the curve cannot close across.
            let lo = cut_at(i).map_or(0.0, |c| c.on_next);
            let hi = cut_at(after(i)).map_or(1.0, |c| c.on_prev);
            let keep = if !is_inv(i) {
                (lo, hi)
            } else if cut_at(after((i + n - 1) % n)).is_some() {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            };
            push(out, *o, keep, limit)?;
        }
        let j = (i + 1) % n;
        // The join at a cut corner lies in the overlap, entirely too close to the boundary. It
        // stays in the raw curve, so the crossings everything else is split at stay the same.
        // Across an inverted arc both joins beside it lie in the overlap its neighbours' cut
        // removes.
        let across =
            (is_inv(j) && cut_at(after(i)).is_some()) || (is_inv(i) && cut_at(j).is_some());
        let keep = if cut_at(j).is_some() || across {
            (1.0, 0.0)
        } else {
            (0.0, 1.0)
        };
        let (Some((_, e)), Some((s2, _)), Some(si), Some(sj)) =
            (ends(i), ends(j), segs.get(i), segs.get(j))
        else {
            continue;
        };
        if (e - s2).length() <= POINT_EPS {
            continue;
        }
        let v = sj.a;
        let (_, t_in) = si.tangents();
        let (t_out, _) = sj.tangents();
        let (turn, cusp) = turn_sign(si, sj, t_in, t_out, dl);
        let gap = turn * dl < 0.0;
        let join = if gap {
            let (pe, ps) = (e - v, s2 - v);
            // At a cusp the join is a half turn the way the boundary turns.
            let ang = if cusp {
                turn.signum() * m::PI
            } else {
                m::atan2(pe.cross(ps), pe.dot(ps))
            };
            Segment {
                a: e,
                b: s2,
                bulge: m::tan(ang / 4.0),
            }
        } else {
            Segment {
                a: e,
                b: s2,
                bulge: 0.0,
            }
        };
        push(out, Seg::new(join), keep, limit)?;
    }
    Ok(())
}

/// Where the raw offsets of two lines that meet at a reflex corner cross: the parameters of
/// the crossing on the earlier and on the later one.
#[derive(Debug, Clone, Copy)]
struct Cut {
    on_prev: f64,
    on_next: f64,
}

/// The cuts at the corners of a boundary, the one at index `c` where segment `c − 1` meets
/// segment `c`. At a reflex corner of two lines, on the side the offset moves to, the two raw
/// offsets overlap past their crossing, and every point of that overlap is closer than the
/// offset distance to the other line's segment: the distance to a segment is convex along a
/// line, it is the offset distance at the crossing (which lies on both raw offsets) and less at
/// the raw offset's end. Pruning drops the overlap by its parameters instead of by the distance
/// test, which cannot see it at a nearly straight corner: turning by θ, the overlap falls short
/// of the distance by only about d·θ²/4, below any rounding tolerance, and was kept as a spike
/// of zero width that pinches the curve. The crossing is computed with the arguments in the
/// raw curve's order, as splitting computes it, so the parameters match the split points bit
/// for bit. A line and an arc, or two arcs, overlap the same way at a nearly straight reflex
/// corner (their end tangents turn towards the offset side), and so do the two neighbours of an
/// arc inverted past its centre ([`before`]); for them the crossing nearest the corner, within
/// twice the distance of it, bounds the overlap. A loop of zero area keeps the cuts of lines
/// only (`arcs` false, [`zero_area`]).
fn corner_cuts(
    segs: &[Seg],
    offs: &[Option<Seg>],
    inv: &[bool],
    arcs: bool,
    dl: f64,
) -> Vec<Option<Cut>> {
    let n = segs.len();
    let is_inv = |k: usize| inv.get(k).copied().unwrap_or(false);
    (0..n)
        .map(|c| {
            let i = before(inv, c);
            if i == c || is_inv(c) {
                return None;
            }
            let (si, sc) = (segs.get(i)?, segs.get(c)?);
            let (oi, oc) = (offs.get(i)?.as_ref()?, offs.get(c)?.as_ref()?);
            let adjacent = i == (c + n - 1) % n;
            let lines = adjacent && si.arc.is_none() && sc.arc.is_none();
            if !lines && !arcs {
                return None;
            }
            let (_, t_in) = si.tangents();
            let (t_out, _) = sc.tangents();
            let cross = if lines {
                (si.b - si.a).cross(sc.b - sc.a)
            } else {
                t_in.cross(t_out)
            };
            if cross * dl <= 0.0 || (!lines && t_in.dot(t_out) <= 0.0) {
                return None;
            }
            if inverted(si, oi) || inverted(sc, oc) {
                return None;
            }
            // Segment 0 comes first in the raw curve, segment n − 1 last.
            let found = if c < i {
                intersections(oc, oi)
                    .into_iter()
                    .map(|(_, w, u)| (u, w))
                    .collect::<Vec<_>>()
            } else {
                intersections(oi, oc)
                    .into_iter()
                    .map(|(_, u, w)| (u, w))
                    .collect()
            };
            let mut within = found
                .into_iter()
                .filter(|&(u, w)| u > 0.0 && u <= 1.0 && (0.0..1.0).contains(&w));
            if lines {
                return within.next().map(|(u, w)| Cut {
                    on_prev: u,
                    on_next: w,
                });
            }
            // A line and an arc, or two arcs, can cross twice: the crossing nearest the corner
            // bounds its overlap, and only one within reach of the vertex is taken (a turn of up
            // to a right angle puts it within √2·d). Across an inverted arc likewise.
            let v = sc.a;
            within
                .map(|(u, w)| (u, w, (oi.at(u) - v).length()))
                .filter(|&(.., r)| r <= 2.0 * dl.abs())
                .min_by(|x, y| x.2.total_cmp(&y.2))
                .map(|(u, w, _)| Cut {
                    on_prev: u,
                    on_next: w,
                })
        })
        .collect()
}

/// The segment whose raw offset meets segment `c`'s at the corner before `c`: `c − 1`, or
/// `c − 2` across an arc inverted past its centre, which bounds nothing ([`inverted`]); its two
/// neighbours' raw offsets then overlap like those at a corner, a few times the inverted
/// arc's length apart, and are cut the same way.
fn before(inv: &[bool], c: usize) -> usize {
    let n = inv.len();
    let i = (c + n - 1) % n;
    if n >= 3 && inv.get(i).copied().unwrap_or(false) {
        (c + n - 2) % n
    } else {
        i
    }
}

/// Signed curvature (positive: turning left) of a segment.
fn curvature(s: &Seg) -> f64 {
    s.arc.map_or(0.0, |(_, r, _, sweep)| sweep.signum() / r)
}

/// Which way the boundary turns at the vertex from `si` into `sj` (positive: left, negative:
/// right), and whether the vertex is a cusp. At a cusp the tangents are antiparallel, up to
/// rounding, and cannot tell; the curvatures decide: the reversed incoming segment and the
/// outgoing one leave the vertex together, and if the outgoing one bends to the right of the
/// other (κ_in + κ_out < 0) the region on the left is the sliver between them, a left turn.
/// Cusps arise where a zero-width pinch was cut out of a region (`cancel_opposite`), and the
/// cut's ends carry rounding: they are joined within `STITCH_EPS`, which tilts a segment's end
/// tangent by up to about `STITCH_EPS` / its chord. So the curvatures decide only when the
/// residual angle α is within that rounding and the two segments, α apart, would also cross
/// within 2α/|κ_in + κ_out| of the vertex (to second order), closer than the shorter segment
/// and the offset distance; any larger α is a real corner and its sign decides, however
/// sharp (two arcs meeting at the tips of a lens). Two straight segments doubling back are a
/// slit into the region: the right turn when offsetting to the left, so the join goes round
/// the slit's end.
fn turn_sign(si: &Seg, sj: &Seg, t_in: Vec2, t_out: Vec2, dl: f64) -> (f64, bool) {
    let cross = t_in.cross(t_out);
    if t_in.dot(t_out) < 0.0 {
        let k = curvature(si) + curvature(sj);
        let shorter = (si.b - si.a).length().min((sj.b - sj.a).length());
        let rounding = STITCH_EPS / shorter.max(STITCH_EPS);
        let reach = shorter.min(dl.abs());
        if k != 0.0 && cross.abs() <= rounding && cross.abs() <= k.abs() * reach / 2.0 {
            return (-k, true);
        }
        if cross.abs() <= 1e-12 {
            return (-dl, true);
        }
    }
    (cross, false)
}

fn push(out: &mut Vec<Raw>, seg: Seg, keep: (f64, f64), limit: usize) -> Result<(), GeomError> {
    if out.len() >= limit {
        return Err(GeomError::TooComplex { limit });
    }
    let seq = out.len();
    out.push(Raw { seg, seq, keep });
    Ok(())
}

/// Offsets closed boundaries to their left by `dl` (mm; negative: to the right) and returns
/// the resulting closed curves. Every curve of the input is offset together, so a hole and an
/// outer boundary that meet merge correctly.
pub fn offset_loops(
    boundaries: &[Polyline],
    dl: f64,
    limits: OffsetLimits,
) -> Result<Vec<Polyline>, GeomError> {
    if !dl.is_finite() {
        return Err(GeomError::BadTolerance);
    }
    if boundaries.iter().any(|b| !b.is_closed()) {
        return Err(GeomError::NotClosed);
    }
    if dl == 0.0 {
        return Ok(boundaries.to_vec());
    }
    let dist = dl.abs();
    let mut raw: Vec<Raw> = Vec::new();
    for b in boundaries {
        raw_curve(b, dl, &mut raw, limits.max_segments)?;
    }

    // Split points per raw segment: (parameter, point).
    let mut splits: Vec<Vec<(f64, Vec2)>> = raw
        .iter()
        .map(|r| vec![(0.0, r.seg.a), (1.0, r.seg.b)])
        .collect();
    let boxes: Vec<Aabb2> = raw.iter().map(|r| r.seg.bbox()).collect();
    let grid = Grid::new(&boxes, POINT_EPS, 0.0);
    let mut count = 0usize;
    for (i, ri) in raw.iter().enumerate() {
        let Some(bi) = boxes.get(i) else { continue };
        let q = Aabb2 {
            min: bi.min - Vec2::new(POINT_EPS, POINT_EPS),
            max: bi.max + Vec2::new(POINT_EPS, POINT_EPS),
        };
        for j in grid.query(q) {
            let j = j as usize;
            if j <= i {
                continue;
            }
            let Some(rj) = raw.get(j) else { continue };
            for (p, u, v) in intersections(&ri.seg, &rj.seg) {
                count += 1;
                if count > limits.max_intersections {
                    return Err(GeomError::TooComplex {
                        limit: limits.max_intersections,
                    });
                }
                if let Some(s) = splits.get_mut(i) {
                    s.push((u, p));
                }
                if let Some(s) = splits.get_mut(j) {
                    s.push((v, p));
                }
            }
        }
    }

    // Pieces between consecutive split points, kept when no original curve is closer than
    // the offset distance.
    let originals: Vec<Seg> = boundaries
        .iter()
        .flat_map(|b| b.segments().map(Seg::new).collect::<Vec<_>>())
        .collect();
    let obox: Vec<Aabb2> = originals.iter().map(|s| s.bbox()).collect();
    let ogrid = Grid::new(&obox, dist, 0.0);
    let tol = 1e-6 + 1e-9 * dist;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut bridges: Vec<Segment> = Vec::new();
    for (k, r) in raw.iter().enumerate() {
        let Some(sp) = splits.get_mut(k) else {
            continue;
        };
        sp.sort_by(|x, y| x.0.total_cmp(&y.0));
        sp.dedup_by(|x, y| (x.1 - y.1).length() <= POINT_EPS);
        for w in sp.windows(2) {
            let (Some(&(t0, p0)), Some(&(t1, p1))) = (w.first(), w.get(1)) else {
                continue;
            };
            let short = (p1 - p0).length() <= STITCH_EPS;
            if short && (p1 - p0).length() <= POINT_EPS {
                continue;
            }
            let t_mid = (t0 + t1) / 2.0;
            if t_mid < r.keep.0 || t_mid > r.keep.1 {
                continue;
            }
            let mid = r.seg.at(t_mid);
            let near = ogrid.query(Aabb2 { min: mid, max: mid });
            let closest = near
                .iter()
                .filter_map(|&o| originals.get(o as usize))
                .map(|o| o.distance(mid))
                .fold(f64::INFINITY, f64::min);
            if closest >= dist - tol && short {
                bridges.push(r.seg.sub(t0, t1, p0, p1));
            } else if closest >= dist - tol {
                let certain = closest >= dist - ROUNDING;
                pieces.push(Piece {
                    seg: r.seg.sub(t0, t1, p0, p1),
                    seq: r.seq,
                    certain,
                });
            }
        }
    }
    let pieces = cancel_opposite(pieces);
    stitch(pieces, &bridges)
}

/// Drops every pair of kept pieces that run along the same path in opposite directions. Where
/// the region pinches to zero width (an island exactly twice the offset distance from a wall,
/// two islands that far apart), the raw offsets of the two sides meet along a stretch from
/// opposite sides; that stretch encloses nothing and bounds no area, so neither copy is part of
/// a boundary, and the curves on either side join across its ends instead. Splitting at all
/// intersections ends both copies at the same points (an overlap is split at its ends).
fn cancel_opposite(pieces: Vec<Piece>) -> Vec<Piece> {
    let starts: Vec<Aabb2> = pieces
        .iter()
        .map(|p| Aabb2 {
            min: p.seg.a,
            max: p.seg.a,
        })
        .collect();
    let grid = Grid::new(&starts, STITCH_EPS, 0.0);
    let mut dropped = vec![false; pieces.len()];
    for (i, p) in pieces.iter().enumerate() {
        if dropped.get(i).copied().unwrap_or(true) {
            continue;
        }
        let mid = Seg::new(p.seg).at(0.5);
        let twin = grid
            .query(Aabb2 {
                min: p.seg.b,
                max: p.seg.b,
            })
            .into_iter()
            .map(|j| j as usize)
            .find(|&j| {
                j != i
                    && !dropped.get(j).copied().unwrap_or(true)
                    && pieces.get(j).is_some_and(|q| {
                        (q.seg.a - p.seg.b).length() <= STITCH_EPS
                            && (q.seg.b - p.seg.a).length() <= STITCH_EPS
                            && (Seg::new(q.seg).at(0.5) - mid).length() <= STITCH_EPS
                    })
            });
        if let Some(j) = twin {
            for k in [i, j] {
                if let Some(d) = dropped.get_mut(k) {
                    *d = true;
                }
            }
        }
    }
    pieces
        .into_iter()
        .zip(dropped)
        .filter_map(|(p, d)| (!d).then_some(p))
        .collect()
}

/// Joins pieces end to end into closed curves, preferring the piece that followed in the raw
/// curve, then certain pieces. A chain of uncertain pieces only is the numerical residue of a
/// shallow corner and is dropped; any other chain that cannot close is an error.
/// Degenerate curves (zero area) are dropped too. `bridges` are kept pieces shorter than
/// `STITCH_EPS`, left out of the curves: where no piece starts at a chain's end, the chain
/// crosses one starting there, so that a run of them (a raw arc too short to keep, split in
/// two) leaves no gap wider than `STITCH_EPS` between the pieces on either side.
fn stitch(pieces: Vec<Piece>, bridges: &[Segment]) -> Result<Vec<Polyline>, GeomError> {
    let mut bridged = vec![false; bridges.len()];
    let starts: Vec<Aabb2> = pieces
        .iter()
        .map(|p| Aabb2 {
            min: p.seg.a,
            max: p.seg.a,
        })
        .collect();
    let grid = Grid::new(&starts, STITCH_EPS, 0.0);
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    // Certain pieces first, so every chain that can close starts on solid ground.
    let order = (0..pieces.len())
        .filter(|&i| pieces.get(i).is_some_and(|p| p.certain))
        .chain((0..pieces.len()).filter(|&i| pieces.get(i).is_some_and(|p| !p.certain)));
    for first in order {
        if used.get(first).copied().unwrap_or(true) {
            continue;
        }
        let Some(&p0) = pieces.get(first) else {
            continue;
        };
        if let Some(u) = used.get_mut(first) {
            *u = true;
        }
        let mut chain = vec![p0];
        // The length of every piece the chain took, dropped needle tips included.
        let mut span = (p0.seg.b - p0.seg.a).length();
        // The length of the tips backed off at dead ends, at most `NEEDLE` in all.
        let mut popped = 0.0;
        let mut seq = p0.seq;
        let mut end = p0.seg.b;
        let mut closed = true;
        // Every step uses up one piece, so this ends.
        loop {
            if (end - p0.seg.a).length() <= STITCH_EPS {
                break;
            }
            let cands: Vec<usize> = grid
                .query(Aabb2 { min: end, max: end })
                .into_iter()
                .map(|c| c as usize)
                .filter(|&c| {
                    !used.get(c).copied().unwrap_or(true)
                        && pieces
                            .get(c)
                            .is_some_and(|p| (p.seg.a - end).length() <= STITCH_EPS)
                })
                .collect();
            let pick = |want: &dyn Fn(&Piece) -> bool| {
                cands
                    .iter()
                    .copied()
                    .find(|&c| pieces.get(c).is_some_and(want))
            };
            let next = pick(&|p| p.certain && p.seq == seq + 1)
                .or_else(|| pick(&|p| p.certain))
                .or_else(|| pick(&|p| p.seq == seq + 1))
                .or_else(|| cands.first().copied());
            let Some(next) = next else {
                let bridge = bridges.iter().enumerate().find(|(k, b)| {
                    !bridged.get(*k).copied().unwrap_or(true) && (b.a - end).length() <= STITCH_EPS
                });
                if let Some((k, b)) = bridge {
                    if let Some(u) = bridged.get_mut(k) {
                        *u = true;
                    }
                    end = b.b;
                    continue;
                }
                // A dead end after a piece no longer than `NEEDLE`: the piece is the tip of a
                // needle (`without_needles`), the overlap past a crossing that the distance test
                // could not see; the curve goes on from its start. The tips backed off in a chain
                // total at most `NEEDLE`; past that the dead end is an error.
                if chain.len() > 1
                    && let Some(last) = chain.last()
                    && popped + (last.seg.b - last.seg.a).length() <= NEEDLE
                {
                    popped += (last.seg.b - last.seg.a).length();
                    chain.pop();
                    if let Some(prev) = chain.last() {
                        seq = prev.seq;
                        end = prev.seg.b;
                    }
                    continue;
                }
                closed = false;
                break;
            };
            if let Some(u) = used.get_mut(next) {
                *u = true;
            }
            let Some(&p) = pieces.get(next) else {
                break;
            };
            chain.push(p);
            span += (p.seg.b - p.seg.a).length();
            seq = p.seq;
            end = p.seg.b;
        }
        // Uncertain pieces alone, closed or not, are the residue of a shallow corner; an open
        // chain no longer than two needles is what is left of one (`without_needles`) once the
        // curve went on past it.
        if chain.iter().all(|p| !p.certain) || (!closed && span <= 2.0 * NEEDLE) {
            continue;
        }
        if !closed {
            return Err(GeomError::OffsetFailed { at: end });
        }
        let chain = without_needles(chain);
        let at = chain.first().map_or(end, |p| p.seg.a);
        // A piece shorter than a segment can be (a crossing split it next to its end) goes; it
        // moves the curve by less than `MIN_SEGMENT`. Its start stays as the next piece's start,
        // with the next piece's bulge.
        let mut vertices: Vec<Vertex> = Vec::with_capacity(chain.len());
        for p in &chain {
            match vertices.last_mut() {
                Some(last) if (p.seg.a - last.p).length() < MIN_SEGMENT => last.bulge = p.seg.bulge,
                _ => vertices.push(Vertex::arc(p.seg.a, p.seg.bulge)),
            }
        }
        while vertices.len() > 1
            && let (Some(first), Some(last)) = (vertices.first(), vertices.last())
            && (first.p - last.p).length() < MIN_SEGMENT
        {
            vertices.pop();
        }
        // A closed chain that bounds nothing (the two sides of a pinch, or a loop a few
        // rounding errors across) is left out; one that bounds an area is a curve of the offset,
        // and one of those that cannot be built is an error, never left out. The area is taken
        // from the pieces, about the chain's start, so it is known either way.
        let area: f64 = chain
            .iter()
            .map(|p| {
                Segment {
                    a: p.seg.a - at,
                    b: p.seg.b - at,
                    bulge: p.seg.bulge,
                }
                .area_term()
            })
            .sum();
        if area.abs() <= 1e-9 {
            continue;
        }
        let p = Polyline::new(vertices, true).map_err(|_| GeomError::OffsetFailed { at })?;
        if p.signed_area().is_some_and(|a| a.abs() > 1e-9) {
            out.push(p);
        }
    }
    Ok(out)
}

/// Pieces of a closed curve no longer than this (mm) that double back on a neighbour are
/// dropped ([`without_needles`]).
const NEEDLE: f64 = 4.0 * STITCH_EPS;

/// The cosine of the largest angle (10°) between a needle and the reverse of its neighbour.
const NEEDLE_COS: f64 = 0.984_807_753_012_208;

/// `chain`, a closed curve, without the needles that rounding leaves: a piece no longer than
/// [`NEEDLE`] that runs back along its neighbour (the two nearly opposite, within 10°, and the
/// piece's far end within 2·`STITCH_EPS` of the neighbour), both of them when both are that short
/// (the two sides of the needle's tip). A valid offset turns back only at a cusp, between two
/// long pieces; a short piece that runs back is the residue of an overlap the distance test could
/// not see (it falls short of the distance by far less than any rounding tolerance: at an arc
/// inverted past its centre, by about |r₂|·r·Δ²/(2d)), and offsetting such a curve again could
/// not close it. What is dropped one after another at a junction (a tip counting as its longer
/// side) totals at most `NEEDLE`, so an acute corner made of short pieces is never worn away; the
/// curve moves by at most `NEEDLE`. A step back ([`back_step`]), which a needle cut part of the
/// way leaves, goes whatever its length: the curve covers the same points without it.
fn without_needles(mut chain: Vec<Piece>) -> Vec<Piece> {
    let mut i = 0;
    let mut steady = 0;
    // The length dropped at the junction being checked, since the scan last moved on.
    let mut dropped = 0.0;
    // Every step either drops a piece or moves on; `steady` counts the junctions checked since
    // the last drop, so this ends once a full round drops nothing.
    while chain.len() >= 3 && steady < chain.len() {
        let n = chain.len();
        let j = (i + 1) % n;
        let (Some(&p), Some(&q)) = (chain.get(i), chain.get(j)) else {
            break;
        };
        let (sp, sq) = (Seg::new(p.seg), Seg::new(q.seg));
        let (_, t_in) = sp.tangents();
        let (t_out, _) = sq.tangents();
        let (lp, lq) = ((p.seg.b - p.seg.a).length(), (q.seg.b - q.seg.a).length());
        // Each runs back along the other: its far end lies on the other.
        let back = t_in.dot(t_out) <= -NEEDLE_COS;
        let q_on_p = sp.distance(q.seg.b) <= 2.0 * STITCH_EPS;
        let p_on_q = sq.distance(p.seg.a) <= 2.0 * STITCH_EPS;
        // What goes: both pieces (`None`) or one, the length it counts, and whether it is a
        // step back (`back_step`).
        let drop = if !back {
            None
        } else if lp.max(lq) <= NEEDLE && (q_on_p || p_on_q) {
            // The tip reaches as far as its longer side.
            Some((None, lp.max(lq), false))
        } else if lq <= lp && lq <= NEEDLE && q_on_p {
            Some((Some(j), lq, false))
        } else if lp < lq && lp <= NEEDLE && p_on_q {
            Some((Some(i), lp, false))
        } else if q_on_p && back_step(&chain, j) {
            // A step back moves the curve by no more than rounding, whatever its length.
            Some((Some(j), 0.0, true))
        } else {
            None
        };
        match drop {
            Some((which, len, step)) if dropped + len <= NEEDLE => {
                // The piece before a step ends, on its own circle, where the piece after it starts
                // (where the step ended, within `STITCH_EPS`), so the curve keeps its vertex.
                let next = chain.get((j + 1) % n).map_or(q.seg.b, |z| z.seg.a);
                if step && let Some(p) = chain.get_mut(i) {
                    p.seg = ending_at(p.seg, next);
                }
                // The first index left is the piece before them.
                let first = match which {
                    None => {
                        let (lo, hi) = (i.min(j), i.max(j));
                        chain.remove(hi);
                        chain.remove(lo);
                        lo
                    }
                    Some(k) => {
                        chain.remove(k);
                        k
                    }
                };
                dropped += len;
                steady = 0;
                // Check the junction the drop made.
                i = (first + chain.len() - 1) % chain.len().max(1);
            }
            _ => {
                i = j;
                steady += 1;
                dropped = 0.0;
            }
        }
    }
    chain
}

/// Whether piece `k` of `chain`, a closed curve, is a step back: it runs back along the piece
/// before it, ending on it, and the piece after it runs back along it again from a point of it,
/// its quarter points and middle on one of them (all within 2·`STITCH_EPS`; the caller checks
/// the first two). The three run along one path, so without the step the curve covers the same
/// points: the piece before it ends where the step ended, and the piece after it goes on from
/// there. A step goes whatever its length, so it must lie on the path along its whole length,
/// not only at its ends: an arc or line through five points spread evenly along it, each within
/// 2·`STITCH_EPS` of a line or arc of a neighbour, cannot bow away from it between them by more
/// than a small multiple of that (two circles that meet at three points coincide), whereas an
/// arc of another radius between the same ends, its middle off by its sagitta difference, is
/// kept. A needle cut part of the way ([`without_needles`]) leaves such a step.
fn back_step(chain: &[Piece], k: usize) -> bool {
    let n = chain.len();
    if n < 4 {
        return false;
    }
    let (Some(x), Some(y), Some(z)) = (
        chain.get((k + n - 1) % n),
        chain.get(k),
        chain.get((k + 1) % n),
    ) else {
        return false;
    };
    let (sx, sy, sz) = (Seg::new(x.seg), Seg::new(y.seg), Seg::new(z.seg));
    let (_, t_y) = sy.tangents();
    let (t_z, _) = sz.tangents();
    let on_path = |t: f64| {
        let q = sy.at(t);
        sx.distance(q).min(sz.distance(q)) <= 2.0 * STITCH_EPS
    };
    t_y.dot(t_z) <= -NEEDLE_COS
        && sz.distance(y.seg.a) <= 2.0 * STITCH_EPS
        && [0.25, 0.5, 0.75].into_iter().all(on_path)
}

/// `s` ending at `to`, a point on it (or within rounding of it): a line to `to`, or the arc of
/// `s`'s circle from its start to `to`, turning the way `s` turns; a line where `to` lies within
/// rounding before the start.
fn ending_at(s: Segment, to: Vec2) -> Segment {
    let bulge = match Seg::new(s).arc {
        None => 0.0,
        Some((c, _, _, sweep)) => {
            let (u, w) = (s.a - c, to - c);
            let ang = m::atan2(u.cross(w), u.dot(w));
            let wrapped = ang + 2.0 * m::PI * sweep.signum();
            if ang * sweep >= 0.0 {
                m::tan(ang / 4.0)
            } else if wrapped.abs() <= sweep.abs() {
                // Past a half turn on an arc that long.
                m::tan(wrapped / 4.0)
            } else {
                // Within rounding before its start: what is left is that short, a line.
                0.0
            }
        }
    };
    Segment {
        a: s.a,
        b: to,
        bulge,
    }
}

/// Groups closed curves into regions: counter-clockwise curves are outer boundaries,
/// clockwise ones holes of the smallest outer boundary containing them.
pub(crate) fn group(loops: Vec<Polyline>) -> Result<Vec<Region>, GeomError> {
    let (mut outers, mut holes): (Vec<Polyline>, Vec<Polyline>) = (Vec::new(), Vec::new());
    for l in loops {
        if l.signed_area().unwrap_or(0.0) > 0.0 {
            outers.push(l);
        } else {
            holes.push(l);
        }
    }
    let mut assigned: Vec<Vec<Polyline>> = vec![Vec::new(); outers.len()];
    for h in holes {
        let probe = interior_probe(&h);
        let owner = outers
            .iter()
            .enumerate()
            .filter(|(_, o)| o.contains(probe))
            .min_by(|x, y| {
                let ax = x.1.signed_area().unwrap_or(0.0);
                let ay = y.1.signed_area().unwrap_or(0.0);
                ax.total_cmp(&ay)
            })
            .map(|(i, _)| i);
        match owner.and_then(|i| assigned.get_mut(i)) {
            Some(list) => list.push(h),
            None => return Err(GeomError::OffsetFailed { at: probe }),
        }
    }
    outers
        .into_iter()
        .zip(assigned)
        .map(|(o, h)| Region::new(o, h))
        .collect()
}

/// A point on the curve (the middle of its first segment): inside every curve that contains
/// the curve, when curves do not cross.
fn interior_probe(p: &Polyline) -> Vec2 {
    p.segments()
        .next()
        .map_or(Vec2::ZERO, |s| Seg::new(s).at(0.5))
}

impl Region {
    /// The region grown by `delta` mm (shrunk when negative). Shrinking can split a region or
    /// make it vanish (an empty result); growing can merge holes away. The region must be valid
    /// (no crossing boundaries, as [`regions_from_loops`] guarantees); for an invalid one the
    /// result is an error, never a wrong region.
    pub fn offset(&self, delta: f64, limits: OffsetLimits) -> Result<Vec<Region>, GeomError> {
        let mut boundaries = vec![self.outer().clone()];
        boundaries.extend(self.holes().iter().cloned());
        // Every boundary has the region on its left; growing moves them to the right.
        let loops = offset_loops(&boundaries, -delta, limits)?;
        group(loops)
    }
}

/// The regions `set` grown together by `delta` mm (shrunk when negative): every boundary of the
/// set is offset in one go, so the result is the union of the grown regions, merged where they
/// meet. The regions must be valid and must not overlap one another. Results that merely touch
/// (grown regions exactly tangent) stay as the offset gives them, as with [`Region::offset`].
pub fn offset_regions(
    set: &[Region],
    delta: f64,
    limits: OffsetLimits,
) -> Result<Vec<Region>, GeomError> {
    let boundaries: Vec<Polyline> = set
        .iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()).cloned())
        .collect();
    if boundaries.is_empty() {
        return Ok(Vec::new());
    }
    // Every boundary has its region on the left; growing moves them to the right.
    group(offset_loops(&boundaries, -delta, limits)?)
}

/// How close (mm) to their shared vertex two neighbouring segments may meet without crossing.
const NEIGHBOUR_EPS: f64 = 1e-5;

/// Builds regions from closed curves by even-odd nesting: a curve inside an even number of
/// others is an outer boundary, the next level its holes, and so on. Curves that cross or
/// touch (themselves or each other) are an error, with the indices and a meeting point.
pub fn regions_from_loops(loops: &[Polyline]) -> Result<Vec<Region>, GeomError> {
    if loops.iter().any(|l| !l.is_closed()) {
        return Err(GeomError::NotClosed);
    }
    // Every segment with its loop and position.
    let mut segs: Vec<(Seg, usize, usize, usize)> = Vec::new();
    for (li, l) in loops.iter().enumerate() {
        let n = l.vertices().len();
        for (k, s) in l.segments().enumerate() {
            segs.push((Seg::new(s), li, k, n));
        }
    }
    let boxes: Vec<Aabb2> = segs.iter().map(|s| s.0.bbox()).collect();
    let grid = Grid::new(&boxes, POINT_EPS, 0.0);
    for (i, (si, li, ki, ni)) in segs.iter().enumerate() {
        let Some(bi) = boxes.get(i) else { continue };
        for j in grid.query(*bi) {
            let j = j as usize;
            if j <= i {
                continue;
            }
            let Some((sj, lj, kj, _)) = segs.get(j) else {
                continue;
            };
            for (p, _, _) in intersections(si, sj) {
                // Neighbours in one loop share a vertex; meeting only there is fine. Where they
                // are tangent there (a line leaving an arc), the computed meeting point can lie
                // about √ε × size from it, hence the wider tolerance.
                if li == lj {
                    let next = (ki + 1) % ni == *kj && (p - si.b).length() <= NEIGHBOUR_EPS;
                    let prev = (kj + 1) % ni == *ki && (p - si.a).length() <= NEIGHBOUR_EPS;
                    if next || prev {
                        continue;
                    }
                }
                return Err(GeomError::Crossing {
                    first: *li,
                    second: *lj,
                    at: p,
                });
            }
        }
    }
    // Nesting depth and immediate parent of every loop.
    let areas: Vec<f64> = loops
        .iter()
        .map(|l| l.signed_area().unwrap_or(0.0).abs())
        .collect();
    if let Some(i) = areas.iter().position(|a| a.is_nan() || *a <= 0.0) {
        return Err(GeomError::Degenerate { curve: i });
    }
    let mut parent: Vec<Option<usize>> = vec![None; loops.len()];
    let mut depth = vec![0usize; loops.len()];
    for (i, l) in loops.iter().enumerate() {
        let probe = interior_probe(l);
        for (j, o) in loops.iter().enumerate() {
            if i != j && o.contains(probe) {
                if let Some(d) = depth.get_mut(i) {
                    *d += 1;
                }
                let smaller = parent
                    .get(i)
                    .copied()
                    .flatten()
                    .is_none_or(|p| areas.get(j) < areas.get(p));
                if smaller && let Some(slot) = parent.get_mut(i) {
                    *slot = Some(j);
                }
            }
        }
    }
    let mut regions: Vec<(usize, Polyline, Vec<Polyline>)> = Vec::new();
    for (i, l) in loops.iter().enumerate() {
        if depth.get(i).is_some_and(|d| d % 2 == 0) {
            regions.push((i, l.clone(), Vec::new()));
        }
    }
    for (i, l) in loops.iter().enumerate() {
        if depth.get(i).is_some_and(|d| d % 2 == 1)
            && let Some(p) = parent.get(i).copied().flatten()
            && let Some(r) = regions.iter_mut().find(|r| r.0 == p)
        {
            r.2.push(l.clone());
        }
    }
    regions
        .into_iter()
        .map(|(_, o, h)| Region::new(o, h))
        .collect()
}

#[cfg(test)]
mod tests;
