//! V-carving's flat-bottom mode: the walls of a carving whose floor end mills clear, and the
//! floor material no tool reached.
//!
//! Source: the same cone geometry as the carving itself (module docs of [`super`]; H. Blum's
//! medial axis transform), and mathematical morphology for the floor (J. Serra, "Image Analysis
//! and Mathematical Morphology", Academic Press 1982, ch. II: erosion, dilation, opening).
//!
//! A carving with a flat floor F below the top has the depth min(F, (d − a) / tan θ) at a point
//! d from the outline (a: the radius of the bit's tip flat, θ its half angle). Its floor is the
//! region eroded by F·tan θ; the walls rise from the floor's edge to the outline. A start depth
//! S (module docs of [`super`]) moves the walls by S down and the floor's edge by S·tan θ out:
//! read F − S for F below wherever the walls are concerned (the offset curves by
//! a + (F − S)·tan θ, the floor region eroded by (F − S)·tan θ); the floor stays F deep.
//!
//! # The walls
//!
//! A cone with its tip F deep cuts the disc of radius c = a + F·tan θ out of the top plane. Take
//! a point p of the wall with the outline's nearest point f, and the maximal disc that touches
//! the outline at f, with centre m on the medial axis and radius r:
//!
//! - r ≤ c: the cone at m, h(r) deep, cuts p exactly. These are the parts of the axis where the
//!   bit fits at less than F ([`shallow`]): narrow strokes and the branches into every corner.
//! - r > c: the point q on the line from f to m, c from f, is c from the outline (its disc of
//!   radius c lies in the maximal disc and touches it at f), so q lies on the outline's inward
//!   offset by c, and the cone there, F deep, cuts p exactly.
//!
//! So the bit follows the shallow parts of the axis at the depth it fits and the offset curves
//! at F ([`contours`]). A cone on the offset curve is never closer to the outline than c, and
//! its tip is on the floor: it cuts no wall and no floor deeper than drawn. A shallow part
//! that ends on a vertex of the offset curve (the branch into a corner ends on the curve's
//! corner) is cut from the curve on its way, up and back down the same path ([`splice`]), so
//! that it costs no entry and no retract of its own. With passes
//! (`heights.step_down`), level L is cut as a carving with the floor at L: the offset curves by
//! a + L·tan θ at L, and the axis where the bit fits between the level before and L. The curve
//! of a level s deeper lies s·tan θ further from the outline, where the cone of the level before
//! left the material s higher than at its own tip (the end mills cleared only the floor beyond
//! F·tan θ): the tip cuts 2s there. So the levels are half a step apart, and no pass cuts deeper
//! than `step_down` into the material that stands.
//!
//! # The floor
//!
//! The bit clears none of the floor (a sharp tip has no width; a tip flat clears the ring it
//! runs in, a wide around the offset curve). End mills clear it in the operations before
//! ([`pathcraft_job::Vcarve::flat_bottom`]): a tool of radius ρ reaches the opening of the
//! floor by ρ, never its corners. [`floor_left`] takes the in-process material's section just
//! above the floor, inside the floor region, less the ring the tip flat clears, opens it by the
//! section's tolerance (the model's band along walls an earlier pass followed goes, as in
//! `pocket::leftover`), and reports each piece that stays: the places neither tool reached.

use super::Bit;
use super::EPS;
use super::Want;
use super::margin;
use crate::Bend;
use crate::Context;
use crate::Diagnostic;
use crate::StrategyError;
use crate::code;
use crate::pocket;
use crate::rest;
use crate::track::Traced;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::difference;

/// The radius (mm) of the opening that drops the tolerance band of the in-process material's
/// section (`pocket::material_at` reads it within 0.01 mm): what is narrower than twice this
/// is no floor material to report.
const BAND: f64 = 0.01;

/// How much wider (mm) than the bit cuts at a level a region may be and still be carved along
/// its centre line at that level ([`shallow`]): the offset curves ([`contours`]) of a place
/// only a little wider may be lost, so the centre line takes it. `Region::offset` drops a piece
/// within its tolerance of 1e-6 mm and a curve of at most 1e-9 mm² (`geom::offset`): a region
/// whose widest place is a single point (a square, a disc) offsets to a curve of about
/// π·(r − c)² there, gone below r − c ≈ 1.8e-5 mm. At 1e-4 mm such a curve has 3e-8 mm², 30
/// times the cutoff. Cut at the level, such a place keeps at most this much of its walls, far
/// below the post's rounding of 0.001 mm.
pub(super) const FIT: f64 = 1e-4;

#[cfg(test)]
thread_local! {
    /// Tests: the centre line takes nothing wider than the bit cuts ([`slack`] 0), so that
    /// what the offset loses is left to the guard ([`uncut`]).
    pub(super) static NO_SLACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`FIT`] as a depth on a bit of flank slope `t` (tan θ).
pub(super) fn slack(t: f64) -> f64 {
    #[cfg(test)]
    if NO_SLACK.with(std::cell::Cell::get) {
        return 0.0;
    }
    FIT / t
}

/// The pieces of `trail` where the bit fits at `cap` or less (wanted depth ≤ `cap`, or the
/// region at most [`FIT`] wider than the bit cuts at `cap`: `slack` = FIT / tan θ), cut at the
/// crossings; each has at least two points. A trail of one point (a plunge) is kept when it
/// fits.
pub(super) fn shallow(trail: &[Want], cap: f64, slack: f64) -> Vec<Vec<Want>> {
    let cap = cap + slack.max(0.0);
    let mut out: Vec<Vec<Want>> = Vec::new();
    if let [only] = trail {
        if only.h <= cap + EPS {
            out.push(vec![*only]);
        }
        return out;
    }
    let mut cur: Vec<Want> = Vec::new();
    let flush = |cur: &mut Vec<Want>, out: &mut Vec<Vec<Want>>| {
        if cur.len() >= 2 {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for w in trail.windows(2) {
        let (Some(&u), Some(&v)) = (w.first(), w.get(1)) else {
            continue;
        };
        let (iu, iv) = (u.h <= cap + EPS, v.h <= cap + EPS);
        // The point of the move where the wanted depth is `cap`.
        let cross = || {
            let s = ((cap - u.h) / (v.h - u.h)).clamp(0.0, 1.0);
            Want {
                p: u.p + (v.p - u.p) * s,
                h: cap,
                r: u.r + (v.r - u.r) * s,
                wall: u.wall + (v.wall - u.wall) * s,
            }
        };
        match (iu, iv) {
            (true, true) => {
                if cur.is_empty() {
                    cur.push(u);
                }
                cur.push(v);
            }
            (true, false) => {
                if cur.is_empty() {
                    cur.push(u);
                }
                let x = cross();
                if x.p != u.p {
                    cur.push(x);
                }
                flush(&mut cur, &mut out);
            }
            (false, true) => {
                flush(&mut cur, &mut out);
                let x = cross();
                if x.p != v.p {
                    cur.push(x);
                }
                cur.push(v);
            }
            (false, false) => flush(&mut cur, &mut out),
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// A closed path of the tool tip at one height, with the shape of its moves.
pub(super) struct Loop {
    pub points: Vec<Vec3>,
    pub bends: Vec<Bend>,
}

/// The offset curves of `region` for a floor `depth` below `top` (module docs): the boundaries
/// of the region shrunk by a + (depth − S)·tan θ and the wall margin, each a closed path at
/// `top − depth` with its arcs, linearised away from the walls where an arc cannot be written.
/// None where the region is no wider than the bit cuts at that depth. `budget` counts points.
/// Also the shrunk region, inside which the curves are.
pub(super) fn contours(
    region: &Region,
    bit: &Bit,
    depth: f64,
    top: f64,
    budget: &mut usize,
) -> Result<(Vec<Loop>, Vec<Region>), String> {
    let c = bit.a + (depth - bit.s) * bit.t + margin(bit.t);
    let inner = region
        .offset(-c, OffsetLimits::default())
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for piece in &inner {
        for curve in std::iter::once(piece.outer()).chain(piece.holes()) {
            // The floor is on the left of its boundaries, the walls on the right.
            let traced = Traced::new(curve, Some(Side::Right), true, budget)?;
            let (points, bends) = traced.whole().lift(top - depth);
            if points.len() >= 2 {
                out.push(Loop { points, bends });
            }
        }
    }
    Ok((out, inner))
}

/// How far (mm) the deep end of a piece of the centre line may lie from a vertex of an offset
/// curve at the same level for [`splice`] to cut it from that vertex. A corner branch ends
/// where its clearance is [`FIT`] more than the curve's (the shallow part's cap), FIT / sin(α/2)
/// beyond the curve's vertex on the bisector of a corner of angle α: within this down to a
/// corner of about 11.5°; a sharper corner's branch is cut alone.
///
/// The move between the vertex and the deep end, at the level, costs no clearance: the vertex
/// must lie on the piece's own last move (within [`ON_BRANCH`]), so the move runs along the
/// branch, whose clearance there rises from the curve's (c, where the cone at the level just
/// keeps the wall margin) to c + FIT. The bit's distance to the drawn outline at the level's
/// height therefore stays at least the wall margin ([`super::margin`]) less [`ON_BRANCH`], as
/// on the curve itself. Without that condition a vertex within this distance could be up to
/// (JOIN − FIT) / 2 = 4.5e-4 mm short of c on the way (the clearance changes no faster than
/// the position): inside the margin, a twentieth of the oracle's gouge tolerance (0.01 mm), but
/// not nothing.
pub(super) const JOIN: f64 = 1e-3;

/// How far (mm) a curve's vertex may lie from a piece's last move for [`splice`] to count it as
/// on the piece's branch: the offset's own tolerance (`geom::offset`, 1e-6 mm).
pub(super) const ON_BRANCH: f64 = 1e-6;

/// The distance from `p` to the segment from `a` to `b`.
fn to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let s = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * s)).length()
}

/// The level's pieces of the centre line (`strokes`, tip positions) cut from the level's offset
/// curves (`loops`, at height `z`) where they meet: a piece whose one end is at `z` and within
/// [`JOIN`] of a vertex of a curve is cut on the way round, from that vertex up the piece to its
/// other end and back down the same path to the vertex, so that it needs no entry and no
/// retract of its own; the way back re-cuts what the way up cut. In a corner the piece is the
/// branch from the outline's corner down to the curve's corner (module docs: the bit follows the
/// axis where it fits above the level, the curve below). A piece whose way back
/// `may_descend` refuses (steeper than the tool may ramp), or that meets no vertex, is returned
/// to be cut alone: none is dropped. `budget` counts the points the way back adds; `None` when
/// it runs out.
pub(super) fn splice(
    mut loops: Vec<Loop>,
    strokes: Vec<Vec<Vec3>>,
    z: f64,
    budget: &mut usize,
    may_descend: impl Fn(&[Vec3]) -> bool,
) -> Option<(Vec<Loop>, Vec<Vec<Vec3>>)> {
    let mut alone = Vec::new();
    // Per loop: (vertex, the piece from its deep end up).
    let mut at: Vec<Vec<(usize, Vec<Vec3>)>> = loops.iter().map(|_| Vec::new()).collect();
    for stroke in strokes {
        let deep = |q: &Vec3| (q.z - z).abs() <= EPS;
        let up: Vec<Vec3> = match (stroke.first(), stroke.last()) {
            (Some(f), Some(_)) if stroke.len() >= 2 && deep(f) => stroke.clone(),
            (Some(_), Some(l)) if stroke.len() >= 2 && deep(l) => {
                stroke.iter().rev().copied().collect()
            }
            _ => {
                alone.push(stroke);
                continue;
            }
        };
        let (Some(&end), Some(&prev)) = (up.first(), up.get(1)) else {
            alone.push(stroke);
            continue;
        };
        // The nearest vertex of a curve at this level on the piece's last move.
        let mut best: Option<(f64, usize, usize)> = None;
        for (li, l) in loops.iter().enumerate() {
            for (vi, q) in l.points.iter().enumerate() {
                let d = (q.xy() - end.xy()).length();
                if deep(q)
                    && d <= JOIN
                    && to_segment(q.xy(), end.xy(), prev.xy()) <= ON_BRANCH
                    && best.is_none_or(|b| d < b.0)
                {
                    best = Some((d, li, vi));
                }
            }
        }
        let Some((_, li, vi)) = best else {
            alone.push(stroke);
            continue;
        };
        let vertex = loops.get(li).and_then(|l| l.points.get(vi)).copied();
        let back: Vec<Vec3> = up.iter().rev().copied().chain(vertex).collect();
        if !may_descend(&back) {
            alone.push(stroke);
            continue;
        }
        *budget = budget.checked_sub(up.len())?;
        if let Some(list) = at.get_mut(li) {
            list.push((vi, up));
        }
    }
    for (l, mut list) in loops.iter_mut().zip(at) {
        if list.is_empty() {
            continue;
        }
        list.sort_by_key(|e| e.0);
        let n = l.points.len();
        let mut bends = std::mem::take(&mut l.bends);
        if bends.len() + 1 != n {
            bends = vec![Bend::Straight; n.saturating_sub(1)];
        }
        let mut points: Vec<Vec3> = Vec::with_capacity(n);
        let mut out_bends: Vec<Bend> = Vec::with_capacity(n);
        // A straight move to `q`, unless the tool is there.
        let step = |points: &mut Vec<Vec3>, out_bends: &mut Vec<Bend>, q: Vec3| {
            if points.last() != Some(&q) {
                if !points.is_empty() {
                    out_bends.push(Bend::Straight);
                }
                points.push(q);
            }
        };
        let mut next = list.iter().peekable();
        for (k, &q) in l.points.iter().enumerate() {
            if k > 0 {
                out_bends.push(bends.get(k - 1).copied().unwrap_or(Bend::Straight));
            }
            points.push(q);
            while let Some((_, up)) = next.next_if(|e| e.0 == k) {
                for &p in up.iter().chain(up.iter().rev().skip(1)) {
                    step(&mut points, &mut out_bends, p);
                }
                step(&mut points, &mut out_bends, q);
            }
        }
        l.points = points;
        l.bends = out_bends;
    }
    Some((loops, alone))
}

/// The points of `trails` the carving at the floor `floor` leaves uncut (rule 2): neither on a
/// piece [`shallow`] keeps (wanted depth above `floor + slack`) nor inside `inner`, the region
/// the offset curves bound. Empty unless the offset lost a piece the centre line needs.
pub(super) fn uncut(trails: &[Vec<Want>], floor: f64, slack: f64, inner: &[Region]) -> Vec<Vec2> {
    trails
        .iter()
        .flatten()
        .filter(|w| w.h > floor + slack.max(0.0) + EPS)
        .filter(|w| !inner.iter().any(|r| r.contains(w.p)))
        .map(|w| w.p)
        .collect()
}

/// The floor material of region `ri` that no tool reached (module docs), as warnings with
/// locations: the in-process material's section just above `floor_z`, inside the region shrunk
/// by `inset` (the floor), less the ring the bit's tip flat clears.
pub(super) fn floor_left(
    ctx: &Context,
    axis: UnitVec3,
    region: &Region,
    ri: usize,
    floor_z: f64,
    inset: f64,
    bit: &Bit,
) -> Result<Vec<Diagnostic>, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let at = format!("{op}/geometry");
    let geo = |e: GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            at.clone(),
            format!("region {ri}: the flat floor: {e}"),
        )
    };
    let lim = OffsetLimits::default;
    let floor = region.offset(-inset, lim()).map_err(geo)?;
    let mut left: Vec<Region> = Vec::new();
    for piece in &floor {
        ctx.checkpoint()?;
        left.extend(pocket::material_at(ctx, axis, piece, floor_z, &at)?);
    }
    if left.is_empty() {
        return Ok(Vec::new());
    }
    // The ring the tip flat clears: within a of the curve the bit follows, the boundary of K
    // (the floor shrunk by a and the margin): K ⊕ a less K ⊖ a.
    if bit.a > EPS {
        let mut k: Vec<Region> = Vec::new();
        for piece in &floor {
            k.extend(piece.offset(-(bit.a + margin(bit.t)), lim()).map_err(geo)?);
        }
        if !k.is_empty() {
            let grown = rest::grow(&k, bit.a).map_err(geo)?;
            let mut core: Vec<Region> = Vec::new();
            for piece in &k {
                core.extend(piece.offset(-bit.a, lim()).map_err(geo)?);
            }
            let outside = difference(&left, &grown, lim()).map_err(geo)?;
            // The material inside the core: the material less the material outside the core.
            let off_core = difference(&left, &core, lim()).map_err(geo)?;
            let inside = difference(&left, &off_core, lim()).map_err(geo)?;
            left = outside;
            left.extend(inside);
        }
    }
    let kept = rest::opening(&left, BAND).map_err(geo)?;
    let pieces = rest::exact_pieces(&kept, &[], &ctx.cancel).map_err(|e| match e {
        rest::ExactError::Cancelled => crate::cancelled(op),
        rest::ExactError::Geom(e) => geo(e),
    })?;
    // Without an operation before this one nothing cleared the floor: say what is missing.
    let hint = if ctx.material.as_deref().is_some_and(|m| m.cuts().is_empty()) {
        ": no enabled operation comes before this one in the setup; add the pocket that clears \
         the floor (`vcarve.flat_bottom`)"
    } else {
        ""
    };
    Ok(rest::report(
        &pieces,
        &at,
        &format!(
            "of region {ri}'s flat floor still stand after the setup's earlier operations (no \
             tool reached it), left uncut{hint}"
        ),
    ))
}
