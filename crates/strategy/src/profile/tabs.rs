//! Profile tabs: where they sit on a tool-centre loop, and what each one keeps.
//!
//! Source: no published algorithm; elementary geometry of the disc and the placement rule of
//! architecture §3 ("Tabs and tab placement", D47). A tab is a span of the loop that stays
//! uncut below the tab top. What it leaves is the slot over the span less the discs the tool
//! cuts at the ends of the stretches beside it. It holds a part only where the slot has a wall
//! on both sides: where the loop turns more tightly than the tool is round, the wall on the
//! inside of the turn shrinks to a point (the tool turning about a corner of the part) or is
//! cut away from both sides (a sharp corner of the loop), and a tab there keeps nothing of it.
//!
//! Barriers ([`barriers`]). A *turn* is an arc of the loop, or a corner between two of its
//! pieces (corners closer together than [`CLUSTER`] count as one). A turn of angle θ and radius
//! R (0 for a corner) below twice the tool radius r takes wall on its inside: the arc's own
//! length less the wall's, R·θ − max(R − r, 0)·θ, and, when R is below r, the stretch on
//! either side of it where the tool on the far side of the turn cuts the wall away
//! (max(r − R, 0)·tan(θ/2) between straight legs; found on the loop as it is). When that is
//! more than [`MIN_HELD`] of the tab width the turn is a barrier, together with those
//! stretches beside it. Slighter turns (the corners of a
//! polygon that stands for a curve) are no barriers; the measure judges what a tab over them
//! keeps.
//!
//! Placement ([`place`]). The loop is divided into *seats*: the stretches that run along one
//! region's wall without a barrier. On a loop around one region these are the loop less its
//! barriers; on a loop that goes around several regions (they are closer together than the
//! tool) a point of the loop belongs to the region whose outline is nearest, a region's *runs*
//! are its points in loop order, and its seats are its runs less the barriers and less the
//! places where the tool does not touch its outline (the loop crossing the mouth of a gap). Tab
//! k of a region is centred at (k + ½)·Lᵢ/n along its runs (Lᵢ their length; on a loop of its
//! own, the loop). A tab whose span does not lie within one seat moves along the runs to the
//! nearest place where it does (backwards on ties), not before the end of the tab placed before
//! it and not so far on that the tabs after it lose their room. A tab is never divided between
//! two runs. A loop of one region
//! without any seat wide enough keeps its tabs at the rule's places, for the measure to judge.
//!
//! Measure ([`held`]). The width a tab keeps at a distance to the side of the loop is the
//! length of the curve at that distance (beside a line the line moved sideways, beside an arc
//! the concentric arc) that no tool position of the levels below the tab top reaches. Near the
//! wall of the cut, [`probe`] inside the slot (on the wall itself the end discs only touch),
//! it is the wall the tab holds. Whether the tab also joins the part to the stock is not a
//! matter of the tab alone: `land` looks at the material as a whole.
//!
//! Triangular tabs (D149, [`Flanks`]). A triangular tab's section along the loop is a triangle
//! on its span, from the bottom at both ends to the tab top at the middle. Below the tab top
//! each level is one round of the loop, from the first tab's end (so an entry ramps along the
//! level stretch after it, as on a rectangular tab's stretch): the tip runs at the level,
//! and where a flank lies above it, climbs the flank at feed to the tab top at the tab's middle
//! and descends the other, along the exact loop (an arc of it a helix), the height linear in the
//! length cut. So a flank's slope is the tab height over the length of half the tab as cut,
//! which the operation checks against the tool's ramp limit. Placement and the measure are
//! those of a rectangular tab on the same span: at the bottom the triangle is as wide as the
//! span, and the measure judges the wall a tab keeps there.

use crate::Bend;
use crate::track::Bend2;
use crate::track::LINEARIZE_TOL;
use crate::track::Traced;
use crate::track::Track;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Tabs;

/// How far (mm) inside the slot, from the wall of the cut, the held width is measured, for
/// tools of 6 mm and more; for smaller ones [`probe`] scales it.
pub(super) const PROBE: f64 = 0.05;
/// A tab holds when it keeps at least this share of its width as wall. On a straight wall a tab
/// keeps its width less 2·√(2·r·[`PROBE`]) at its ends (4 mm with a 6 mm tool: 2.9 mm); under a
/// quarter, the end discs have taken nearly all of it.
pub(super) const MIN_HELD: f64 = 0.25;
/// Most tabs on one loop.
pub(super) const MAX_TABS: u32 = 10_000;
/// Most distance tests when a loop is divided between regions, and when one tab is measured at
/// one distance from the loop.
pub(super) const MAX_WORK: usize = 200_000_000;

/// Lengths closer than this (mm) are equal.
const EPS: f64 = 1e-9;
const TAU: f64 = 2.0 * m::PI;
/// Corners of the loop within this length (mm) of it are one turn: an arc too small to be cut
/// as one (`track::ARC_MIN_RADIUS`) is a row of them.
const CLUSTER: f64 = 0.1;
/// A turn counts up to this angle (rad): beyond it the wall it takes beside it has no end.
const MAX_TURN: f64 = 2.9;
/// The tool touches an outline when its centre is within the offset plus this (mm): the loop's
/// and the outline's linearisations.
const TOUCH_TOL: f64 = 2.0 * LINEARIZE_TOL + 1e-6;
/// A shared loop is sampled at least this often along its length.
const SHARE_SAMPLES: f64 = 4096.0;
/// Bisection steps to the place where a shared loop passes from one region to the next.
const BISECTIONS: usize = 40;
/// Samples along a tab when it is measured.
const HOLD_SAMPLES: f64 = 1024.0;
/// Finest sampling step (mm) along a tab.
const HOLD_STEP: f64 = 0.002;

/// How far (mm) inside the slot the wall a tab holds is measured with a tool of radius
/// `radius`: [`PROBE`] for 3 mm and more, in proportion below, so that the end discs take the
/// same share of the tool radius from every tab.
pub(super) fn probe(radius: f64) -> f64 {
    PROBE.min(radius / 60.0)
}

/// The least bridge (mm) from the part to the stock a tab should keep with a tool of diameter
/// `d`.
pub(super) fn min_bridge(d: f64) -> f64 {
    (d / 12.0).min(0.5)
}

/// Why a loop's tabs could not be placed or measured.
#[derive(Debug)]
pub(super) enum TabError {
    Cancelled,
    /// The loop is too long to divide between its regions, or to measure its tabs.
    TooLarge,
    /// More than [`MAX_TABS`] tabs.
    TooMany,
    /// The tabs of region `owner` are together wider than its `length` mm of the loop.
    NoRoom {
        owner: usize,
        length: f64,
    },
    /// Region `owner` has no seat left for one of its tabs; its longest is `longest` mm.
    NoSeat {
        owner: usize,
        longest: f64,
    },
}

/// A tab: the span `s0..s1` along the linearised loop from its start (`s1` may lie beyond the
/// loop's length), and the region it holds (a position among the loop's owners).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Span {
    pub s0: f64,
    pub s1: f64,
    pub owner: usize,
}

/// The tabs of one loop: the spans left uncut in loop order (tabs that meet are one span),
/// every tab on its own, and the owners that have none of the loop.
#[derive(Debug, Default)]
pub(super) struct Placed {
    pub spans: Vec<Span>,
    pub tabs: Vec<Span>,
    pub absent: Vec<usize>,
}

/// Shortest distance from `p` to the segment `a b`.
pub(super) fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// Shortest distance from `p` to `edges` (infinite when there are none).
fn distance(p: Vec2, edges: &[(Vec2, Vec2)]) -> f64 {
    edges
        .iter()
        .map(|&(a, b)| segment_distance(p, a, b))
        .fold(f64::INFINITY, f64::min)
}

/// A turn of the loop: from `a` to `b` along it (`b` may lie beyond the loop's length), by
/// `theta` rad to the left or to the right, with radius `radius` (0: a corner).
#[derive(Debug, Clone, Copy)]
struct Turn {
    a: f64,
    b: f64,
    theta: f64,
    radius: f64,
    left: bool,
}

/// The direction of travel on edge `edge` at the point `p` of it (an arc's tangent there).
fn tangent(path: &Traced, edge: usize, p: Vec2) -> Option<Vec2> {
    match path.arc_at(edge) {
        Some((centre, _, ccw)) => {
            let r = p - centre;
            Some(if ccw { r.perp() } else { -r.perp() })
        }
        None => Some(*path.lin.get(edge + 1)? - *path.lin.get(edge)?),
    }
}

/// The turns of the closed loop `path`, in loop order.
fn turns(path: &Traced) -> Vec<Turn> {
    let total = path.length();
    let edges = path.lin.len().saturating_sub(1);
    let mut arcs: Vec<(usize, Turn)> = Vec::new();
    let mut corners: Vec<Turn> = Vec::new();
    for i in 0..edges {
        let (Some(&s0), Some(&s1), Some(&p)) =
            (path.cum.get(i), path.cum.get(i + 1), path.lin.get(i))
        else {
            continue;
        };
        let piece = path.piece_at(i);
        let before = (i + edges - 1) % edges;
        if path.piece_at(before) != piece
            && let (Some(u), Some(v)) = (tangent(path, before, p), tangent(path, i, p))
        {
            let angle = m::atan2(u.cross(v), u.dot(v));
            if angle.abs() > 1e-9 {
                corners.push(Turn {
                    a: s0,
                    b: s0,
                    theta: angle.abs(),
                    radius: 0.0,
                    left: angle > 0.0,
                });
            }
        }
        if let (Some((_, radius, ccw)), Some(piece)) = (path.arc_at(i), piece) {
            match arcs.last_mut() {
                Some((last, t)) if *last == piece && s0 - t.b <= EPS => t.b = s1,
                _ => arcs.push((
                    piece,
                    Turn {
                        a: s0,
                        b: s1,
                        theta: 0.0,
                        radius,
                        left: ccw,
                    },
                )),
            }
        }
    }
    // An arc across the loop's start is one arc.
    if arcs.len() > 1
        && let Some(&(first, head)) = arcs.first()
        && let Some((last, t)) = arcs.last_mut()
        && first == *last
        && head.a <= EPS
        && total - t.b <= EPS
    {
        t.b = total + head.b;
        arcs.remove(0);
    }
    let mut out: Vec<Turn> = Vec::with_capacity(arcs.len() + corners.len());
    for (_, mut t) in arcs {
        if t.radius > 0.0 {
            t.theta = (t.b - t.a) / t.radius;
            out.push(t);
        }
    }
    // Corners close together are one turn.
    let mut joined: Vec<Turn> = Vec::with_capacity(corners.len());
    for c in corners {
        match joined.last_mut() {
            Some(last) if last.left == c.left && c.a - last.a < CLUSTER => {
                last.b = c.b;
                last.theta += c.theta;
            }
            _ => joined.push(c),
        }
    }
    out.extend(joined);
    out
}

/// The point `offset` mm to the left of the loop (to the right when negative) beside the point
/// `p` of edge `edge`, and the length of the curve at that distance per length of the loop:
/// beside a line the line moved sideways, beside an arc the concentric arc. `None` where an arc
/// is tighter than the distance.
fn beside(path: &Traced, edge: usize, p: Vec2, offset: f64) -> Option<(Vec2, f64)> {
    match path.arc_at(edge) {
        Some((centre, radius, ccw)) => {
            // The centre is on the left of a counter-clockwise arc.
            let rho = if ccw {
                radius - offset
            } else {
                radius + offset
            };
            let out = p - centre;
            let l = out.length();
            (rho > 0.0 && l > 0.0 && radius > 0.0).then(|| (centre + out * (rho / l), rho / radius))
        }
        None => {
            let d = *path.lin.get(edge + 1)? - *path.lin.get(edge)?;
            let l = d.length();
            (l > 0.0).then(|| (p + d.perp() * (offset / l), 1.0))
        }
    }
}

/// The point `offset` mm to the left of the loop beside its point at length `s` (any length:
/// it wraps).
fn beside_at(path: &Traced, s: f64, offset: f64) -> Option<Vec2> {
    let at = path.locate(s);
    beside(path, at.edge, at.p, offset).map(|q| q.0)
}

/// How far (mm, at most `limit`) from a turn of the loop the wall on the inside of the turn is
/// cut away from the turn's other side: the least distance along the loop from `at` (forwards
/// or backwards) at which the point `offset` beside the loop is no nearer than that to the
/// loop from the turn's other end on (`other`). Found by bisection.
fn cut_beside(
    path: &Traced,
    at: f64,
    forward: bool,
    offset: f64,
    other: &[(Vec2, Vec2)],
    limit: f64,
) -> f64 {
    let stands = |k: f64| {
        let s = if forward { at + k } else { at - k };
        beside_at(path, s, offset).is_some_and(|q| distance(q, other) >= offset.abs() - TOUCH_TOL)
    };
    if !stands(limit) {
        return limit;
    }
    let (mut lo, mut hi) = (0.0, limit);
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if stands(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// The barriers of the closed loop `path` for tabs `width` wide and a tool of radius `r`
/// (module docs): stretches within the loop's length, in loop order, apart. `None` when the
/// loop has too many turns to look at.
fn barriers(path: &Traced, width: f64, r: f64) -> Option<Vec<(f64, f64)>> {
    let total = path.length();
    let reach = r - probe(r);
    let limit = (8.0 * r).min(0.5 * total);
    let mut work = MAX_WORK;
    let mut out: Vec<(f64, f64)> = Vec::new();
    for t in turns(path) {
        let tight = t.radius < 2.0 * r;
        if !tight {
            continue;
        }
        // What the turn itself takes of the wall on its inside, and, between straight legs,
        // what the tool takes beside it.
        let own = t.radius * t.theta - (t.radius - r).max(0.0) * t.theta;
        let straight = (r - t.radius).max(0.0) * m::tan(0.5 * t.theta.min(MAX_TURN));
        let may = own + 2.0 * straight > MIN_HELD * width;
        if !may {
            continue;
        }
        // Beside it on the loop as it is: the legs may curve apart or together.
        let (mut before, mut after) = (0.0, 0.0);
        if straight > 0.0 {
            let offset = if t.left { reach } else { -reach };
            let from = t.a.rem_euclid(total);
            let span = t.b - t.a;
            let edges = |pts: Vec<Vec2>| -> Vec<(Vec2, Vec2)> {
                pts.windows(2)
                    .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
                    .collect()
            };
            let ahead = edges(lin_between(path, from, from + span + limit));
            let back = (from - limit).rem_euclid(total);
            let behind = edges(lin_between(path, back, back + limit + span));
            work = work.checked_sub(62usize.saturating_mul(ahead.len() + behind.len()))?;
            before = cut_beside(path, t.a, false, offset, &ahead, limit);
            after = cut_beside(path, t.b, true, offset, &behind, limit);
        }
        let lost = own + before + after;
        let barrier = lost > MIN_HELD * width;
        if !barrier {
            continue;
        }
        let length = (t.b - t.a) + before + after;
        if length >= total {
            return Some(vec![(0.0, total)]);
        }
        // Within the loop's length; a barrier across the loop's start in two parts.
        let a = (t.a - before).rem_euclid(total);
        let b = a + length;
        if b > total {
            out.push((a, total));
            out.push((0.0, b - total));
        } else {
            out.push((a, b));
        }
    }
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(out.len());
    for s in out {
        match merged.last_mut() {
            Some(last) if s.0 <= last.1 => last.1 = last.1.max(s.1),
            _ => merged.push(s),
        }
    }
    Some(merged)
}

/// A piece of the loop with one owner, along the wall (`wall`) or not.
#[derive(Debug, Clone, Copy)]
struct Seg {
    a: f64,
    b: f64,
    owner: usize,
    wall: bool,
}

/// Adds a piece, joining it to the last when they are alike and meet.
fn push_seg(out: &mut Vec<Seg>, s: Seg) {
    if s.b - s.a <= 0.0 {
        return;
    }
    match out.last_mut() {
        Some(last) if last.owner == s.owner && last.wall == s.wall && s.a - last.b <= EPS => {
            last.b = s.b;
        }
        _ => out.push(s),
    }
}

/// The loop divided into pieces by owner and by whether the tool touches the owner's outline.
/// With fewer than two `owners` (their outlines' edges) the whole loop is owner 0's wall.
fn shares(
    path: &Traced,
    off: f64,
    owners: &[Vec<(Vec2, Vec2)>],
    cancel: &Cancel,
) -> Result<Vec<Seg>, TabError> {
    let total = path.length();
    let mut out: Vec<Seg> = Vec::new();
    if owners.len() < 2 {
        out.push(Seg {
            a: 0.0,
            b: total,
            owner: 0,
            wall: true,
        });
        return Ok(out);
    }
    let outline_edges: usize = owners.iter().map(Vec::len).sum::<usize>().max(1);
    let mut work = MAX_WORK;
    // The owner of a point (the nearest outline, the first on ties) and whether the tool
    // touches it there.
    let mut state = |p: Vec2| -> Option<(usize, bool)> {
        work = work.checked_sub(outline_edges)?;
        let mut best = (0usize, f64::INFINITY);
        for (o, edges) in owners.iter().enumerate() {
            let d = distance(p, edges);
            if d < best.1 {
                best = (o, d);
            }
        }
        Some((best.0, best.1 <= off + TOUCH_TOL))
    };
    let step = (total / SHARE_SAMPLES).max(0.01);
    for (i, (a, b)) in path.edges().enumerate() {
        if i % 64 == 0 {
            cancel.check().map_err(|_| TabError::Cancelled)?;
        }
        let (Some(&s0), Some(&s1)) = (path.cum.get(i), path.cum.get(i + 1)) else {
            continue;
        };
        let len = s1 - s0;
        if len.is_nan() || len <= 0.0 {
            continue;
        }
        // `len / step` is at most `SHARE_SAMPLES`.
        let m = ((len / step).ceil() as usize).clamp(1, SHARE_SAMPLES as usize);
        let at = |t: f64| a + (b - a) * t;
        // The piece being gathered: its start and its state.
        let mut from = 0.0;
        let mut st = state(a).ok_or(TabError::TooLarge)?;
        for j in 1..=m {
            let t = j as f64 / m as f64;
            let here = state(at(t)).ok_or(TabError::TooLarge)?;
            if here == st {
                continue;
            }
            // The state changes between the last sample and this one.
            let (mut lo, mut hi) = ((j - 1) as f64 / m as f64, t);
            for _ in 0..BISECTIONS {
                let mid = 0.5 * (lo + hi);
                if state(at(mid)).ok_or(TabError::TooLarge)? == st {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            push_seg(
                &mut out,
                Seg {
                    a: s0 + len * from,
                    b: s0 + len * hi,
                    owner: st.0,
                    wall: st.1,
                },
            );
            from = hi;
            st = here;
        }
        push_seg(
            &mut out,
            Seg {
                a: s0 + len * from,
                b: s1,
                owner: st.0,
                wall: st.1,
            },
        );
    }
    Ok(out)
}

/// `segs` with the `barriers` (in loop order, apart) taken off the walls.
fn without_barriers(segs: &[Seg], barriers: &[(f64, f64)]) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::with_capacity(segs.len() + 2 * barriers.len());
    let mut k = 0;
    for s in segs {
        let mut from = s.a;
        // The barriers that end after this piece starts, while they start before it ends.
        while let Some(&(a, b)) = barriers.get(k) {
            if b <= from {
                k += 1;
                continue;
            }
            if a >= s.b {
                break;
            }
            push_seg(
                &mut out,
                Seg {
                    a: from,
                    b: a.max(from),
                    ..*s
                },
            );
            push_seg(
                &mut out,
                Seg {
                    a: a.max(from),
                    b: b.min(s.b),
                    owner: s.owner,
                    wall: false,
                },
            );
            from = b.min(s.b);
            if b > s.b {
                break; // the barrier goes on into the next piece
            }
            k += 1;
        }
        push_seg(
            &mut out,
            Seg {
                a: from,
                b: s.b,
                ..*s
            },
        );
    }
    out
}

/// A seat in the coordinate along its owner's runs (`x0..x1`); the loop position of `x` is
/// `x + shift`.
#[derive(Debug, Clone, Copy)]
struct Seat {
    x0: f64,
    x1: f64,
    shift: f64,
}

/// The place nearest to `c`, not before `floor`, among the `rooms` (sorted, apart): the place
/// and its room. The earlier of two equally near.
fn nearest(rooms: &[Seat], c: f64, floor: f64) -> Option<(f64, Seat)> {
    let from = c.max(floor);
    // The first room that ends at or after `from`: `from` itself, or the room's start.
    let j = rooms.partition_point(|r| r.x1 < from);
    let ahead = rooms.get(j).map(|r| (r.x0.max(from), *r));
    // The room before it ends before `c`: its end, when the floor allows.
    let behind = j
        .checked_sub(1)
        .and_then(|i| rooms.get(i))
        .filter(|r| r.x1 >= floor && floor <= c)
        .map(|r| (r.x1, *r));
    match (behind, ahead) {
        (Some(b), Some(a)) => Some(if c - b.0 <= a.0 - c { b } else { a }),
        (b, a) => b.or(a),
    }
}

/// The last place at or before `x` among the `rooms`, and its room.
fn at_or_before(rooms: &[Seat], x: f64) -> Option<(f64, Seat)> {
    let j = rooms.partition_point(|r| r.x0 <= x);
    let r = j.checked_sub(1).and_then(|i| rooms.get(i))?;
    Some((r.x1.min(x), *r))
}

/// The places of tabs `w` wide with the nominal `centres` (ascending) among the `rooms`: each
/// at the nearest place that is not before the end of the one before it and leaves the tabs
/// after it their room (no later than its place when all are packed as late as they go).
/// `None` exactly when the tabs do not fit in this order.
fn seat(rooms: &[Seat], centres: &[f64], w: f64) -> Option<Vec<(f64, Seat)>> {
    // The latest place of each tab: packed from the back.
    let mut latest: Vec<f64> = vec![f64::INFINITY; centres.len()];
    let mut limit = f64::INFINITY;
    for l in latest.iter_mut().rev() {
        *l = at_or_before(rooms, limit)?.0;
        limit = *l - w;
    }
    let mut out: Vec<(f64, Seat)> = Vec::with_capacity(centres.len());
    for (&c, &ceiling) in centres.iter().zip(&latest) {
        let floor = out.last().map_or(f64::NEG_INFINITY, |l| l.0 + w);
        let place = match nearest(rooms, c.min(ceiling), floor) {
            Some(p) if p.0 <= ceiling => p,
            _ => at_or_before(rooms, ceiling)?,
        };
        out.push(place);
    }
    Some(out)
}

/// The tabs on the closed loop `path`: every region the loop goes around keeps its
/// `tabs.count` tabs, each within one seat (module docs). `radius`: the radius the tool cuts;
/// `off`: the offset of the loop from the outlines; `owners`: the linearised outlines of the
/// regions that share the loop (none or one: the loop is one region's).
pub(super) fn place(
    path: &Traced,
    tabs: &Tabs,
    radius: f64,
    off: f64,
    owners: &[Vec<(Vec2, Vec2)>],
    cancel: &Cancel,
) -> Result<Placed, TabError> {
    if tabs.count > MAX_TABS {
        return Err(TabError::TooMany);
    }
    let total = path.length();
    let w = tabs.width;
    let n = tabs.count.max(1) as f64;
    // A width that is no length, or a loop without one, has no place (never a silent none).
    let sane = w > 0.0 && w.is_finite() && total > 0.0 && total.is_finite();
    if !sane {
        return Err(TabError::NoRoom {
            owner: 0,
            length: total,
        });
    }
    let shared = shares(path, off, owners, cancel)?;
    let barred = barriers(path, w, radius).ok_or(TabError::TooLarge)?;
    let segs = without_barriers(&shared, &barred);
    // The loop twice over, so that a piece across the loop's start is one piece.
    let mut twice: Vec<Seg> = Vec::with_capacity(segs.len().saturating_mul(2));
    for turn in [0.0, total] {
        for s in &segs {
            push_seg(
                &mut twice,
                Seg {
                    a: s.a + turn,
                    b: s.b + turn,
                    ..*s
                },
            );
        }
    }
    // Runs of one owner: (owner, start, end); a run across the loop's start ends beyond it.
    let mut runs: Vec<(usize, f64, f64)> = Vec::new();
    for s in &segs {
        match runs.last_mut() {
            Some(last) if last.0 == s.owner => last.2 = s.b,
            _ => runs.push((s.owner, s.a, s.b)),
        }
    }
    if runs.len() > 1
        && let Some(&first) = runs.first()
        && let Some(last) = runs.last_mut()
        && first.0 == last.0
    {
        last.2 = total + first.2;
        runs.remove(0);
    }
    let mut placed = Placed::default();
    for o in 0..owners.len().max(1) {
        let own: Vec<(f64, f64)> = runs
            .iter()
            .filter(|r| r.0 == o)
            .map(|r| (r.1, r.2))
            .collect();
        if own.is_empty() {
            placed.absent.push(o);
            continue;
        }
        let length: f64 = own.iter().map(|r| r.1 - r.0).sum();
        let fits = w < length / n;
        if !fits {
            return Err(TabError::NoRoom { owner: o, length });
        }
        // The nominal centres along the runs, and the seats in the same coordinate.
        let mut centres: Vec<f64> = (0..tabs.count)
            .map(|k| (f64::from(k) + 0.5) * length / n)
            .collect();
        let whole = runs.len() == 1;
        let free = whole && segs.iter().all(|s| s.wall);
        let mut seats: Vec<Seat> = Vec::new();
        let mut origin = 0.0;
        if free {
            // The whole loop is one seat without an end: every tab stays where it is.
            seats.push(Seat {
                x0: f64::NEG_INFINITY,
                x1: f64::INFINITY,
                shift: 0.0,
            });
        } else if whole {
            // The loop from the end of its first stretch that is no wall, once round.
            origin = segs.iter().find(|s| !s.wall).map_or(0.0, |s| s.b);
            for s in &twice {
                if s.wall && s.a >= origin - EPS && s.b <= origin + total + EPS {
                    seats.push(Seat {
                        x0: s.a - origin,
                        x1: s.b - origin,
                        shift: origin,
                    });
                }
            }
        } else {
            let mut before = 0.0;
            for &(a, b) in &own {
                for s in &twice {
                    if s.wall && s.owner == o && s.a >= a - EPS && s.b <= b + EPS {
                        seats.push(Seat {
                            x0: before + (s.a - a),
                            x1: before + (s.b - a),
                            shift: a - before,
                        });
                    }
                }
                before += b - a;
            }
        }
        // Where a tab's centre may be: the seats less half a width at either end.
        let longest = seats.iter().map(|s| s.x1 - s.x0).fold(0.0, f64::max);
        let rooms: Vec<Seat> = seats
            .iter()
            .filter(|s| s.x1 - s.x0 >= w - EPS)
            .map(|s| Seat {
                x0: s.x0 + w / 2.0,
                x1: (s.x1 - w / 2.0).max(s.x0 + w / 2.0),
                shift: s.shift,
            })
            .collect();
        let places: Vec<f64> = if rooms.is_empty() && whole {
            // No seat takes a tab: the rule's places, for the measure to judge.
            centres
        } else {
            if whole && !free {
                for c in &mut centres {
                    *c = (*c - origin).rem_euclid(total);
                }
                centres.sort_by(f64::total_cmp);
            }
            seat(&rooms, &centres, w)
                .ok_or(TabError::NoSeat { owner: o, longest })?
                .iter()
                .map(|(x, room)| x + room.shift)
                .collect()
        };
        for x in places {
            let s0 = (x - w / 2.0).rem_euclid(total);
            placed.spans.push(Span {
                s0,
                s1: s0 + w,
                owner: o,
            });
        }
    }
    // In loop order; spans that meet are one.
    placed.spans.sort_by(|x, y| x.s0.total_cmp(&y.s0));
    placed.tabs = placed.spans.clone();
    let mut out: Vec<Span> = Vec::with_capacity(placed.spans.len());
    for s in placed.spans.drain(..) {
        match out.last_mut() {
            Some(last) if s.s0 - last.s1 <= EPS => last.s1 = last.s1.max(s.s1),
            _ => out.push(s),
        }
    }
    if out.len() > 1
        && let Some(&first) = out.first()
        && let Some(last) = out.last_mut()
        && first.s0 + total - last.s1 <= EPS
    {
        last.s1 = last.s1.max(first.s1 + total);
        out.remove(0);
    }
    placed.spans = out;
    Ok(placed)
}

/// The linearised loop from length `s0` to `s1` (`s0` within the loop, `s1` at most one round
/// on).
pub(super) fn lin_between(path: &Traced, s0: f64, s1: f64) -> Vec<Vec2> {
    let total = path.length();
    let mut out = vec![path.locate(s0).p];
    let mut inner = |lo: f64, hi: f64| {
        let first = path.cum.partition_point(|&c| c <= lo);
        for (c, p) in path.cum.iter().zip(&path.lin).skip(first) {
            if *c >= hi {
                break;
            }
            out.push(*p);
        }
    };
    if s1 > total {
        inner(s0, f64::INFINITY);
        inner(0.0, s1 - total);
    } else {
        inner(s0, s1);
    }
    out.push(path.locate(s1).p);
    out
}

/// Cells along each side of the grid of [`Cuts`].
const GRID: usize = 256;

/// The tool-centre edges that are cut below the tab top, on every loop, in a grid of square
/// cells, so that a tab is measured against the edges near it only.
pub(super) struct Cuts {
    edges: Vec<(Vec2, Vec2)>,
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    /// Per cell (row by row), the edges with a point in it.
    cells: Vec<Vec<u32>>,
}

impl Cuts {
    /// The grid over `edges`; its cells are at least `reach` mm wide. `None` for more edges
    /// than it can number.
    pub fn new(edges: Vec<(Vec2, Vec2)>, reach: f64) -> Option<Cuts> {
        let (mut lo, mut hi) = (
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for &(a, b) in &edges {
            for p in [a, b] {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        if edges.is_empty() {
            (lo, hi) = (Vec2::ZERO, Vec2::ZERO);
        }
        let side = (hi.x - lo.x).max(hi.y - lo.y);
        let cell = (side / GRID as f64).max(reach).max(1e-3);
        if !cell.is_finite() {
            return None;
        }
        let count = |extent: f64| ((extent / cell).floor() as usize).min(GRID) + 1;
        let mut cuts = Cuts {
            edges: Vec::new(),
            min: lo,
            cell,
            nx: count(hi.x - lo.x),
            ny: count(hi.y - lo.y),
            cells: Vec::new(),
        };
        cuts.cells = vec![Vec::new(); cuts.nx.saturating_mul(cuts.ny)];
        for (i, &(a, b)) in edges.iter().enumerate() {
            let id = u32::try_from(i).ok()?;
            // Points at most half a cell apart along the edge: at most 2·√2·GRID steps.
            let steps = (((b - a).length() / (0.5 * cell)).ceil() as usize).clamp(1, 4 * GRID);
            let mut last = usize::MAX;
            for j in 0..=steps {
                let k = cuts.index(a + (b - a) * (j as f64 / steps as f64));
                if k != last {
                    if let Some(c) = cuts.cells.get_mut(k) {
                        c.push(id);
                    }
                    last = k;
                }
            }
        }
        cuts.edges = edges;
        Some(cuts)
    }

    /// Every edge.
    pub fn edges(&self) -> &[(Vec2, Vec2)] {
        &self.edges
    }

    /// The column and the row of the cell of `p` (the nearest cell for a point outside).
    fn cell_of(&self, p: Vec2) -> (usize, usize) {
        let at =
            |x: f64, n: usize| ((x / self.cell).floor().max(0.0) as usize).min(n.saturating_sub(1));
        (at(p.x - self.min.x, self.nx), at(p.y - self.min.y, self.ny))
    }

    fn index(&self, p: Vec2) -> usize {
        let (ix, iy) = self.cell_of(p);
        iy * self.nx + ix
    }

    /// The edges that may pass through the box `lo..hi` (every edge that does, and others
    /// near it).
    fn near(&self, lo: Vec2, hi: Vec2) -> Vec<(Vec2, Vec2)> {
        // An edge through the box has one of its points, half a cell apart, within a quarter
        // of a cell of it.
        let margin = Vec2::new(0.5 * self.cell, 0.5 * self.cell);
        let (x0, y0) = self.cell_of(lo - margin);
        let (x1, y1) = self.cell_of(hi + margin);
        let mut ids: Vec<u32> = Vec::new();
        for iy in y0..=y1 {
            for ix in x0..=x1 {
                if let Some(c) = self.cells.get(iy * self.nx + ix) {
                    ids.extend(c);
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.iter()
            .filter_map(|&i| self.edges.get(i as usize).copied())
            .collect()
    }
}

/// What [`held`] measures a tab against.
pub(super) struct Hold<'a> {
    pub path: &'a Traced,
    /// The tab's span along the loop.
    pub span: (f64, f64),
    /// How far to the left of the travel (mm; to the right when negative) the width is
    /// measured: at most the radius the tool cuts.
    pub offset: f64,
    /// The radius the tool cuts.
    pub radius: f64,
    /// Every tool-centre edge that is cut below the tab top, on every loop.
    pub cuts: &'a Cuts,
    /// The outline of the region the tab holds and how far from it the measured wall lies at
    /// most, where the loop goes around several regions.
    pub wall: Option<(&'a [(Vec2, Vec2)], f64)>,
    /// The measure stops once it has found this much (mm).
    pub enough: f64,
}

/// The width (mm) a tab keeps `h.offset` to the side of the loop: the length of the curve at
/// that distance beside its span that no cut reaches (module docs). Stops at `h.enough`.
/// `work`: distance tests left, taken off.
pub(super) fn held(h: &Hold, work: &mut usize) -> Result<f64, TabError> {
    let (s0, s1) = h.span;
    let total = h.path.length();
    let reach = h.offset.abs();
    let span: Vec<(Vec2, Vec2)> = lin_between(h.path, s0, s1)
        .windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .collect();
    // The cuts that can reach the slot over the span.
    let (mut lo, mut hi) = (
        Vec2::new(f64::INFINITY, f64::INFINITY),
        Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    for &(a, b) in &span {
        for p in [a, b] {
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
    }
    let pad = 2.0 * h.radius + 1.0;
    let (lo, hi) = (
        Vec2::new(lo.x - pad, lo.y - pad),
        Vec2::new(hi.x + pad, hi.y + pad),
    );
    let within = |a: Vec2, b: Vec2| {
        a.x.max(b.x) >= lo.x && a.x.min(b.x) <= hi.x && a.y.max(b.y) >= lo.y && a.y.min(b.y) <= hi.y
    };
    let near = h.cuts.near(lo, hi);
    // The outline's edges near the span (none: no wall of the region's is near).
    let wall: Option<(Vec<(Vec2, Vec2)>, f64)> = match h.wall {
        Some((edges, d)) => {
            *work = work.checked_sub(edges.len()).ok_or(TabError::TooLarge)?;
            let own = edges.iter().filter(|e| within(e.0, e.1)).copied().collect();
            Some((own, d))
        }
        None => None,
    };
    let per_sample = near
        .len()
        .saturating_add(span.len())
        .saturating_add(wall.as_ref().map_or(0, |w| w.0.len()))
        .max(1);
    let step = ((s1 - s0) / HOLD_SAMPLES).max(HOLD_STEP);
    let mut sum = 0.0;
    // The span's part on each edge of the loop; a span across the loop's start in two parts.
    let parts = if s1 > total {
        [(s0, total), (0.0, s1 - total)]
    } else {
        [(s0, s1), (0.0, 0.0)]
    };
    for (from, to) in parts {
        let first = h.path.cum.partition_point(|&c| c <= from).saturating_sub(1);
        for i in first..h.path.lin.len().saturating_sub(1) {
            let (Some(&c0), Some(&c1), Some(&a), Some(&b)) = (
                h.path.cum.get(i),
                h.path.cum.get(i + 1),
                h.path.lin.get(i),
                h.path.lin.get(i + 1),
            ) else {
                break;
            };
            if c0 >= to {
                break;
            }
            let (x0, x1) = (c0.max(from), c1.min(to));
            let len = c1 - c0;
            if !(x1 > x0 && len > 0.0) {
                continue;
            }
            // `(x1 - x0) / step` is at most `HOLD_SAMPLES`.
            let m = (((x1 - x0) / step).ceil() as usize).clamp(1, HOLD_SAMPLES as usize);
            let ds = (x1 - x0) / m as f64;
            for j in 0..m {
                let s = x0 + (j as f64 + 0.5) * ds;
                let p = a + (b - a) * ((s - c0) / len);
                // The point beside `p` and the curve's length there per length of the loop.
                let Some((q, scale)) = beside(h.path, i, p, h.offset) else {
                    continue;
                };
                *work = work.checked_sub(per_sample).ok_or(TabError::TooLarge)?;
                // In the slot over this span at that distance, uncut, and by the region's
                // own wall.
                let stands = distance(q, &span) >= reach - TOUCH_TOL
                    && distance(q, &near) > h.radius + LINEARIZE_TOL
                    && wall
                        .as_ref()
                        .is_none_or(|(edges, d)| distance(q, edges) <= *d);
                if stands {
                    sum += ds * scale;
                    if sum >= h.enough {
                        return Ok(sum);
                    }
                }
            }
        }
    }
    Ok(sum)
}

/// The flanks of the triangular tabs of one closed loop (D149), on the exact path the tool
/// cuts: tab k rises along `rise[k]` from its start to its middle and descends along
/// `fall[k]` to its end; `flat[k]` runs from its end to the next tab's start (the last one's
/// round to the first's). The height is linear in the length cut, so a flank's slope is the
/// tab height over its own length.
#[derive(Debug, Clone)]
pub(super) struct Flanks {
    rise: Vec<Track>,
    fall: Vec<Track>,
    flat: Vec<Track>,
}

impl Flanks {
    /// The flanks of `tabs`, the loop's tabs on their own in loop order; `None` without a tab.
    pub fn new(path: &Traced, tabs: &[Span]) -> Option<Flanks> {
        let first = tabs.first()?;
        let total = path.length();
        let mut out = Flanks {
            rise: Vec::with_capacity(tabs.len()),
            fall: Vec::with_capacity(tabs.len()),
            flat: Vec::with_capacity(tabs.len()),
        };
        let piece = |s0: f64, s1: f64| {
            if s1 > s0 + EPS {
                path.stretch(path.locate(s0), path.locate(s1))
            } else {
                Track::at(path.locate(s0).p)
            }
        };
        for (k, span) in tabs.iter().enumerate() {
            let middle = 0.5 * (span.s0 + span.s1);
            let next = tabs.get(k + 1).map_or(first.s0 + total, |t| t.s0);
            out.rise.push(piece(span.s0, middle));
            out.fall.push(piece(middle, span.s1));
            out.flat.push(piece(span.s1, next));
        }
        Some(out)
    }

    /// The flanks of every tab from the second one on, then the first one's: the tabs that
    /// follow each `flat` in turn.
    fn after(&self) -> impl Iterator<Item = (&Track, &Track)> {
        let pairs = || self.rise.iter().zip(&self.fall);
        pairs().skip(1).chain(pairs().take(1))
    }

    /// The shortest flank's length along the cut (mm): the steepest flank's.
    pub fn shortest(&self) -> f64 {
        self.rise
            .iter()
            .chain(&self.fall)
            .map(|t| lengths(t).iter().sum::<f64>())
            .fold(f64::INFINITY, f64::min)
    }

    /// The whole loop at `z`, from the first tab's end round to it again.
    pub fn round(&self, z: f64) -> (Vec<Vec3>, Vec<Bend>) {
        let mut points: Vec<Vec3> = Vec::new();
        let mut bends: Vec<Bend> = Vec::new();
        for (flat, (rise, fall)) in self.flat.iter().zip(self.after()) {
            for track in [flat, rise, fall] {
                let (pts, bs) = track.lift(z);
                join(&mut points, &mut bends, pts, bs);
            }
        }
        (points, bends)
    }

    /// One level `z` of the loop, from the first tab's end round to it again: at `z`,
    /// except where a tab's flank lies above `z` (the triangle from `bottom` at the tab's ends
    /// to `top` at its middle): there the tip rises along the first flank to `top` and
    /// descends the second one, as straight or helical feed moves along the loop.
    pub fn level(&self, z: f64, bottom: f64, top: f64) -> (Vec<Vec3>, Vec<Bend>) {
        // How far up the flanks the level lies.
        let f = if top > bottom {
            ((z - bottom) / (top - bottom)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let z = z.max(bottom);
        let mut points: Vec<Vec3> = Vec::new();
        let mut bends: Vec<Bend> = Vec::new();
        for (flat, (rise, fall)) in self.flat.iter().zip(self.after()) {
            let (before, up) = split(rise, f * lengths(rise).iter().sum::<f64>());
            let (down, after) = split(fall, (1.0 - f) * lengths(fall).iter().sum::<f64>());
            for (track, z0, z1) in [
                (flat, z, z),
                (&before, z, z),
                (&up, z, top),
                (&down, top, z),
                (&after, z, z),
            ] {
                let (pts, bs) = ramp(track, z0, z1);
                join(&mut points, &mut bends, pts, bs);
            }
        }
        (points, bends)
    }
}

/// Appends the moves `pts`, `bs` to `points`, `bends`, joined by a straight move where they
/// start elsewhere.
fn join(points: &mut Vec<Vec3>, bends: &mut Vec<Bend>, pts: Vec<Vec3>, bs: Vec<Bend>) {
    let mut pts = pts.into_iter();
    let Some(first) = pts.next() else { return };
    match points.last() {
        None => points.push(first),
        Some(last) if (first - *last).length() <= EPS => {}
        Some(_) => {
            points.push(first);
            bends.push(Bend::Straight);
        }
    }
    points.extend(pts);
    bends.extend(bs);
}

/// The plane length of each move of `track` (an arc's own length).
fn lengths(track: &Track) -> Vec<f64> {
    track
        .pts
        .windows(2)
        .zip(&track.bends)
        .map(|(w, bend)| match (w, bend) {
            ([a, b], Bend2::Arc { center, ccw }) => {
                sweep(*a, *b, *center, *ccw) * (*a - *center).length()
            }
            ([a, b], _) => (*b - *a).length(),
            _ => 0.0,
        })
        .collect()
}

/// The angle (rad, 0 to a full turn) an arc about `center` turns from `a` to `b`.
fn sweep(a: Vec2, b: Vec2, center: Vec2, ccw: bool) -> f64 {
    let (r0, r1) = (a - center, b - center);
    let turn = if ccw {
        m::atan2(r1.y, r1.x) - m::atan2(r0.y, r0.x)
    } else {
        m::atan2(r0.y, r0.x) - m::atan2(r1.y, r1.x)
    };
    turn.rem_euclid(TAU)
}

/// `track` divided at the length `u` along it (an arc divided on its circle): the part before
/// and the part after.
fn split(track: &Track, u: f64) -> (Track, Track) {
    let (Some(first), Some(last)) = (track.first(), track.last()) else {
        return (track.clone(), track.clone());
    };
    if u <= EPS {
        return (Track::at(first), track.clone());
    }
    let mut c = 0.0;
    for (k, len) in lengths(track).into_iter().enumerate() {
        if c + len < u - EPS {
            c += len;
            continue;
        }
        let (Some(&a), Some(&b), Some(&bend)) =
            (track.pts.get(k), track.pts.get(k + 1), track.bends.get(k))
        else {
            break;
        };
        let t = if len > EPS {
            ((u - c) / len).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let q = if (1.0 - t) * len <= EPS {
            b
        } else {
            match bend {
                Bend2::Straight => a + (b - a) * t,
                Bend2::Arc { center, ccw } => {
                    let phi = t * sweep(a, b, center, ccw) * if ccw { 1.0 } else { -1.0 };
                    let r = a - center;
                    let (sin, cos) = (m::sin(phi), m::cos(phi));
                    center + Vec2::new(r.x * cos - r.y * sin, r.x * sin + r.y * cos)
                }
            }
        };
        let mut head = Track {
            pts: track.pts.get(..=k).unwrap_or(&[]).to_vec(),
            bends: track.bends.get(..k).unwrap_or(&[]).to_vec(),
        };
        let mut tail = Track::at(q);
        if (q - a).length() > EPS {
            head.pts.push(q);
            head.bends.push(bend);
        } else {
            tail = Track::at(a);
        }
        if (b - q).length() > EPS {
            tail.pts.push(b);
            tail.bends.push(bend);
        }
        tail.pts.extend(track.pts.get(k + 2..).unwrap_or(&[]));
        tail.bends.extend(track.bends.get(k + 1..).unwrap_or(&[]));
        return (head, tail);
    }
    (track.clone(), Track::at(last))
}

/// `track` lifted from height `z0` at its start to `z1` at its end, the height linear in the
/// length along its moves (an arc's own length, so a rising arc is a helix).
fn ramp(track: &Track, z0: f64, z1: f64) -> (Vec<Vec3>, Vec<Bend>) {
    let lengths = lengths(track);
    let total: f64 = lengths.iter().sum();
    let n = track.pts.len();
    let mut points = Vec::with_capacity(n);
    let mut c = 0.0;
    for (k, p) in track.pts.iter().enumerate() {
        let z = if k + 1 == n {
            z1
        } else if total > EPS {
            z0 + (z1 - z0) * (c / total).clamp(0.0, 1.0)
        } else {
            z0
        };
        points.push(Vec3::new(p.x, p.y, z));
        c += lengths.get(k).copied().unwrap_or(0.0);
    }
    let bends = track
        .bends
        .iter()
        .zip(&points)
        .map(|(b, p)| match *b {
            Bend2::Straight => Bend::Straight,
            Bend2::Arc { center, ccw } => Bend::Arc {
                center: Vec3::new(center.x, center.y, p.z),
                ccw,
            },
        })
        .collect();
    (points, bends)
}

#[cfg(test)]
mod seat_tests {
    use super::*;

    /// Knuth's MMIX linear congruential generator.
    fn next(state: &mut u64) -> f64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*state >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Random rooms and centres: the tabs are seated exactly when they fit in their order
    /// (packed as early as they go, they fit), each in a room, none on another.
    #[test]
    fn tabs_are_seated_exactly_when_they_fit() {
        let mut state = 0x5ea7_5ea7_u64;
        let (mut seated, mut refused) = (0, 0);
        for round in 0..20_000 {
            let w = 0.5 + 4.0 * next(&mut state);
            let mut rooms: Vec<Seat> = Vec::new();
            let mut x = 10.0 * next(&mut state);
            for _ in 0..1 + (next(&mut state) * 6.0) as usize {
                let len = 12.0 * next(&mut state) * next(&mut state);
                rooms.push(Seat {
                    x0: x,
                    x1: x + len,
                    shift: 0.0,
                });
                x += len + 0.5 + 8.0 * next(&mut state);
            }
            let n = 1 + (next(&mut state) * 9.0) as usize;
            let mut centres: Vec<f64> = (0..n).map(|_| x * next(&mut state)).collect();
            centres.sort_by(f64::total_cmp);
            // Packed as early as they go.
            let mut fits = true;
            let mut floor = f64::NEG_INFINITY;
            for _ in 0..n {
                let j = rooms.partition_point(|r| r.x1 < floor);
                match rooms.get(j) {
                    Some(r) => floor = r.x0.max(floor) + w,
                    None => fits = false,
                }
            }
            let got = seat(&rooms, &centres, w);
            assert_eq!(got.is_some(), fits, "round {round}");
            let Some(got) = got else {
                refused += 1;
                continue;
            };
            seated += 1;
            assert_eq!(got.len(), n);
            for (k, (p, _)) in got.iter().enumerate() {
                assert!(
                    rooms.iter().any(|r| r.x0 <= *p && *p <= r.x1),
                    "round {round}"
                );
                if k > 0 {
                    assert!(*p >= got[k - 1].0 + w - 1e-12, "round {round}");
                }
            }
            // Alone, a tab goes to the nearest place.
            if n == 1 {
                let best = rooms
                    .iter()
                    .map(|r| (centres[0].clamp(r.x0, r.x1) - centres[0]).abs())
                    .fold(f64::INFINITY, f64::min);
                assert!(((got[0].0 - centres[0]).abs() - best).abs() < 1e-12);
            }
        }
        assert!(seated > 5_000 && refused > 2_000, "{seated} {refused}");
    }
}
