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
//! The offset curves clear none of the floor (a sharp tip has no width; a tip flat clears the
//! ring it runs in, a wide around the offset curve). End mills clear it in the operations
//! before ([`pathcraft_job::Vcarve::flat_bottom`]): a tool of radius ρ reaches the opening of
//! the floor by ρ, never its corners. [`floor_material`] takes the in-process material's
//! section just above the floor, inside the floor region, less the ring the tip flat clears,
//! and opens it by the section's tolerance (the model's band along walls an earlier pass
//! followed goes, as in `pocket::leftover`).
//!
//! # The floor's corners
//!
//! The bit itself reaches every point of the floor. A point p that the offset curve bounds is
//! at least c = a + (F − S)·tan θ from the outline, and the cone with its tip F deep there is the
//! deeper the closer to its axis. At a point q, d(q) from the outline, |pq| ≥ d(p) − d(q) ≥
//! c − d(q) (triangle inequality), so the cone at p is no deeper at q than the cone on the
//! offset curve at the point d(q) from the outline on its normal, which cuts no wall and no
//! floor deeper than drawn (above). So [`cleanup`] carves what the end mills
//! left there with the tip on the floor, along the level curves of that region (its boundary
//! shrunk by s, 2s, … until nothing is left), each cut to the stretch within [`BAND`] + s of
//! the material. In a corner such a stretch is a short V.
//!
//! Only material up to R = a + min(step·tan θ, [`CORNER`]) in from the offset curve is carved
//! (step: the operation's `step_down`, else F): there the cone on the offset curve left at
//! most a step standing, (d − a) / tan θ at a distance d, and so no plunge onto a level and no
//! pass along one cuts deeper than a step; and [`CORNER`] is what end mills leave in corners.
//! A piece of material reaching further (floor an end mill can clear) is not carved, nor is
//! any material deeper in than the first level that comes near none (the foot of an island in
//! mid-floor); [`floor_left`] reports every piece of the material outside what the levels
//! swept: the places no tool reached. A tip flat cuts its first level's ring s / tan θ deep,
//! so with a step below that the floor's corners are reported, not carved.
//!
//! The stretches of successive levels are joined by straight moves where those stay inside
//! the region (their points every s lie s/2 inside it) and within R of the offset curve (a
//! move of length L to level k reaches at most k·s + L/2 in), else a path starts anew. Every
//! point of the material lies within s/2 of a level curve, or within s of the last one, where
//! the cone stands at most (s − a) / tan θ above its tip: with s = a + [`RIDGE`]·tan θ the
//! material left on the floor stands at most [`RIDGE`] high, plus what the level curves'
//! linearisation (`track::LINEARIZE_TOL`, 0.002 mm) adds, 0.002 / tan θ: at most 0.0135 mm
//! for a 60° bit, below the oracle's 0.02 mm.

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
use crate::track::Track;
use pathcraft_geom::Aabb2;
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

/// How high (mm) the material [`cleanup`] leaves on the floor may stand: the ridges between its
/// passes. Half the oracle's leftover tolerance; the passes' spacing follows from it.
pub(super) const RIDGE: f64 = 0.01;

/// How far (mm) in from the offset curve (beyond a tip flat) [`cleanup`] carves the floor: what
/// end mills leave in corners. A tool of radius ρ leaves ρ·(1 − sin(φ/2)) < ρ in a corner of
/// angle φ, so this covers every corner of a 1 mm end mill and a 3 mm one's of 75° or more.
/// Material further in is floor an end mill can clear, which is reported, not carved with a
/// cone's tip.
pub(super) const CORNER: f64 = 0.5;

/// The most levels [`cleanup`] carves (a cap on work; the reach of a step is the rule): at the
/// spacing of a sharp 90° bit (0.01 mm), material up to 4 mm from the offset curve.
pub(super) const MAX_LEVELS: usize = 400;

/// The most pieces one straight move of a level curve is split into ([`near_stretches`]).
const MAX_SPLIT: usize = 100_000;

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

/// The material that stands on region `ri`'s floor (module docs): the in-process material's
/// section just above `floor_z`, inside the region shrunk by `inset` (the floor), less the ring
/// the bit's tip flat clears, opened by [`BAND`].
pub(super) fn floor_material(
    ctx: &Context,
    axis: UnitVec3,
    region: &Region,
    ri: usize,
    floor_z: f64,
    inset: f64,
    bit: &Bit,
) -> Result<Vec<Region>, StrategyError> {
    let at = format!("{}/geometry", ctx.op_pointer);
    let geo = |e: GeomError| geo_error(&at, ri, e);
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
    rest::opening(&left, BAND).map_err(geo)
}

/// The spacing (mm) of [`cleanup`]'s levels for `bit`: a + [`RIDGE`]·tan θ.
pub(super) fn spacing(bit: &Bit) -> f64 {
    bit.a + RIDGE * bit.t
}

/// The floor a [`cleanup`] carves: `depth` below `top`, each pass cutting at most `step` into
/// the material that stands (`heights.step_down`, else the depth).
#[derive(Debug, Clone, Copy)]
pub(super) struct Floor {
    pub depth: f64,
    pub top: f64,
    pub step: f64,
}

/// The paths that carve the floor material `kept` of `region` with the tip on the floor
/// (module docs, "The floor's corners"), and the pieces of the floor they carve. `budget`
/// counts points.
pub(super) fn cleanup(
    ctx: &Context,
    region: &Region,
    ri: usize,
    bit: &Bit,
    floor: Floor,
    kept: &[Region],
    budget: &mut usize,
) -> Result<(Vec<Loop>, Vec<Region>), StrategyError> {
    if kept.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let at = format!("{}/geometry", ctx.op_pointer);
    let geo = |e: GeomError| geo_error(&at, ri, e);
    let lim = OffsetLimits::default;
    let s = spacing(bit);
    // How far in from the offset curve the bit carves: where the cone on it left at most a
    // step standing, and no further than a corner's leftover.
    let reach = bit.a + (floor.step.min(floor.depth) * bit.t).min(CORNER);
    // A tip flat cuts its first level's ring s / tan θ deep: no more than a step.
    if !(s.is_finite() && s > EPS && reach.is_finite()) || s / bit.t > floor.step + EPS {
        return Ok((Vec::new(), Vec::new()));
    }
    let last = ((reach / s).floor().max(0.0) as usize).min(MAX_LEVELS);
    // Where the tip may be: the region the offset curve bounds (`contours`).
    let inner = region
        .offset(
            -(bit.a + (floor.depth - bit.s) * bit.t + margin(bit.t)),
            lim(),
        )
        .map_err(geo)?;
    // Near the material: within the band and one spacing of it.
    let near = rest::grow(kept, BAND + s).map_err(geo)?;
    let boxes: Vec<Aabb2> = near.iter().map(Region::bbox).collect();
    // A joining move is kept when its points every s lie s/2 inside (`Join::onto`).
    let guard = pathcraft_geom::offset_regions(&inner, -s / 2.0, lim()).map_err(geo)?;
    // Every level's stretches with the pieces of `near` each runs through, whether a piece
    // has material beyond the last level (then it is not carved), and the first level that
    // comes near no piece (nothing that deep in is carved).
    let mut levels: Vec<Vec<(Vec<usize>, Vec<Vec2>)>> = Vec::new();
    let mut deep = vec![false; near.len()];
    let mut stop = last + 1;
    let mut spent = 0usize;
    for k in 1..=last + 1 {
        ctx.checkpoint()?;
        let level = pathcraft_geom::offset_regions(&inner, -(k as f64) * s, lim()).map_err(geo)?;
        let mut stretches = Vec::new();
        for z in &level {
            for curve in std::iter::once(z.outer()).chain(z.holes()) {
                let before = budget.saturating_sub(spent);
                let mut left = before;
                let traced =
                    Traced::new(curve, Some(Side::Right), true, &mut left).map_err(|e| {
                        let code = if left == 0 {
                            code::TOO_LARGE
                        } else {
                            code::INVALID_VALUE
                        };
                        StrategyError::new(
                            code,
                            at.clone(),
                            format!("region {ri}: the floor's corners: {e}"),
                        )
                    })?;
                spent = spent.saturating_add(before.saturating_sub(left));
                near_stretches(&traced, &near, &boxes, s, &mut stretches);
            }
        }
        if stretches.is_empty() {
            stop = k;
            break;
        }
        if k > last {
            for j in stretches.iter().flat_map(|(js, _)| js) {
                if let Some(d) = deep.get_mut(*j) {
                    *d = true;
                }
            }
            break;
        }
        spent = stretches
            .iter()
            .fold(spent, |n, (_, st)| n.saturating_add(st.len()));
        if spent > *budget {
            return Err(StrategyError::new(
                code::TOO_LARGE,
                at.clone(),
                format!("region {ri}: the floor's corners have more than {budget} points"),
            ));
        }
        levels.push(stretches);
    }
    *budget = budget.saturating_sub(spent);
    // The paths, level by level, each with the level of its last stretch.
    let mut paths: Vec<(Track, usize)> = Vec::new();
    for (k, stretches) in (1..).zip(levels) {
        for (js, st) in stretches {
            if js.iter().any(|&j| deep.get(j).copied().unwrap_or(true)) {
                continue;
            }
            // The path of a level above whose end is nearest to an end of the stretch.
            let gap = |path: &Track| match (path.last(), st.first(), st.last()) {
                (Some(e), Some(&a), Some(&b)) => (a - e).length().min((b - e).length()),
                _ => f64::INFINITY,
            };
            let nearest = paths
                .iter()
                .enumerate()
                .filter(|(_, (_, lk))| *lk < k)
                .map(|(i, (path, _))| (i, gap(path)))
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(i, _)| i);
            let mut join = Join {
                st: &st,
                k,
                s,
                reach,
                guard: &guard,
            };
            let joined = nearest
                .and_then(|i| paths.get_mut(i))
                .is_some_and(|(path, lk)| join.onto(path, lk));
            if !joined {
                paths.push((Track::lines(st), k));
            }
        }
    }
    // Carved: the pieces no deep material makes the levels give up, but only as far in as the
    // levels went (a piece deeper in, an island's foot in mid-floor, no level comes near).
    let shallow: Vec<Region> = near
        .into_iter()
        .zip(&deep)
        .filter(|(_, d)| !**d)
        .map(|(r, _)| r)
        .collect();
    let core = pathcraft_geom::offset_regions(&inner, -(stop as f64) * s, lim()).map_err(geo)?;
    let carved = difference(&shallow, &core, lim()).map_err(geo)?;
    let loops = paths
        .into_iter()
        .filter_map(|(path, _)| {
            let (points, bends) = path.lift(floor.top - floor.depth);
            (points.len() >= 2).then_some(Loop { points, bends })
        })
        .collect();
    Ok((loops, carved))
}

/// A stretch `st` of level `k` (k·s inside the region `inner` the offset curve bounds) to be
/// joined onto a path.
struct Join<'a> {
    st: &'a [Vec2],
    k: usize,
    s: f64,
    reach: f64,
    /// `inner` shrunk by s/2.
    guard: &'a [Region],
}

impl Join<'_> {
    /// Appends the stretch to `path`, whose last stretch is of a level `lk` above it, by a
    /// straight move from the path's end to the nearer end of the stretch, when that move is
    /// no deeper in the material than a step and stays where the bit may carve (module docs):
    /// its points lie at most k·s + length/2 inside `inner` (the distance to the outline
    /// changes no faster than along the move), which must be within `reach`, and its points
    /// every s (ends included) lie in `guard`, s/2 inside `inner`.
    fn onto(&mut self, path: &mut Track, lk: &mut usize) -> bool {
        let (Some(e), Some(&a), Some(&b)) = (path.last(), self.st.first(), self.st.last()) else {
            return false;
        };
        if *lk >= self.k {
            return false;
        }
        let (da, db) = ((a - e).length(), (b - e).length());
        let (to, pts): (Vec2, Vec<Vec2>) = if da <= db {
            (a, self.st.to_vec())
        } else {
            (b, self.st.iter().rev().copied().collect())
        };
        let len = da.min(db);
        if self.k as f64 * self.s + len / 2.0 > self.reach + EPS {
            return false;
        }
        let n = (len / self.s).ceil();
        if !(n.is_finite() && n <= MAX_SPLIT as f64) {
            return false;
        }
        let n = n.max(1.0) as usize;
        let inside = |p: Vec2| self.guard.iter().any(|r| r.contains(p));
        if !(0..=n).all(|i| inside(e + (to - e) * (i as f64 / n as f64))) {
            return false;
        }
        path.append(&Track::lines(pts));
        *lk = self.k;
        true
    }
}

/// The stretches of the linearised curve `traced` within the pieces `near` (with their boxes
/// `boxes`), each with the pieces it runs through, to about s/2: each straight piece is split at
/// most s/2 long and kept where its middle is near. Where a stretch ends exactly does not
/// matter for safety: the whole curve lies where the bit may carve.
fn near_stretches(
    traced: &Traced,
    near: &[Region],
    boxes: &[Aabb2],
    s: f64,
    out: &mut Vec<(Vec<usize>, Vec<Vec2>)>,
) {
    let mut cur: Vec<Vec2> = Vec::new();
    let mut pieces: Vec<usize> = Vec::new();
    let flush =
        |cur: &mut Vec<Vec2>, pieces: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, Vec<Vec2>)>| {
            if cur.len() >= 2 {
                out.push((std::mem::take(pieces), std::mem::take(cur)));
            } else {
                cur.clear();
                pieces.clear();
            }
        };
    let step = s / 2.0;
    for (a, b) in traced.edges() {
        // Edges far from every piece are skipped whole.
        let lo = Vec2::new(a.x.min(b.x), a.y.min(b.y));
        let hi = Vec2::new(a.x.max(b.x), a.y.max(b.y));
        let close = boxes
            .iter()
            .any(|bb| lo.x <= bb.max.x && hi.x >= bb.min.x && lo.y <= bb.max.y && hi.y >= bb.min.y);
        if !close {
            flush(&mut cur, &mut pieces, out);
            continue;
        }
        let len = (b - a).length();
        let n = ((len / step).ceil().max(1.0) as usize).min(MAX_SPLIT);
        let at = |i: usize| a + (b - a) * (i as f64 / n as f64);
        // A run along the edge adds only its ends.
        let mut run_end: Option<Vec2> = None;
        for i in 0..n {
            let (p0, p1) = (at(i), at(i + 1));
            match near.iter().position(|r| r.contains((p0 + p1) * 0.5)) {
                Some(j) => {
                    if cur.is_empty() {
                        cur.push(p0);
                    }
                    if !pieces.contains(&j) {
                        pieces.push(j);
                    }
                    run_end = Some(p1);
                }
                None => {
                    if let Some(e) = run_end.take() {
                        cur.push(e);
                    }
                    flush(&mut cur, &mut pieces, out);
                }
            }
        }
        if let Some(e) = run_end {
            cur.push(e);
        }
    }
    flush(&mut cur, &mut pieces, out);
}
/// A geometry failure of the flat floor of region `ri`.
fn geo_error(at: &str, ri: usize, e: GeomError) -> StrategyError {
    StrategyError::new(
        code::INVALID_VALUE,
        at.to_owned(),
        format!("region {ri}: the flat floor: {e}"),
    )
}

/// The floor material of region `ri` that no tool reached (module docs), as warnings with
/// locations: `kept` ([`floor_material`]) outside the pieces [`cleanup`] carved.
pub(super) fn floor_left(
    ctx: &Context,
    ri: usize,
    floor_z: f64,
    kept: &[Region],
    carved: &[Region],
) -> Result<Vec<Diagnostic>, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let at = format!("{op}/geometry");
    let geo = |e: GeomError| geo_error(&at, ri, e);
    if kept.is_empty() {
        return Ok(Vec::new());
    }
    let pieces = rest::exact_pieces(kept, carved, &ctx.cancel).map_err(|e| match e {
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
        floor_z,
        &at,
        &format!(
            "of region {ri}'s flat floor still stand after the setup's earlier operations (no \
             tool reached it), left uncut{hint}"
        ),
    ))
}
