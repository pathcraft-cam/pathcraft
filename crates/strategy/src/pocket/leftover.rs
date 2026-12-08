//! Rest pocketing (`pocket.rest`): clear only the material the earlier operations of the setup
//! left inside the pocket's regions, level by level, with the pocket's own passes.
//!
//! Source: rest machining as the difference of the stock after the previous tool and the set the
//! new tool reaches, in mathematical morphology (J. Serra, "Image Analysis and Mathematical
//! Morphology", Academic Press 1982, ch. II: dilation, opening). The passes that clear each piece
//! are the pocket's offset or zigzag passes (M. Held, "On the Computational Geometry of Pocket
//! Machining", LNCS 500, Springer 1991, ch. 1–2).
//!
//! At a level z, with M the in-process material's section there (`material::InProcess`, which
//! holds the true section and at most [`TOL`] more), T the pocket's regions less `allowance_xy`
//! and Z the zone (where the tool centre may go, `pocket::zone`), for a tool of radius r:
//!
//! * the leftover is L = M ∩ T. Its opening by [`TOL`] keeps what is at least 2·TOL wide: the
//!   model's tolerance band along walls an earlier pass followed is at most TOL plus the wall
//!   margin wide, and goes; so do the thin tips where a leftover fillet meets a wall (less than
//!   2·TOL thick, at most the oracle's leftover limit). Pieces of the opening smaller than
//!   [`rest::MIN_AREA`](crate::rest::MIN_AREA) are crumbs, left uncut and reported. What stays is
//!   K;
//! * the tool centre clears C = Z ∩ (K ⊕ (r + o)): every centre of the zone whose disc comes
//!   within the overlap o ([`overlap`]) of K. A disc that touches K at all has its centre in C,
//!   so passes that cover C sweep every point of K the tool can reach (K ∩ (Z ⊕ r)), and run o
//!   beyond its edge, which also takes the tips the opening trimmed. C lies in Z, so the tool
//!   centre never leaves the zone;
//! * what the level leaves of L (the opening's residue and the crumbs, D = L − K) stands up to
//!   unknown heights, so the next levels' entries measure their material top against it
//!   ([`Level::clear_of`]).
//!
//! **Passes open in air** ([`open`]). A pass over C need not cut all along: in a corner, C's
//! outer edge is an arc on which the tool stays o away from K. A move of a pass is in air when
//! the tool's disc of the full radius r along it misses M, measured on M's boundary linearised
//! within [`LIN_TOL`] (added to r) and with the move's start outside M ([`Near::move_clear_of`];
//! an arc in pieces, each chord with its sagitta added). Crumbs and every other piece of M count,
//! however small. M holds the true section, so a disc that misses M misses the true material at
//! z; and the true section at z holds every point of the material above z (each cut removes
//! everything above its tip within its radius and the stock is a box: the sections only shrink
//! upwards, the argument of `pocket::Cleared`), so it misses all material from z up. The
//! setup's earlier operations are all M reads; this operation's own passes only remove more.
//! So an air move cuts nothing, and the whole column above any point of it is clear. That holds
//! only while the model takes every earlier tool's sweep as it cuts: after a tool with a shank
//! narrower than its cutter no air is claimed and every pass stays as it is.
//!
//! A closed pass is cut at its longest stretch of air moves and becomes open: it starts the
//! overlap o inside the stretch's end, in air, feeds into the material, runs round, and ends o
//! after the stretch's start, in air; the rest of the stretch goes. An open pass (offset rings
//! linked outwards, a zigzag) loses the air moves it starts and ends with, but for o next to the
//! first and last move in material; a zigzag of straight lines that starts in material and ends
//! in air is turned round first. A pass wholly in air goes. Everything dropped is in air, so
//! every point of K (and of D) the pass cut is still cut, by the same moves; what the level
//! leaves and reports is unchanged. A pass that starts in air enters with a feed down at its
//! start (`enters_material` false: never a ramp or helix, which a plunge into air does not
//! need) after a rapid to 1 mm above its level (`material_top` the level z, the highest material
//! that can stand under it). A pass with no air (a leftover with no cleared floor beside it) or
//! air only inside it keeps its entry from above.

use crate::rest;
use crate::track::Bend2;
use crate::track::Track;
use pathcraft_geom::Aabb2;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::difference;
use pathcraft_geom::m;
use pathcraft_geom::offset_loops;
use pathcraft_geom::regions_from_loops;

/// The tolerance (mm) of the in-process material's sections a rest pocket reads, and the radius
/// of the opening that drops the model's tolerance band.
pub const TOL: f64 = 0.01;
/// The most overlap (mm) passes run beyond the leftover's edge.
pub const MAX_OVERLAP: f64 = 0.5;
/// How closely (mm) the leftover's boundaries are linearised to measure entries against them.
const LIN_TOL: f64 = 1e-4;
/// The most points of one level's linearised leftover.
const MAX_LIN_POINTS: usize = 2_000_000;

/// How far (mm) a rest pass of a tool of diameter `d` runs beyond the edge of the leftover: a
/// tenth of the diameter, at most [`MAX_OVERLAP`] (and so at most the stepover's scale: a pass
/// grows the cleared area by no more than a fifth of its radius).
pub fn overlap(d: f64) -> f64 {
    (0.1 * d).min(MAX_OVERLAP)
}

/// What a rest pocket does at one level of one region.
#[derive(Debug, Clone, Default)]
pub struct Level {
    /// The pieces of the tool-centre area C to clear, each inside the zone.
    pub pieces: Vec<Region>,
    /// The crumbs left uncut: a point of each and its area (mm²).
    pub crumbs: Vec<(Vec2, f64)>,
    /// What the level leaves of the leftover (D).
    left: Near,
    /// The material's section M at the level, within the zone's box grown by the tool radius
    /// and [`AIR_MARGIN`]: what the passes of the level are measured against for air.
    pub air: Near,
}

impl Level {
    /// Whether no leftover this level leaves comes closer than `reach` (mm) to `p`: no point of
    /// D lies inside the disc of radius `reach` around `p` (measured on D's boundary,
    /// linearised within [`LIN_TOL`], which the test adds to `reach`).
    pub fn clear_of(&self, p: Vec2, reach: f64) -> bool {
        self.left.clear_of(p, reach)
    }
}

/// How far (mm) beyond the tool radius the material around the zone is kept for the air test:
/// every tool centre lies in the zone, so material farther out never meets the tool, and the
/// clipping's own edges lie at least this far beyond its reach.
const AIR_MARGIN: f64 = 1.0;

/// A set of regions with its boundary linearised within [`LIN_TOL`], to measure how close a
/// point or a move of the tool centre comes to it.
#[derive(Debug, Clone, Default)]
pub struct Near {
    edges: Vec<(Vec2, Vec2)>,
    regions: Vec<Region>,
    bbox: Option<Aabb2>,
}

impl Near {
    /// The set `regions`, its boundary linearised within [`LIN_TOL`] out of `budget` points.
    pub(super) fn new(regions: Vec<Region>, budget: &mut usize) -> Result<Near, GeomError> {
        let mut edges = Vec::new();
        for b in regions
            .iter()
            .flat_map(|z| std::iter::once(z.outer()).chain(z.holes()))
        {
            let pts = b.linearize(LIN_TOL, *budget)?;
            *budget = budget.saturating_sub(pts.len());
            let n = pts.len();
            for i in 0..n {
                if let (Some(&a), Some(&c)) = (pts.get(i), pts.get((i + 1) % n)) {
                    edges.push((a, c));
                }
            }
        }
        let bbox = regions.iter().map(Region::bbox).reduce(Aabb2::union);
        Ok(Near {
            edges,
            regions,
            bbox,
        })
    }

    /// Whether no point of the set comes closer than `reach` (mm) to `p`.
    pub fn clear_of(&self, p: Vec2, reach: f64) -> bool {
        self.move_clear_of(p, p, reach)
    }

    /// Whether no point of the set comes closer than `reach` (mm) to the straight move from `a`
    /// to `b`: `a` lies outside the set and no edge of its linearised boundary comes within
    /// `reach` plus [`LIN_TOL`] of the move. Then the move never crosses the true boundary (it
    /// stays at least `reach` from it), so no point of it lies in the set, and every point of
    /// the set is at least `reach` away.
    pub fn move_clear_of(&self, a: Vec2, b: Vec2, reach: f64) -> bool {
        let Some(bb) = self.bbox else {
            return true;
        };
        let reach = reach + LIN_TOL;
        let (lo, hi) = (
            Vec2::new(a.x.min(b.x), a.y.min(b.y)),
            Vec2::new(a.x.max(b.x), a.y.max(b.y)),
        );
        if hi.x < bb.min.x - reach
            || lo.x > bb.max.x + reach
            || hi.y < bb.min.y - reach
            || lo.y > bb.max.y + reach
        {
            return true;
        }
        if self.regions.iter().any(|r| r.contains(a)) {
            return false;
        }
        self.edges.iter().all(|&(c, d)| {
            // An edge whose box lies `reach` beyond the move's is far enough.
            c.x.max(d.x) < lo.x - reach
                || c.x.min(d.x) > hi.x + reach
                || c.y.max(d.y) < lo.y - reach
                || c.y.min(d.y) > hi.y + reach
                || seg_seg_dist(a, b, c, d) >= reach
        })
    }
}

/// The distance between segments `ab` and `cd`: 0 where they meet, else the least distance from
/// an end of one to the other.
fn seg_seg_dist(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    let side = |p: Vec2, q: Vec2, x: Vec2| (q - p).cross(x - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return 0.0;
    }
    super::seg_dist(a, c, d)
        .min(super::seg_dist(b, c, d))
        .min(super::seg_dist(c, a, b))
        .min(super::seg_dist(d, a, b))
}

/// The points of `a` that are also in `b`: a − (a − b).
pub(super) fn intersect(a: &[Region], b: &[Region]) -> Result<Vec<Region>, GeomError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    let outside = difference(a, b, OffsetLimits::default())?;
    difference(a, &outside, OffsetLimits::default())
}

/// The regions `set` grown by `r` (mm), merged where they meet.
pub(super) fn grow(set: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    let boundaries: Vec<Polyline> = set
        .iter()
        .flat_map(|z| std::iter::once(z.outer()).chain(z.holes()).cloned())
        .collect();
    if boundaries.is_empty() {
        return Ok(Vec::new());
    }
    // Every boundary has its region on the left: growing moves them to the right.
    regions_from_loops(&offset_loops(&boundaries, -r, OffsetLimits::default())?)
}

/// The rest pocket's work at one level: `target` is the region less the allowance, `zone` where
/// the tool centre may go, `material` the in-process section at the level (tolerance [`TOL`]),
/// `r` the tool radius and `o` the overlap.
pub fn level(
    target: &[Region],
    zone: &[Region],
    material: &[Region],
    r: f64,
    o: f64,
) -> Result<Level, GeomError> {
    let leftover = intersect(target, material)?;
    if leftover.is_empty() {
        return Ok(Level::default());
    }
    let mut keep = Vec::new();
    let mut crumbs = Vec::new();
    for piece in rest::opening(&leftover, TOL)? {
        let area = piece.area();
        if area >= rest::MIN_AREA {
            keep.push(piece);
        } else if area > 0.0 {
            let bb = piece.bbox();
            crumbs.push(((bb.min + bb.max) * 0.5, area));
        }
    }
    let left = difference(&leftover, &keep, OffsetLimits::default())?;
    let mut budget = MAX_LIN_POINTS;
    let left = Near::new(left, &mut budget)?;
    let (pieces, air) = if keep.is_empty() {
        (Vec::new(), Near::default())
    } else {
        let pieces = intersect(zone, &grow(&keep, r + o)?)?;
        let air = match zone.iter().map(Region::bbox).reduce(Aabb2::union) {
            Some(bb) => {
                let m = Vec2::new(r + AIR_MARGIN, r + AIR_MARGIN);
                let frame = super::rect(bb.min - m, bb.max + m)?;
                Near::new(intersect(material, &[frame])?, &mut budget)?
            }
            None => Near::default(),
        };
        (pieces, air)
    };
    Ok(Level {
        pieces,
        crumbs,
        left,
        air,
    })
}

/// What [`open`] makes of a rest pass.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Opened {
    /// No move of the pass is in air, or none that can open it: it stays as it is.
    Kept,
    /// The pass with its air dropped; `from_air` when it starts in air.
    Open { track: Track, from_air: bool },
    /// Every move of the pass is in air: it cuts nothing.
    Gone,
}

/// The largest turn (radians) of one piece an arc move is measured in for air: a piece's chord
/// stays within its sagitta R·(1 − cos(θ/2)) of it, about 2 % of R.
const AIR_ARC_STEP: f64 = m::PI / 8.0;

/// One move of a pass: its ends, shape, length and whether it is in air.
#[derive(Debug, Clone, Copy)]
struct Mv {
    a: Vec2,
    b: Vec2,
    bend: Bend2,
    len: f64,
    air: bool,
}

/// An arc move's radius, start angle and signed turn (positive counter-clockwise).
fn arc_of(a: Vec2, b: Vec2, center: Vec2, ccw: bool) -> (f64, f64, f64) {
    let (r0, r1) = (a - center, b - center);
    let (a0, a1) = (m::atan2(r0.y, r0.x), m::atan2(r1.y, r1.x));
    let tau = 2.0 * m::PI;
    let sweep = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(tau);
    (r0.length(), a0, if ccw { sweep } else { -sweep })
}

impl Mv {
    fn new(a: Vec2, b: Vec2, bend: Bend2, air: &Near, r: f64) -> Mv {
        let (len, air) = match bend {
            Bend2::Straight => ((b - a).length(), air.move_clear_of(a, b, r)),
            Bend2::Arc { center, ccw } => {
                let (rad, a0, turn) = arc_of(a, b, center, ccw);
                let pieces = (turn.abs() / AIR_ARC_STEP).ceil().clamp(1.0, 64.0) as usize;
                let step = turn / pieces as f64;
                let sag = rad * (1.0 - m::cos(step.abs() / 2.0));
                let at = |k: usize| {
                    let t = a0 + step * k as f64;
                    center + Vec2::new(m::cos(t), m::sin(t)) * rad
                };
                // The pieces' ends on the circle (the move's own ends exactly); every point of
                // the arc lies within `sag` of its piece's chord.
                let end = |k: usize| match k {
                    0 => a,
                    k if k == pieces => b,
                    k => at(k),
                };
                let clear = (0..pieces).all(|k| air.move_clear_of(end(k), end(k + 1), r + sag));
                (rad * turn.abs(), clear)
            }
        };
        Mv {
            a,
            b,
            bend,
            len,
            air,
        }
    }

    /// The point `s` (mm) along the move, `s` from 0 to its length.
    fn at(&self, s: f64) -> Vec2 {
        if s <= 0.0 {
            return self.a;
        }
        if s >= self.len {
            return self.b;
        }
        match self.bend {
            Bend2::Straight => self.a + (self.b - self.a) * (s / self.len),
            Bend2::Arc { center, ccw } => {
                let (rad, a0, turn) = arc_of(self.a, self.b, center, ccw);
                let t = a0 + turn.signum() * s / rad;
                center + Vec2::new(m::cos(t), m::sin(t)) * rad
            }
        }
    }

    /// The move the other way round.
    fn reversed(self) -> Mv {
        let bend = match self.bend {
            Bend2::Straight => Bend2::Straight,
            Bend2::Arc { center, ccw } => Bend2::Arc { center, ccw: !ccw },
        };
        Mv {
            a: self.b,
            b: self.a,
            bend,
            ..self
        }
    }
}

/// Appends the part of `mv` from `s0` to `s1` (mm along it) to `out`, which ends at its start.
fn push_part(out: &mut Track, mv: &Mv, s0: f64, s1: f64) {
    let p0 = mv.at(s0);
    if out.pts.is_empty() {
        out.pts.push(p0);
    }
    if s1 - s0 <= 1e-9 {
        return;
    }
    let p1 = mv.at(s1);
    // A part too short for an arc is a straight move (as `Track` makes them).
    let bend = if (p1 - p0).length() <= 1e-6 {
        Bend2::Straight
    } else {
        mv.bend
    };
    out.pts.push(p1);
    out.bends.push(bend);
}

/// Appends the last `d` (mm) of the moves `seq` to `out`.
fn push_tail(out: &mut Track, seq: &[Mv], d: f64) {
    let total: f64 = seq.iter().map(|m| m.len).sum();
    let mut from = total - d;
    for mv in seq {
        if from < mv.len {
            push_part(out, mv, from.max(0.0), mv.len);
        }
        from -= mv.len;
    }
}

/// Appends the first `d` (mm) of the moves `seq` to `out`.
fn push_head(out: &mut Track, seq: &[Mv], d: f64) {
    let mut left = d;
    for mv in seq {
        if left <= 0.0 {
            break;
        }
        push_part(out, mv, 0.0, left.min(mv.len));
        left -= mv.len;
    }
}

/// A rest pass `track` opened where its tool misses the material: a move is in air when the
/// tool's disc of radius `r` along it misses `air`, the material's section at the level
/// ([`Near::move_clear_of`]; an arc move in pieces of at most [`AIR_ARC_STEP`], each chord
/// measured with its sagitta added to `r`).
///
/// * A closed pass is cut at its longest stretch of air moves (the first on ties): it starts
///   `lead` (mm) before the stretch's end, runs round through every other move, and ends `lead`
///   after the stretch's start, each at most half the stretch. The rest of the stretch goes.
/// * An open pass loses the air moves it starts and ends with, but for `lead` (at most what
///   there is) next to its first and last move that is not in air. With `may_reverse` (a zigzag
///   of straight lines, which cuts both ways), a pass that ends in air but starts in material
///   is first turned round, so that it starts in air.
///
/// Every move kept is a move of the pass or a part of one, in the same order and direction (or
/// all reversed), and every move dropped, or part of one, is in air: its disc misses the
/// material, so it cuts nothing there. The start lies on an air move when `from_air`.
pub(crate) fn open(track: &Track, air: &Near, r: f64, lead: f64, may_reverse: bool) -> Opened {
    let mut mv: Vec<Mv> = track
        .pts
        .windows(2)
        .zip(&track.bends)
        .map(|(w, &bend)| match w {
            [a, b] => Mv::new(*a, *b, bend, air, r),
            _ => Mv::new(Vec2::ZERO, Vec2::ZERO, bend, air, r),
        })
        .collect();
    if mv.is_empty() || mv.iter().all(|m| !m.air) {
        return Opened::Kept;
    }
    if mv.iter().all(|m| m.air) {
        return Opened::Gone;
    }
    let mut out = Track::default();
    if track.is_closed() {
        // Turned to start on a move in material, so that no stretch of air wraps round.
        let Some(k0) = mv.iter().position(|m| !m.air) else {
            return Opened::Kept;
        };
        mv.rotate_left(k0);
        let mut best: Option<(usize, usize, f64)> = None;
        let mut k = 0;
        while k < mv.len() {
            if !mv.get(k).is_some_and(|m| m.air) {
                k += 1;
                continue;
            }
            let s = k;
            let mut len = 0.0;
            while let Some(m) = mv.get(k).filter(|m| m.air) {
                len += m.len;
                k += 1;
            }
            if best.is_none_or(|(_, _, l)| len > l) {
                best = Some((s, k, len));
            }
        }
        let Some((s, e, len)) = best else {
            return Opened::Kept;
        };
        let d = lead.min(len / 2.0);
        let (Some(stretch), Some(after), Some(before)) = (mv.get(s..e), mv.get(e..), mv.get(..s))
        else {
            return Opened::Kept;
        };
        push_tail(&mut out, stretch, d);
        for m in after.iter().chain(before) {
            push_part(&mut out, m, 0.0, m.len);
        }
        push_head(&mut out, stretch, d);
        return Opened::Open {
            track: out,
            from_air: true,
        };
    }
    let straight = track.bends.iter().all(|b| *b == Bend2::Straight);
    if may_reverse
        && straight
        && mv.first().is_some_and(|m| !m.air)
        && mv.last().is_some_and(|m| m.air)
    {
        mv.reverse();
        for m in &mut mv {
            *m = m.reversed();
        }
    }
    let first = mv.iter().position(|m| !m.air).unwrap_or(0);
    let last = mv.iter().rposition(|m| !m.air).map_or(mv.len(), |k| k + 1);
    let (Some(head), Some(body), Some(tail)) =
        (mv.get(..first), mv.get(first..last), mv.get(last..))
    else {
        return Opened::Kept;
    };
    if head.is_empty() && tail.is_empty() {
        return Opened::Kept;
    }
    let len = |seq: &[Mv]| seq.iter().map(|m| m.len).sum::<f64>();
    push_tail(&mut out, head, lead.min(len(head)));
    for m in body {
        push_part(&mut out, m, 0.0, m.len);
    }
    push_head(&mut out, tail, lead.min(len(tail)));
    Opened::Open {
        track: out,
        from_air: !head.is_empty(),
    }
}
