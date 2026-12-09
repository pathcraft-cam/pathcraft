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
//! neighbours of an arc inverted past its centre make (no point inside an inverted arc is the
//! nearest point of the boundary to any point of the offset curve, which drops it there). Where
//! no cut spans a run of inverted arcs and the run is entered or left at a sharp corner, the
//! offset near it is the envelope of the circles about the arcs' ends: the joins meet where
//! those circles cross (`end_circles_cross`, which proves they do), a construction, not a
//! tolerance. Elsewhere the raw offsets stay for the distance test. Where the cuts at both
//! corners of a short segment overlap on it, both are dropped and the distance test judges the
//! pieces. What is left of such an overlap is dropped, within stated bounds, and only where it
//! encloses no area, so the region the curve bounds stays as it is: needles, pieces that run back
//! along their neighbour (within 10°), all lying within 4·STITCH_EPS (4e-6 mm) of where the curve
//! goes on, which moves it by at most twice that; a step back that this bound leaves where a
//! longer needle was cut part of the way (a piece that runs back along the one before it, and the
//! next runs on over it again), whatever its length, as the three run along one path; spurs,
//! runs of at most 64 pieces that leave a point of the curve and come back to it (or onto the
//! piece they left, a fold), whose whole spike reaches no further than 5e-4 mm from where it is
//! rooted (2× under LINEAR_TOL and 20× under the verifier's gouge tolerance) and encloses no area
//! within 1e-8 mm² per mm of its length (a mean width a hundredth of STITCH_EPS); a curve still
//! running back along itself after that, however little, is an error; tips totalling
//! 4·STITCH_EPS at the dead ends of one curve; and an open chain at most twice that long. The curve
//! moves by at most these bounds, and the area it bounds by no more than that width. A closed curve
//! that bounds no area (within 1e-9 mm²) is left out; one that bounds an area is never left out: a
//! piece shorter than a segment can be goes from it, and if it still cannot be built the offset is
//! an error. Regions from loops use the even-odd nesting rule (a loop inside an even number of
//! other loops is an outer boundary).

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

/// Where the circles of radius `|dl|` about the two ends `a` and `b` of an arc inverted past its
/// centre cross, on the side the offset moves to (the left of `a`→`b` for `dl > 0`). No point
/// inside such an arc is the nearest point of the boundary to any point of the offset curve
/// (each lies closer to the rest of the arc, [`inverted`]), so near the arc the curve is the
/// envelope of the neighbours' raw offsets and the circles about the arc's two ends: the join
/// about `a` runs to this crossing, and the join about `b` from it. The circles always cross:
/// the arc is inverted because its radius r is less than the distance d, and its chord is
/// 2r·sin(|θ|/2) ≤ 2r < 2d, and longer than nothing (a segment is at least `MIN_SEGMENT`);
/// two circles of radius d whose centres are 0 < c < 2d apart cross at the two points c/2 along
/// the chord and √(d² − c²/4) off it. Should numbers break that, the offset is an error.
fn end_circles_cross(a: Vec2, b: Vec2, dl: f64) -> Result<Vec2, GeomError> {
    let chord = b - a;
    let c = chord.length();
    let d = dl.abs();
    // √(d − c/2)·√(d + c/2) is √(d² − c²/4) without squaring d, which overflows past 1.3e154.
    let (lo, hi) = (d - 0.5 * c, d + 0.5 * c);
    if !(c > 0.0 && lo > 0.0 && hi.is_finite()) {
        return Err(GeomError::OffsetFailed { at: a });
    }
    let side = chord.perp() * (dl.signum() / c);
    let x = a + chord * 0.5 + side * (lo.sqrt() * hi.sqrt());
    if !(x.x.is_finite() && x.y.is_finite()) {
        return Err(GeomError::OffsetFailed { at: a });
    }
    Ok(x)
}

/// Whether `x`, the crossing of an inverted arc's end circles, is no closer than `d` to the
/// segment `s` of the run or a neighbour, within rounding (which grows with an arc's radius:
/// the distance to an arc is its radius taken from the distance to its centre).
fn on_offset(s: &Seg, x: Vec2, d: f64) -> bool {
    let tol = ROUNDING + 1e-15 * s.arc.map_or(0.0, |(_, r, ..)| r);
    s.distance(x) >= d - tol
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
    // Arcs inverted past their centre, by the radius of their raw offset: also those whose
    // placeholder would be shorter than `POINT_EPS` (no raw offset at all), whose centre is not
    // on the offset unless their radius is the distance.
    let inv: Vec<bool> = segs
        .iter()
        .map(|s| {
            !plain
                && s.arc
                    .is_some_and(|(_, r, _, sweep)| r - dl * sweep.signum() < -POINT_EPS)
        })
        .collect();
    let is_inv = |k: usize| inv.get(k).copied().unwrap_or(false);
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
    // An inverted arc no cut spans: where the circles of the offset distance about its two
    // ends cross ([`end_circles_cross`]), on the side the offset moves to.
    // The boundary turns away from the offset at the corner after segment `k`, by more than
    // √(2·STITCH_EPS/d): the circle about the corner and the next raw offset part by more than
    // `STITCH_EPS` there (by about d·θ²/2 at a turn θ). At a smaller turn the two cannot be told
    // apart, and the raw offsets are kept for the distance test.
    let sharp = (2.0 * STITCH_EPS / dl.abs()).sqrt();
    let corner = |k: usize| -> bool {
        let (Some(si), Some(sj)) = (segs.get(k), segs.get((k + 1) % n)) else {
            return false;
        };
        let (_, t_in) = si.tangents();
        let (t_out, _) = sj.tangents();
        let turn = m::atan2(t_in.cross(t_out), t_in.dot(t_out));
        turn.abs() > sharp && turn_sign(si, sj, t_in, t_out, dl).0 * dl < 0.0
    };
    // A run of inverted arcs no cut spans is taken whole: where it is entered or left at such a
    // corner and the crossings of its arcs' end circles lie on the offset (no closer than the
    // distance to the run and its neighbours), every arc of it is replaced by its crossing;
    // elsewhere every arc keeps its raw offset for the distance test.
    let mut crossing: Vec<Option<Vec2>> = vec![None; n];
    if inv.iter().any(|&b| !b) {
        for first in 0..n {
            let prev = (first + n - 1) % n;
            if !is_inv(first) || is_inv(prev) {
                continue;
            }
            let mut last = first;
            while is_inv((last + 1) % n) {
                last = (last + 1) % n;
            }
            let len = (last + n - first) % n + 1;
            let spanned = (0..len).any(|k| cut_at(after((first + k + n - 1) % n)).is_some());
            if spanned || !(corner(prev) || corner(last)) {
                continue;
            }
            // The crossings, each checked against the run and its two neighbours: one closer
            // than the distance to any of them is not on the offset, and the run keeps its raw
            // offsets for the distance test.
            let mut xs = Vec::with_capacity(len);
            for k in 0..len {
                if let Some(s) = segs.get((first + k) % n) {
                    xs.push(end_circles_cross(s.a, s.b, dl)?);
                }
            }
            let near = |x: Vec2| {
                (0..len + 2).all(|k| {
                    segs.get((prev + k) % n)
                        .is_none_or(|s| on_offset(s, x, dl.abs()))
                })
            };
            if xs.iter().all(|&x| near(x)) {
                for (k, x) in xs.into_iter().enumerate() {
                    if let Some(c) = crossing.get_mut((first + k) % n) {
                        *c = Some(x);
                    }
                }
            }
        }
    }
    // Start and end of each raw segment; a collapsed arc is a point at its centre, and an
    // inverted arc no cut spans is the crossing of its end circles.
    let ends = |i: usize| -> Option<(Vec2, Vec2)> {
        if let Some(Some(x)) = crossing.get(i) {
            return Some((*x, *x));
        }
        let s = segs.get(i)?;
        match offs.get(i)? {
            Some(o) => Some((o.a, o.b)),
            None => s.arc.map(|(c, ..)| (c, c)),
        }
    };
    for i in 0..n {
        if let Some(Some(o)) = offs.get(i) {
            // Kept between the cuts of its corners: `i` before it, `i + 1` after it. An arc
            // inverted past its centre (`inverted`) is never kept: where its neighbours' cut
            // across it exists, that cut ends them; where none does (at a sharp corner, where
            // the cut does not apply, or in a run of inverted arcs), the joins about its two
            // ends meet at the crossing of their circles instead.
            let lo = cut_at(i).map_or(0.0, |c| c.on_next);
            let hi = cut_at(after(i)).map_or(1.0, |c| c.on_prev);
            if !is_inv(i) {
                push(out, *o, (lo, hi), limit)?;
            } else if cut_at(after((i + n - 1) % n)).is_none()
                && !matches!(crossing.get(i), Some(Some(_)))
            {
                push(out, *o, (0.0, 1.0), limit)?;
            }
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
        // A join to or from the crossing of an inverted arc's end circles lies on the circle
        // about `v` whatever the turn: both its ends are at the distance from `v`.
        let on_circle =
            matches!(crossing.get(i), Some(Some(_))) || matches!(crossing.get(j), Some(Some(_)));
        let gap = turn * dl < 0.0 || on_circle;
        let join = if gap {
            let (pe, ps) = (e - v, s2 - v);
            // At a cusp the join is a half turn the way the boundary turns.
            let ang = if cusp && !on_circle {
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
        let mut chain = without_needles(without_spurs(chain));
        // An arc that ends short of where the next piece starts (stitching joins ends within
        // `STITCH_EPS`, and a bridge left out of the curve leaves such a gap) runs to that start
        // on its own circle: with its bulge kept on the changed chord its radius would change by
        // about r·gap/chord, which on a short arc is far past rounding, and offsetting the curve
        // again by its radius would take it for an arc inverted past its centre. Only where its
        // radius would change by more than `STITCH_EPS`, the tolerance the ends are joined within:
        // below that the arc keeps its bulge, so that an arc of an exact sweep (a quarter circle at
        // a corner whose next piece starts 1e-7 mm on along its tangent) keeps it and is not
        // stretched past it.
        let n = chain.len();
        let starts: Vec<Vec2> = chain.iter().map(|p| p.seg.a).collect();
        for (k, p) in chain.iter_mut().enumerate() {
            if let Some(&next) = starts.get((k + 1) % n)
                && p.seg.bulge != 0.0
                && (p.seg.b - next).length() > MIN_SEGMENT
                && let Some(own) = p.seg.arc()
                && let Some(kept) = (Segment { b: next, ..p.seg }).arc()
                && (kept.radius - own.radius).abs() > STITCH_EPS
            {
                p.seg = ending_at(p.seg, next);
            }
        }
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
        // A curve of the offset that still runs back along itself somewhere (a spike the
        // bounds do not let go) is not a region boundary: an error, never a curve left as it is.
        // A loop that bounds nothing is left out above, spikes and all.
        if let Some(at) = spike_tip(&chain) {
            return Err(GeomError::OffsetFailed { at });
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

/// How far (mm) from where it is rooted a spike [`without_spurs`] drops may reach: the most it
/// moves the curve, 2× under `LINEAR_TOL` and 20× under the verifier's gouge tolerance.
const SPUR: f64 = 5e-4;

/// How close (mm) to the piece before it a fold [`without_spurs`] drops must come back: that piece
/// is cut there, which moves it by no more than this.
const FOLD_EPS: f64 = 1e-8;

/// The most pieces a spur [`without_spurs`] drops may have, so finding them stays linear.
const SPUR_PIECES: usize = 64;

/// The most area (mm²) per mm of its length a spur [`without_spurs`] drops may enclose: a mean
/// width of 1e-8 mm. That is a hundredth of `STITCH_EPS`, the tolerance the curve's ends are
/// joined within, and far below any cell of the stock or step of a path, so dropping such a spur
/// moves no boundary measurably; tighter (ROUNDING per mm), spurs of a few 1e-4 mm whose sides
/// part by rounding (2.4e-13 mm² over 2.3e-4 mm) were kept, and the curve crossed itself.
const SPUR_WIDTH: f64 = 1e-8;

/// `chain`, a closed curve, without its spurs: runs of pieces, taken as the curve will have them
/// (each from its start to the next one's), that leave a point of the curve and come back to it
/// (within `STITCH_EPS`) or onto the piece before them (within [`FOLD_EPS`], a fold: the curve
/// runs on, turns back over itself and turns forward again; that piece then ends where the run
/// came back), reaching no further than [`SPUR`] from it, enclosing no area (within
/// [`SPUR_WIDTH`] per mm of their length) and made of at most [`SPUR_PIECES`] pieces. A valid
/// offset has none; a spur is what is left of overlaps the distance test could not see, as with
/// needles ([`without_needles`]), split into pieces that turn back more than once. A spur encloses
/// no area, so dropping it leaves the region the curve bounds as it is. A run goes only if the
/// whole spike it belongs to reaches no further than `SPUR` from where it is rooted
/// ([`spike_reach`]), so the curve moves by at most `SPUR`, and a long spike is not worn away run
/// by run: it stays, is found when the curve is built ([`spike_tip`]) and is an error. From each
/// piece the longest run is taken; each round drops pieces or moves on. A run whose parts enclose
/// areas that cancel (a figure of eight) counts as enclosing none; stitching does not build such
/// runs.
fn without_spurs(mut chain: Vec<Piece>) -> Vec<Piece> {
    let mut i = 0;
    let mut steady = 0;
    while chain.len() >= 4 && steady < chain.len() {
        let n = chain.len();
        let Some(start) = chain.get(i).map(|p| p.seg.a) else {
            break;
        };
        // The piece before the run, as the curve has it (ending at `start`): a fold comes back
        // to a point inside it.
        let host = chain.get((i + n - 1) % n).map(|h| {
            Seg::new(Segment {
                a: h.seg.a,
                b: start,
                bulge: h.seg.bulge,
            })
        });
        let reach = n.saturating_sub(3).min(SPUR_PIECES);
        let mut found = None;
        let (mut area, mut length) = (0.0, 0.0);
        // A run from `i` of `k + 1` pieces, leaving at least three.
        for k in 0..reach {
            let (Some(p), Some(next)) = (chain.get((i + k) % n), chain.get((i + k + 1) % n)) else {
                break;
            };
            let (a, b) = (p.seg.a, next.seg.a);
            if (b - start).length() > SPUR {
                break;
            }
            let rel = Segment {
                a: a - start,
                b: b - start,
                bulge: p.seg.bulge,
            };
            area += rel.area_term();
            length += (b - a).length();
            if k >= 1
                && rel.b.length() <= STITCH_EPS
                && area.abs() <= SPUR_WIDTH * length
                && spike_reach(&chain, i, k + 1, start) <= SPUR
            {
                found = Some((k + 1, None));
            } else if k >= 1
                && let Some(h) = host.filter(|h| h.distance(b) <= FOLD_EPS)
                && let Some(t) = h.param(b).filter(|&t| t > 0.0 && t < 1.0)
            {
                // A fold: the run comes back to `b` on the piece before it, which then ends at
                // `b`; the stretch of it past `b` and the run go.
                let tail = h.sub(t, 1.0, b - start, Vec2::ZERO);
                let (fa, fl) = (area + tail.area_term(), length + (start - b).length());
                if fa.abs() <= SPUR_WIDTH * fl {
                    found = Some((k + 1, Some(h.sub(0.0, t, h.a, b).bulge)));
                }
            }
        }
        // A stub: one piece that the next one runs back over from its tip (or that runs back
        // over the one before it), lying along it, within 2·`STITCH_EPS` at its quarters and
        // middle, the whole spike within `SPUR` of its tip. It goes, and the long piece beside it
        // runs from where it started (or to where it ended) on its own circle: the curve covers
        // the stub's points already, so it moves by no more than the spike's reach.
        if found.is_none()
            && let Some(cut) = stub(&chain, i)
        {
            let j = (i + 1) % n;
            match cut {
                Stub::First(from) => {
                    if let Some(x) = chain.get_mut(j) {
                        x.seg = starting_at(x.seg, from);
                    }
                    chain.remove(i);
                }
                Stub::Second(to) => {
                    if let Some(x) = chain.get_mut(i) {
                        x.seg = ending_at(x.seg, to);
                    }
                    chain.remove(j);
                }
            }
            i = i.min(chain.len().saturating_sub(1));
            steady = 0;
            continue;
        }
        match found {
            Some((count, cut)) => {
                for _ in 0..count {
                    let at = if i < chain.len() { i } else { 0 };
                    chain.remove(at);
                }
                // The piece before the run, cut where a fold comes back to it: it stood at
                // `i − 1` (the last piece for `i = 0`), less the pieces removed before it where
                // the run wrapped round to the start.
                if let Some(bulge) = cut {
                    let h = if i == 0 {
                        (n - 1).saturating_sub(count)
                    } else {
                        (i - 1).saturating_sub((i + count).saturating_sub(n))
                    };
                    if let Some(p) = chain.get_mut(h) {
                        p.seg.bulge = bulge;
                    }
                }
                i = i.min(chain.len().saturating_sub(1));
                steady = 0;
            }
            None => {
                i = (i + 1) % n;
                steady += 1;
            }
        }
    }
    chain
}

/// Which piece of a stub ([`stub`]) goes, and where the long one beside it then starts or ends.
#[derive(Debug, Clone, Copy)]
enum Stub {
    /// Piece `i` goes; piece `i + 1` starts at this point.
    First(Vec2),
    /// Piece `i + 1` goes; piece `i` ends at this point.
    Second(Vec2),
}

/// Whether pieces `i` and `i + 1` of `chain`, taken as the curve will have them, meet at the tip
/// of a stub: nearly opposite (within 10°), the shorter at most [`SPUR`] long and lying on the
/// longer at its far end, quarters and middle (within 2·`STITCH_EPS`), and the whole spike out
/// from the tip ([`spike_reach`]) within `SPUR`.
fn stub(chain: &[Piece], i: usize) -> Option<Stub> {
    let n = chain.len();
    if n < 4 {
        return None;
    }
    let eff = |k: usize| -> Option<Segment> {
        let (p, q) = (chain.get(k % n)?, chain.get((k + 1) % n)?);
        Some(Segment {
            a: p.seg.a,
            b: q.seg.a,
            bulge: p.seg.bulge,
        })
    };
    let (p, q) = (eff(i)?, eff(i + 1)?);
    let (lp, lq) = ((p.b - p.a).length(), (q.b - q.a).length());
    if lp == 0.0 || lq == 0.0 || lp.min(lq) > SPUR {
        return None;
    }
    let (sp, sq) = (Seg::new(p), Seg::new(q));
    let (_, t_in) = sp.tangents();
    let (t_out, _) = sq.tangents();
    if t_in.dot(t_out) > -NEEDLE_COS {
        return None;
    }
    let along = |stub: &Seg, other: &Seg, far: Vec2| {
        other.distance(far) <= 2.0 * STITCH_EPS
            && [0.25, 0.5, 0.75]
                .into_iter()
                .all(|t| other.distance(stub.at(t)) <= 2.0 * STITCH_EPS)
    };
    let cut = if lp <= lq && along(&sp, &sq, p.a) {
        Stub::First(p.a)
    } else if lq < lp && along(&sq, &sp, q.b) {
        Stub::Second(q.b)
    } else {
        return None;
    };
    (spike_reach(chain, (i + 1) % n, 0, q.a) <= SPUR).then_some(cut)
}

/// How far from where it is rooted the spike a run of `count` pieces from `i` (leaving `start`
/// and coming back to it) belongs to reaches: the run itself, and the pieces on both sides of
/// it that run along each other (the far end of one lying on the other, within 2·`STITCH_EPS`),
/// walked out from `start` for at most `n` steps. A long spike is so never dropped a run at a
/// time: what is left of it once the runs within reach went would be found as a spike
/// ([`spike_tip`]).
fn spike_reach(chain: &[Piece], i: usize, count: usize, start: Vec2) -> f64 {
    let n = chain.len();
    let eff = |k: usize| -> Option<Segment> {
        let (p, q) = (chain.get(k % n)?, chain.get((k + 1) % n)?);
        Some(Segment {
            a: p.seg.a,
            b: q.seg.a,
            bulge: p.seg.bulge,
        })
    };
    // The run's own points, about `start`.
    let mut run = 0.0f64;
    for k in 0..count {
        if let Some(p) = chain.get((i + k) % n) {
            run = run.max((p.seg.a - start).length());
        }
    }
    // The sides beside the run, out from `start` while they run along each other: the run
    // reaches that much further from where they part.
    let (mut back, mut on) = ((i + n - 1) % n, i + count);
    let mut root = start;
    for _ in 0..n {
        let (Some(x), Some(y)) = (eff(back), eff(on)) else {
            break;
        };
        let (sx, sy) = (Seg::new(x), Seg::new(y));
        let x_on = sy.distance(x.a) <= 2.0 * STITCH_EPS;
        let y_on = sx.distance(y.b) <= 2.0 * STITCH_EPS;
        match (x_on, y_on) {
            (true, true) => {
                root = if (x.a - start).length() < (y.b - start).length() {
                    x.a
                } else {
                    y.b
                };
                back = (back + n - 1) % n;
                on += 1;
            }
            (true, false) => {
                root = x.a;
                back = (back + n - 1) % n;
            }
            (false, true) => {
                root = y.b;
                on += 1;
            }
            (false, false) => break,
        }
        if (root - start).length() > SPUR {
            break;
        }
    }
    run + (root - start).length()
}

/// Where `chain`, a closed curve, still runs back along itself once needles and spurs are
/// dropped: a tip where a piece turns back on its neighbour as a needle does
/// ([`without_needles`]: nearly opposite, within 10°, the far end of the shorter lying on the
/// longer). Whatever is left there (a spike longer than [`SPUR`], or a shorter one that
/// encloses more than [`SPUR_WIDTH`] per mm) makes the curve no region boundary, so the offset
/// is an error at that point, never a curve that crosses itself. Pieces are taken as the curve
/// will have them.
fn spike_tip(chain: &[Piece]) -> Option<Vec2> {
    let n = chain.len();
    if n < 4 {
        return None;
    }
    // Piece `k` as the curve has it: from its start to the next one's.
    let eff = |k: usize| -> Option<Segment> {
        let (p, q) = (chain.get(k % n)?, chain.get((k + 1) % n)?);
        Some(Segment {
            a: p.seg.a,
            b: q.seg.a,
            bulge: p.seg.bulge,
        })
    };
    (0..n).find_map(|i| {
        let (p, q) = (eff(i)?, eff(i + 1)?);
        let (lp, lq) = ((p.b - p.a).length(), (q.b - q.a).length());
        if lp == 0.0 || lq == 0.0 {
            return None;
        }
        let (sp, sq) = (Seg::new(p), Seg::new(q));
        let (_, t_in) = sp.tangents();
        let (t_out, _) = sq.tangents();
        let tip = t_in.dot(t_out) <= -NEEDLE_COS
            && ((lq <= lp && sp.distance(q.b) <= 2.0 * STITCH_EPS)
                || (lp <= lq && sq.distance(p.a) <= 2.0 * STITCH_EPS));
        // Any tip left is an error, whatever its reach: the curve runs back along itself and
        // is no region boundary (one inside `SPUR` that `without_spurs` did not drop, because
        // it encloses more than `SPUR_WIDTH` allows, crosses itself as surely as a long one).
        tip.then_some(q.a)
    })
}

/// The cosine of the largest angle (10°) between a needle and the reverse of its neighbour.
const NEEDLE_COS: f64 = 0.984_807_753_012_208;

/// `chain`, a closed curve, without the needles that rounding leaves: a piece no longer than
/// [`NEEDLE`] that runs back along its neighbour (the two nearly opposite, within 10°, and the
/// piece's far end within 2·`STITCH_EPS` of the neighbour), both of them when both are that short
/// (the two sides of the needle's tip). A valid offset turns back only at a cusp, between two
/// long pieces; a short piece that runs back is the residue of an overlap the distance test could
/// not see (it falls short of the distance by far less than any rounding tolerance: at an arc
/// inverted past its centre, by about |r₂|·r·Δ²/(2d)), and offsetting such a curve again could
/// not close it. Everything dropped one after another at a junction lies within `NEEDLE` of the
/// point the curve goes on from when the first one goes, so an acute corner made of short pieces
/// is never worn away; as the junction moves along, the curve moves by at most 2·`NEEDLE` (a tip
/// of a 0.57° wedge of 3.9e-6 mm pieces moves 7.8e-6 mm).
/// A step back ([`back_step`]), which a needle cut part of the way leaves, goes whatever its
/// length: the curve covers the same points without it.
fn without_needles(mut chain: Vec<Piece>) -> Vec<Piece> {
    let mut i = 0;
    let mut steady = 0;
    // Where the curve goes on past the needles dropped at the junction being checked, since the
    // scan last moved on: every point dropped lies within `NEEDLE` of it.
    let mut anchor: Option<Vec2> = None;
    // Every step either drops a piece or moves on; `steady` counts the junctions checked since
    // the last drop, so this ends once a full round drops nothing.
    while chain.len() >= 3 && steady < chain.len() {
        let n = chain.len();
        let j = (i + 1) % n;
        let (Some(p), Some(q), Some(r)) = (chain.get(i), chain.get(j), chain.get((j + 1) % n))
        else {
            break;
        };
        // The two pieces as the curve will have them: each from its start to the next one's
        // start (where a drop or a bridge left a gap, that is where the curve goes).
        let (p, q) = (
            Segment {
                a: p.seg.a,
                b: q.seg.a,
                bulge: p.seg.bulge,
            },
            Segment {
                a: q.seg.a,
                b: r.seg.a,
                bulge: q.seg.bulge,
            },
        );
        let (lp, lq) = ((p.b - p.a).length(), (q.b - q.a).length());
        if lp == 0.0 || lq == 0.0 {
            i = j;
            steady += 1;
            anchor = None;
            continue;
        }
        let (sp, sq) = (Seg::new(p), Seg::new(q));
        let (_, t_in) = sp.tangents();
        let (t_out, _) = sq.tangents();
        // Each runs back along the other: its far end lies on the other.
        let back = t_in.dot(t_out) <= -NEEDLE_COS;
        let q_on_p = sp.distance(q.b) <= 2.0 * STITCH_EPS;
        let p_on_q = sq.distance(p.a) <= 2.0 * STITCH_EPS;
        // What goes (both pieces, `None`, or one), the point the curve goes on from (the tip's
        // base, the end a short piece runs back to, or the start of a short piece the next one
        // runs back over), and whether it is a step back (`back_step`), which moves the curve by
        // no more than rounding, whatever its length, and is not held to `NEEDLE`.
        let drop = if !back {
            None
        } else if lp.max(lq) <= NEEDLE && (q_on_p || p_on_q) {
            Some((None, p.a, [p.a, p.b, q.a, q.b], false))
        } else if lq <= lp && lq <= NEEDLE && q_on_p {
            Some((Some(j), q.b, [q.a, q.b, q.a, q.b], false))
        } else if lp < lq && lp <= NEEDLE && p_on_q {
            Some((Some(i), p.a, [p.a, p.b, p.a, p.b], false))
        } else if q_on_p && back_step(&chain, j) {
            Some((Some(j), q.b, [q.b; 4], true))
        } else {
            None
        };
        let within = |base: Vec2, pts: &[Vec2; 4]| {
            let at = anchor.unwrap_or(base);
            pts.iter().all(|x| (*x - at).length() <= NEEDLE)
        };
        match drop {
            Some((which, base, pts, step)) if step || within(base, &pts) => {
                // The piece before a step ends, on its own circle, where the piece after it starts
                // (where the step ended, within `STITCH_EPS`), so the curve keeps its vertex.
                if step && let Some(p) = chain.get_mut(i) {
                    p.seg = ending_at(p.seg, q.b);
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
                if !step {
                    anchor = Some(anchor.unwrap_or(base));
                }
                steady = 0;
                // Check the junction the drop made.
                i = (first + chain.len() - 1) % chain.len().max(1);
            }
            _ => {
                i = j;
                steady += 1;
                anchor = None;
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

/// `s` starting at `from`, a point on it (or within rounding of it), on its own circle
/// ([`ending_at`] run the other way).
fn starting_at(s: Segment, from: Vec2) -> Segment {
    let back = ending_at(
        Segment {
            a: s.b,
            b: s.a,
            bulge: -s.bulge,
        },
        from,
    );
    Segment {
        a: from,
        b: s.b,
        bulge: -back.bulge,
    }
}

/// `s` ending at `to`, a point on it (or within rounding of it): a line to `to`, or the arc of
/// `s`'s circle from its start to `to`, turning the way `s` turns (also where `to` lies within
/// rounding past its end); a line where `to` lies within rounding before the start.
fn ending_at(s: Segment, to: Vec2) -> Segment {
    let bulge = match Seg::new(s).arc {
        None => 0.0,
        Some((c, _, _, sweep)) => {
            let (u, w) = (s.a - c, to - c);
            // The angle to `to` is taken a whole turn either way as needed to lie nearest the
            // arc's own sweep: past a half turn on an arc that long, or just past the end of a
            // half circle, where the angle itself flips sign.
            let ang = m::atan2(u.cross(w), u.dot(w));
            let turn = 2.0 * m::PI;
            let near = [ang - turn, ang, ang + turn]
                .into_iter()
                .min_by(|x, y| (x - sweep).abs().total_cmp(&(y - sweep).abs()))
                .unwrap_or(ang);
            if near * sweep > 0.0 {
                m::tan(near / 4.0)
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

/// A place where two closed curves (or one with itself, when `first == second`) cross or touch:
/// their positions in the list given, `first <= second`, and the point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopCrossing {
    pub first: usize,
    pub second: usize,
    pub at: Vec2,
}

/// The places where closed curves cross or touch, as [`loop_crossings`] finds them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LoopCrossings {
    /// The first places, ordered by the curves and then by the point (x, then y); at most the
    /// limit asked for.
    pub list: Vec<LoopCrossing>,
    /// How many places there are in all.
    pub total: usize,
    /// Whether the search stopped at [`MAX_CROSSINGS`] meetings of segments, so that `total`
    /// is a lower bound.
    pub more: bool,
}

/// The most meetings of two segments [`loop_crossings`] collects before it stops counting.
pub const MAX_CROSSINGS: usize = 10_000;

/// Meetings of one pair of curves closer than this (mm) are one place: the same point found by
/// two neighbouring segments, each to its own rounding.
const SAME_PLACE: f64 = 1e-6;

/// Calls `found` with every meeting of two segments of the closed curves `loops` that is not
/// the shared vertex of two neighbours in one curve, until it returns `false`.
fn scan_crossings(loops: &[Polyline], mut found: impl FnMut(LoopCrossing) -> bool) {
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
                let crossing = LoopCrossing {
                    first: *li,
                    second: *lj,
                    at: p,
                };
                if !found(crossing) {
                    return;
                }
            }
        }
    }
}

/// Every place where the closed curves `loops` cross or touch (themselves or each other), the
/// first `limit` of them listed: what [`regions_from_loops`] refuses, in full, so that a caller
/// can show all of it at once. A place two neighbouring segments both find counts once. An
/// open curve is an error.
pub fn loop_crossings(loops: &[Polyline], limit: usize) -> Result<LoopCrossings, GeomError> {
    if loops.iter().any(|l| !l.is_closed()) {
        return Err(GeomError::NotClosed);
    }
    let mut raw: Vec<LoopCrossing> = Vec::new();
    let mut more = false;
    scan_crossings(loops, |c| {
        if raw.len() >= MAX_CROSSINGS {
            more = true;
            return false;
        }
        raw.push(c);
        true
    });
    raw.sort_by(|a, b| {
        (a.first, a.second)
            .cmp(&(b.first, b.second))
            .then(a.at.x.total_cmp(&b.at.x))
            .then(a.at.y.total_cmp(&b.at.y))
    });
    let mut places: Vec<LoopCrossing> = Vec::new();
    for c in raw {
        // Sorted by x within a pair of curves: only the places kept last can be the same one.
        let same = places
            .iter()
            .rev()
            .take_while(|k| {
                (k.first, k.second) == (c.first, c.second) && c.at.x - k.at.x <= SAME_PLACE
            })
            .any(|k| (k.at - c.at).length() <= SAME_PLACE);
        if !same {
            places.push(c);
        }
    }
    let total = places.len();
    places.truncate(limit);
    Ok(LoopCrossings {
        list: places,
        total,
        more,
    })
}

/// Builds regions from closed curves by even-odd nesting: a curve inside an even number of
/// others is an outer boundary, the next level its holes, and so on. Curves that cross or
/// touch (themselves or each other) are an error, with the indices and a meeting point
/// ([`loop_crossings`] lists every such place).
pub fn regions_from_loops(loops: &[Polyline]) -> Result<Vec<Region>, GeomError> {
    if loops.iter().any(|l| !l.is_closed()) {
        return Err(GeomError::NotClosed);
    }
    let mut first = None;
    scan_crossings(loops, |c| {
        first = Some(c);
        false
    });
    if let Some(c) = first {
        return Err(GeomError::Crossing {
            first: c.first,
            second: c.second,
            at: c.at,
        });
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
