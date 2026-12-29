//! Joining a level's passes into chains: each pass continues the chain of the one before where
//! the tool can get there through what the level has cut already, so the level needs no
//! retract and no new entry in between.
//!
//! Source: elementary geometry of the plane. The open passes of one level (zigzag pieces,
//! offset spirals) are taken in their order; after each, the next is the nearest remaining open
//! pass whose start the tool reaches by a *join*: a straight move inside the zone, or, when both
//! ends lie on one of the zone's boundaries, the shorter way along that boundary (as a zigzag's
//! connector, `along_ring`). A zigzag piece may run backwards (its lines alternate direction
//! anyway); an offset spiral keeps its direction and may start at the point of its first ring
//! nearest the chain's end, each next ring entered at its point nearest the one before.
//!
//! The closed passes (finishing rings, the rings an offset leaves in corners) come after every
//! open pass of the level, as before the joins, so that they clean up and never cut beside stock
//! the open passes have not cleared: they continue the level's last chain where it reaches them,
//! each starting at its point nearest the chain's end. A closed pass the last chain does not
//! reach goes into the chain that passes nearest it, out from that point and back, only where
//! every move of it lies within the stepover of what that chain has cut up to there.
//!
//! A join is taken only where every point of it lies within the stepover of a move the same
//! chain has already cut (the chains of a level may be cut in any order). The tool then cuts at
//! most what a pass at the stepover beside a cut pass cuts, never into a full slot, and it stays
//! in the zone, so it keeps the allowance from every wall and island. The check is exact for
//! straight moves: the points of a join within a distance of a cut move form one interval along
//! the join (the move's capsule is convex), and the join is covered when the intervals cover it.
//! Arcs count as their chords within [`crate::zlevel::CHORD_TOL`], with the distance less that
//! tolerance, so what counts as cut is never more than what was cut. The moves are filed in a
//! grid under the cells along them only, its cells grown with the passes' length so that the
//! filing stays within the pocket's point cap. Where no remaining pass can be joined, the chain
//! ends there and the next starts with an entry of its own.

use super::EPS;
use super::Edges;
use super::ON_RING;
use super::along_ring;
use crate::track::Bend2;
use crate::track::LINEARIZE_TOL;
use crate::track::Track;
use crate::zlevel::CHORD_TOL;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use std::collections::BTreeMap;

/// The moves a level has cut, for testing whether a join stays within the stepover of them.
struct Cut {
    /// The distance a point may lie from a straight move and count as reached (mm); from an
    /// arc's chord, [`CHORD_TOL`] less.
    reach: f64,
    /// The grid's cell size (mm), at least the reach.
    cell: f64,
    /// Each move's segments with their reach.
    segs: Vec<(Vec2, Vec2, f64)>,
    /// Per cell, the segments whose reach meets it.
    grid: BTreeMap<(i64, i64), Vec<u32>>,
}

fn cell_of(p: Vec2, cell: f64) -> (i64, i64) {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
}

/// The cells within `k` of those of the points along `a`–`b` a cell apart (at most the pocket's
/// point cap of points: past it they lie further apart).
fn cells_along(a: Vec2, b: Vec2, cell: f64, k: i64) -> Vec<(i64, i64)> {
    let d = b - a;
    let steps = (d.length() / cell)
        .ceil()
        .clamp(1.0, super::MAX_POINTS as f64);
    let mut out = Vec::new();
    for i in 0..=(steps as usize) {
        let (x, y) = cell_of(a + d * (i as f64 / steps), cell);
        for dx in -k..=k {
            for dy in -k..=k {
                out.push((x.saturating_add(dx), y.saturating_add(dy)));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The moves of `t` as straight segments, each with how much less than the reach it counts
/// for: an arc's chords [`CHORD_TOL`] less.
fn pieces(t: &Track) -> Vec<(Vec2, Vec2, f64)> {
    let mut segs = Vec::new();
    for (k, w) in t.pts.windows(2).enumerate() {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
            continue;
        };
        match t.bends.get(k).copied().unwrap_or(Bend2::Straight) {
            Bend2::Straight => segs.push((a, b, 0.0)),
            bend => {
                let mut chords = Vec::new();
                let arc = Track {
                    pts: vec![a, b],
                    bends: vec![bend],
                };
                crate::zlevel::segments(&arc, &mut chords);
                segs.extend(chords.into_iter().map(|(a, b)| (a, b, CHORD_TOL)));
            }
        }
    }
    segs
}

impl Cut {
    fn new(reach: f64, cell: f64) -> Cut {
        Cut {
            reach,
            cell: cell.max(reach),
            segs: Vec::new(),
            grid: BTreeMap::new(),
        }
    }

    /// The cells a segment is filed under: those within two of its points a cell apart, which
    /// hold every point within the reach of it (each such point lies at most a cell and a half
    /// from one of them along each axis).
    fn filed(&self, a: Vec2, b: Vec2) -> Vec<(i64, i64)> {
        cells_along(a, b, self.cell, 2)
    }

    /// A mark to [`Cut::rollback`] to.
    fn mark(&self) -> usize {
        self.segs.len()
    }

    /// Forgets the moves added since `mark`.
    fn rollback(&mut self, mark: usize) {
        while self.segs.len() > mark {
            let Some((a, b, _)) = self.segs.pop() else {
                break;
            };
            let i = self.segs.len() as u32;
            for c in self.filed(a, b) {
                if let Some(v) = self.grid.get_mut(&c)
                    && v.last() == Some(&i)
                {
                    v.pop();
                }
            }
        }
    }

    fn add_seg(&mut self, a: Vec2, b: Vec2, less: f64) {
        let i = self.segs.len() as u32;
        self.segs.push((a, b, self.reach - less));
        for c in self.filed(a, b) {
            self.grid.entry(c).or_default().push(i);
        }
    }

    fn add(&mut self, t: &Track) {
        for (a, b, less) in pieces(t) {
            self.add_seg(a, b, less);
        }
    }

    /// Whether every move of `t` lies within the reach of what was cut before `t`; its own moves
    /// never count for each other, so a track of moves shorter than the reach cannot cover
    /// itself. The moves are added when all pass (a caller that adds more and then gives up
    /// rolls back).
    fn take(&mut self, t: &Track) -> bool {
        let moves = pieces(t);
        if !moves.iter().all(|&(a, b, less)| self.covers(a, b, less)) {
            return false;
        }
        for (a, b, less) in moves {
            self.add_seg(a, b, less);
        }
        true
    }

    /// Whether every point of the segment `a`–`b` lies within the reach (less `less`) of a cut
    /// move.
    fn covers(&self, a: Vec2, b: Vec2, less: f64) -> bool {
        let d = b - a;
        // The cells along the move (and round each of its points a cell apart, which hold
        // every cell it passes through): every move within reach is filed there.
        let mut ids: Vec<u32> = Vec::new();
        for c in cells_along(a, b, self.cell, 1) {
            if let Some(v) = self.grid.get(&c) {
                ids.extend_from_slice(v);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        let near = ids.iter().filter_map(|&i| self.segs.get(i as usize));
        if d.length() <= EPS {
            return near
                .clone()
                .any(|&(c, e, r)| super::seg_dist(a, c, e) <= r - less);
        }
        let mut spans: Vec<(f64, f64)> = near
            .filter_map(|&(c, e, r)| capsule_span(a, d, c, e, r - less))
            .collect();
        spans.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut to = 0.0;
        for (lo, hi) in spans {
            if lo > to + EPS {
                return false;
            }
            to = f64::max(to, hi);
            if to >= 1.0 - EPS {
                return true;
            }
        }
        to >= 1.0 - EPS
    }
}

/// The values of `t` in [0, 1] with `lo <= f + t·g <= hi`.
fn slab(f: f64, g: f64, lo: f64, hi: f64) -> Option<(f64, f64)> {
    if g.abs() <= EPS {
        return (f >= lo && f <= hi).then_some((0.0, 1.0));
    }
    let (t0, t1) = ((lo - f) / g, (hi - f) / g);
    let (t0, t1) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
    let (t0, t1) = (t0.max(0.0), t1.min(1.0));
    (t0 <= t1).then_some((t0, t1))
}

/// The values of `t` in [0, 1] with `a + t·d` within `r` of the point `q`.
fn disc_span(a: Vec2, d: Vec2, q: Vec2, r: f64) -> Option<(f64, f64)> {
    let w = a - q;
    let (qa, qb, qc) = (d.dot(d), 2.0 * d.dot(w), w.dot(w) - r * r);
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 || qa <= 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let (t0, t1) = ((-qb - s) / (2.0 * qa), (-qb + s) / (2.0 * qa));
    let (t0, t1) = (t0.max(0.0), t1.min(1.0));
    (t0 <= t1).then_some((t0, t1))
}

/// The values of `t` in [0, 1] with `a + t·d` within `r` of the segment `c`–`e`: one interval,
/// as the points within `r` of a segment form a convex set (two discs and the band between).
fn capsule_span(a: Vec2, d: Vec2, c: Vec2, e: Vec2, r: f64) -> Option<(f64, f64)> {
    let mut parts = vec![disc_span(a, d, c, r), disc_span(a, d, e, r)];
    let s = e - c;
    let len = s.length();
    if len > EPS {
        let u = s * (1.0 / len);
        let v = u.perp();
        let w = a - c;
        let band = slab(w.dot(u), d.dot(u), 0.0, len).and_then(|(t0, t1)| {
            slab(w.dot(v), d.dot(v), -r, r).and_then(|(s0, s1)| {
                let (lo, hi) = (t0.max(s0), t1.min(s1));
                (lo <= hi).then_some((lo, hi))
            })
        });
        parts.push(band);
    }
    parts
        .into_iter()
        .flatten()
        .reduce(|p, q| (p.0.min(q.0), p.1.max(q.1)))
}

/// The point of the move `k` of `t` nearest to `p`, with its distance.
fn nearest_on_move(t: &Track, k: usize, p: Vec2) -> Option<(f64, Vec2)> {
    let (&a, &b) = (t.pts.get(k)?, t.pts.get(k + 1)?);
    let q = match t.bends.get(k).copied().unwrap_or(Bend2::Straight) {
        Bend2::Straight => {
            let d = b - a;
            let dd = d.dot(d);
            let s = if dd > 0.0 {
                ((p - a).dot(d) / dd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            a + d * s
        }
        Bend2::Arc { center, ccw } => {
            let angle = |v: Vec2| m::atan2(v.y, v.x);
            let turn = |from: f64, to: f64| {
                if ccw { to - from } else { from - to }.rem_euclid(2.0 * m::PI)
            };
            let a0 = angle(a - center);
            let sweep = turn(a0, angle(b - center));
            let rp = p - center;
            let r = (a - center).length();
            if rp.length() > EPS && turn(a0, angle(rp)) <= sweep {
                center + rp * (r / rp.length())
            } else if (p - a).length() <= (p - b).length() {
                a
            } else {
                b
            }
        }
    };
    Some(((q - p).length(), q))
}

/// The point of `t` nearest to `p`: its distance, the move it lies on and the point.
fn nearest_on(t: &Track, p: Vec2) -> Option<(f64, usize, Vec2)> {
    (0..t.pts.len().saturating_sub(1))
        .filter_map(|k| nearest_on_move(t, k, p).map(|(d, q)| (d, k, q)))
        .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
}

/// The closed track `t` started at `q`, a point of its move `k`.
fn started_at(t: &Track, k: usize, q: Vec2) -> Track {
    let (Some(&a), Some(&b)) = (t.pts.get(k), t.pts.get(k + 1)) else {
        return t.clone();
    };
    if (q - a).length() <= EPS {
        return t.rotated(k);
    }
    if (q - b).length() <= EPS {
        return t.rotated(k + 1);
    }
    // Split move k at q (an arc's two parts keep its centre and sense), then turn.
    let bend = t.bends.get(k).copied().unwrap_or(Bend2::Straight);
    let mut split = t.clone();
    split.pts.insert(k + 1, q);
    if split.bends.len() > k {
        split.bends.insert(k, bend);
    }
    split.rotated(k + 1)
}

/// A straight track backwards.
fn reversed(t: &Track) -> Track {
    Track::lines(t.pts.iter().rev().copied().collect())
}

/// How a pass may be started.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Start {
    /// At its start.
    First,
    /// Backwards from its end (a straight open pass).
    Last,
    /// A pass of rings ([`rings_of`]) at a point `q` of its first ring's move `k`.
    At(usize, Vec2),
}

/// The zone a level's passes stay in, for testing joins.
pub(crate) struct Zone<'a> {
    pub regions: &'a [Region],
    pub edges: &'a Edges,
    /// The zone's boundaries, linearised (each closed, its first point repeated).
    pub rings: Vec<&'a [Vec2]>,
}

impl Zone<'_> {
    /// Whether the straight move `p`–`s` stays inside the zone (its boundary included): no edge
    /// crosses it properly, and each stretch of it between the edges' corners it passes through
    /// lies inside or runs along an edge (its midpoint does).
    fn straight(&self, p: Vec2, s: Vec2) -> bool {
        let d = s - p;
        let len = d.length();
        if len <= EPS {
            return true;
        }
        let mut ts = vec![0.0, 1.0];
        for &(c, e) in &self.edges.0 {
            let f = e - c;
            let tol = EPS * len * f.length();
            let (o1, o2) = (d.cross(c - p), d.cross(e - p));
            let (o3, o4) = (f.cross(p - c), f.cross(s - c));
            if ((o1 > tol && o2 < -tol) || (o1 < -tol && o2 > tol))
                && ((o3 > tol && o4 < -tol) || (o3 < -tol && o4 > tol))
            {
                return false;
            }
            for v in [c, e] {
                if super::seg_dist(v, p, s) <= ON_RING {
                    ts.push(((v - p).dot(d) / (len * len)).clamp(0.0, 1.0));
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.windows(2).all(|w| {
            let (Some(&t0), Some(&t1)) = (w.first(), w.get(1)) else {
                return true;
            };
            if t1 - t0 <= EPS {
                return true;
            }
            let m = p + d * ((t0 + t1) * 0.5);
            self.edges.room(m) <= ON_RING || self.regions.iter().any(|z| z.contains(m))
        })
    }

    /// The point of a boundary's linearisation nearest to `p`, where `p` lies within
    /// [`LINEARIZE_TOL`] of it: a point on a boundary's exact arc (a finishing pass started
    /// there) lies that close to the edges the boundary is measured on.
    fn snap(&self, p: Vec2) -> Option<Vec2> {
        self.rings
            .iter()
            .filter_map(|lin| super::nearest(lin, p))
            .filter(|n| n.0 <= LINEARIZE_TOL)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|n| n.2)
    }

    /// The way from `p` to `s` inside the zone, the points between them: straight, or along a
    /// boundary both lie on (each first moved onto the boundary's edges where it lies on its
    /// exact curve).
    fn way(&self, p: Vec2, s: Vec2) -> Option<Vec<Vec2>> {
        if self.straight(p, s) {
            return Some(Vec::new());
        }
        let (p1, s1) = (self.snap(p)?, self.snap(s)?);
        let mut via = Vec::new();
        let push = |q: Vec2, via: &mut Vec<Vec2>| {
            if (q - p).length() > EPS && (q - s).length() > EPS {
                via.push(q);
            }
        };
        push(p1, &mut via);
        if !self.straight(p1, s1) {
            let (_, round) = self.rings.iter().find_map(|lin| along_ring(lin, p1, s1))?;
            for q in round {
                push(q, &mut via);
            }
        }
        push(s1, &mut via);
        Some(via)
    }
}

/// Where a closed pass goes into a chain as a detour: the length of the way out, the chain, the
/// chain's point it leaves from, and the ring's point and the move it lies on.
type Detour = (f64, usize, usize, Vec2, usize);

/// A pass of the level: its track, and its rings where it is made of rings ([`rings_of`]).
struct Pass {
    track: Track,
    rings: Option<Vec<Track>>,
}

/// The passes of one level joined into chains (module note), each with the index of the pass
/// it starts with: `over` is the stepover (mm), `reversible` whether a straight open pass may
/// run backwards (zigzag). `Err` when `cancel` is set.
pub(super) fn join(
    paths: Vec<Track>,
    zone: &Zone,
    over: f64,
    reversible: bool,
    cancel: &Cancel,
) -> Result<Vec<(Track, usize)>, Cancelled> {
    let reach = over;
    if paths.len() < 2 || reach.is_nan() || reach <= CHORD_TOL {
        return Ok(paths.into_iter().enumerate().map(|(i, t)| (t, i)).collect());
    }
    // The grid's cells grow with the passes' length, so that filing every segment under the
    // cells along it stays within the pocket's point cap (25 cells round each point).
    let length: f64 = paths
        .iter()
        .flat_map(pieces)
        .map(|(a, b, _)| (b - a).length())
        .sum();
    let cell = reach.max(25.0 * length / super::MAX_POINTS as f64);
    let mut left: Vec<Option<Pass>> = paths
        .into_iter()
        .map(|track| {
            let rings = rings_of(&track);
            Some(Pass { track, rings })
        })
        .collect();
    let mut out: Vec<(Track, usize)> = Vec::new();
    // Chains start with the passes that are not closed, in their order, and join only those:
    // a closed pass (a finishing ring, a ring an offset leaves in a corner) is cut after every
    // open pass of the level, as it was before the joins, so that it cleans up instead of
    // cutting beside stock the open passes have not cleared yet.
    while let Some(i) = left
        .iter()
        .position(|t| t.as_ref().is_some_and(|t| !t.track.is_closed()))
    {
        let Some(first) = left.get_mut(i).and_then(Option::take) else {
            break;
        };
        let chain = grow(
            first.track,
            &mut left,
            zone,
            reach,
            cell,
            reversible,
            false,
            cancel,
        )?;
        out.push((chain, i));
    }
    // The closed passes continue the last chain where they can.
    if let Some((last, _)) = out.last_mut() {
        let chain = std::mem::take(last);
        *last = grow(
            chain, &mut left, zone, reach, cell, reversible, true, cancel,
        )?;
    }
    // A closed pass left goes into the chain that passes nearest to it: out from the chain's
    // point nearest to it and back to that point, where the chain has cut the way there and
    // round the ring.
    let mut best: Vec<Option<Detour>> = vec![None; left.len()];
    for (c, (chain, _)) in out.iter().enumerate() {
        detours(chain, c, &left, &mut best, zone, reach, cell, cancel)?;
    }
    let mut inserts: Vec<(usize, usize, usize, Vec2, usize)> = best
        .iter()
        .enumerate()
        .filter_map(|(j, b)| b.map(|(_, c, k, q, m)| (c, k, j, q, m)))
        .collect();
    // From the last point of each chain back, so the points before stay where they were.
    inserts.sort_by(|x, y| x.0.cmp(&y.0).then(y.1.cmp(&x.1)).then(x.2.cmp(&y.2)));
    for (c, k, j, q, m) in inserts {
        let (Some((chain, _)), Some(slot)) = (out.get_mut(c), left.get_mut(j)) else {
            continue;
        };
        let Some(pass) = slot.take() else { continue };
        let ring = started_at(&pass.track, m, q);
        let mut with = Track {
            pts: chain.pts.get(..=k).unwrap_or_default().to_vec(),
            bends: chain.bends.get(..k).unwrap_or_default().to_vec(),
        };
        let back = with.last();
        with.append(&ring);
        if let Some(back) = back {
            with.line_to(back);
        }
        with.pts.extend(chain.pts.get(k + 1..).unwrap_or_default());
        with.bends.extend(chain.bends.get(k..).unwrap_or_default());
        *chain = with;
    }
    // The rest start chains of their own.
    while let Some(i) = left.iter().position(Option::is_some) {
        let Some(first) = left.get_mut(i).and_then(Option::take) else {
            break;
        };
        let chain = grow(
            first.track,
            &mut left,
            zone,
            reach,
            cell,
            reversible,
            true,
            cancel,
        )?;
        out.push((chain, i));
    }
    Ok(out)
}

/// The chain that starts with `first`, each next pass joined onto its end (module note) and
/// taken out of `left`, nearest first, until none can be; closed passes only with `closed`.
#[allow(clippy::too_many_arguments)]
fn grow(
    first: Track,
    left: &mut [Option<Pass>],
    zone: &Zone,
    reach: f64,
    cell: f64,
    reversible: bool,
    closed: bool,
    cancel: &Cancel,
) -> Result<Track, Cancelled> {
    let mut chain = first;
    let mut cut = Cut::new(reach, cell);
    cut.add(&chain);
    while let Some(p) = chain.last() {
        cancel.check()?;
        // Every way to start every remaining pass, nearest first.
        let mut starts: Vec<(f64, usize, Start, Vec2)> = Vec::new();
        for (j, pass) in left.iter().enumerate() {
            let Some(pass) = pass else { continue };
            if !closed && pass.track.is_closed() {
                continue;
            }
            if let Some(first) = pass.rings.as_ref().and_then(|r| r.first()) {
                if let Some((d, k, q)) = nearest_on(first, p) {
                    starts.push((d, j, Start::At(k, q), q));
                }
                continue;
            }
            let t = &pass.track;
            if let Some(s) = t.first() {
                starts.push(((s - p).length(), j, Start::First, s));
            }
            let straight = t.bends.iter().all(|b| *b == Bend2::Straight);
            if reversible
                && straight
                && let Some(s) = t.last()
            {
                starts.push(((s - p).length(), j, Start::Last, s));
            }
        }
        starts.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let mut found = None;
        for (_, j, how, s) in starts {
            let Some(pass) = left.get(j).and_then(Option::as_ref) else {
                continue;
            };
            let Some(via) = zone.way(p, s) else { continue };
            let mut link = Track::lines(std::iter::once(p).chain(via).collect());
            link.line_to(s);
            // The way there lies within reach of what is cut before it.
            let mark = cut.mark();
            let next = if cut.take(&link) {
                match how {
                    Start::First => Some(pass.track.clone()),
                    Start::Last => Some(reversed(&pass.track)),
                    Start::At(k, q) => pass
                        .rings
                        .as_ref()
                        .and_then(|r| rebuilt(r, k, q, zone, &mut cut)),
                }
            } else {
                None
            };
            match next {
                Some(next) => {
                    cut.add(&next);
                    found = Some((j, link, next));
                    break;
                }
                None => cut.rollback(mark),
            }
        }
        let Some((j, link, next)) = found else {
            break;
        };
        if let Some(slot) = left.get_mut(j) {
            *slot = None;
        }
        chain.append(&link);
        chain.append(&next);
    }
    Ok(chain)
}

/// For each closed pass left, the best place to go into `chain` (number `c`) as a detour, kept
/// in `best` where it is nearer than the best so far: the length of the way out, the chain, the
/// chain's point `k` it leaves from, and the ring's point `q` on its move `m` it starts at. The
/// way out stays in the zone and, with every move of the ring, within the reach of what the
/// chain has cut up to there.
#[allow(clippy::too_many_arguments)]
fn detours(
    chain: &Track,
    c: usize,
    left: &[Option<Pass>],
    best: &mut [Option<Detour>],
    zone: &Zone,
    reach: f64,
    cell: f64,
    cancel: &Cancel,
) -> Result<(), Cancelled> {
    let rings: Vec<(usize, &Track)> = left
        .iter()
        .enumerate()
        .filter_map(|(j, p)| p.as_ref().map(|p| (j, &p.track)))
        .filter(|(_, t)| t.is_closed())
        .collect();
    if rings.is_empty() {
        return Ok(());
    }
    let mut cut = Cut::new(reach, cell);
    for (k, &p) in chain.pts.iter().enumerate() {
        cancel.check()?;
        if k > 0
            && let Some(&a) = chain.pts.get(k - 1)
        {
            let bend = chain.bends.get(k - 1).copied().unwrap_or(Bend2::Straight);
            cut.add(&Track {
                pts: vec![a, p],
                bends: vec![bend],
            });
        }
        for &(j, ring) in &rings {
            let Some((d, m, q)) = nearest_on(ring, p) else {
                continue;
            };
            let Some(slot) = best.get_mut(j) else {
                continue;
            };
            if slot.is_some_and(|b| b.0 <= d) || !zone.straight(p, q) {
                continue;
            }
            let mark = cut.mark();
            if cut.take(&Track::lines(vec![p, q])) && cut.take(&started_at(ring, m, q)) {
                *slot = Some((d, c, k, q, m));
            }
            cut.rollback(mark);
        }
    }
    Ok(())
}

/// A pass made of closed rings, each joined to the next by a straight move from its end (a
/// finishing ring, an offset spiral): its rings, else `None`.
fn rings_of(t: &Track) -> Option<Vec<Track>> {
    // A closed pass is one ring, whatever points it passes twice (a corner detour, `zlevel`).
    if t.is_closed() {
        return Some(vec![t.clone()]);
    }
    let mut rings = Vec::new();
    let mut start = 0;
    let n = t.pts.len();
    while start + 1 < n {
        let p0 = *t.pts.get(start)?;
        let end = (start + 1..n).find(|&k| t.pts.get(k) == Some(&p0))?;
        let ring = Track {
            pts: t.pts.get(start..=end)?.to_vec(),
            bends: t.bends.get(start..end)?.to_vec(),
        };
        if !ring.is_closed() {
            return None;
        }
        rings.push(ring);
        if end + 1 == n {
            return Some(rings);
        }
        // The move to the next ring is straight.
        if t.bends.get(end).is_some_and(|b| *b != Bend2::Straight) {
            return None;
        }
        start = end + 1;
    }
    None
}

/// The rings started at `q` on move `k` of the first, each next one entered at its point nearest
/// to where the one before ends by a straight move inside the zone within the reach of what is
/// cut (the rings before it included); `None` where such a move fails. The rings' moves are
/// added to `cut` only to check the moves between them: the caller rolls back to before them
/// and adds the result.
fn rebuilt(rings: &[Track], k: usize, q: Vec2, zone: &Zone, cut: &mut Cut) -> Option<Track> {
    let mark = cut.mark();
    let mut rings = rings.iter();
    let mut out = started_at(rings.next()?, k, q);
    cut.add(&out);
    let mut ok = true;
    for r in rings {
        let (Some(p), Some((_, k, q))) = (out.last(), out.last().and_then(|p| nearest_on(r, p)))
        else {
            ok = false;
            break;
        };
        if !zone.straight(p, q) || !cut.covers(p, q, 0.0) {
            ok = false;
            break;
        }
        let next = started_at(r, k, q);
        cut.add(&Track::lines(vec![p, q]));
        cut.add(&next);
        out.append(&next);
    }
    cut.rollback(mark);
    ok.then_some(out)
}
