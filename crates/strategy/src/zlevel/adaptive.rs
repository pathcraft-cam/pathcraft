//! Z-level roughing with adaptive passes: each level's material cleared within an engagement
//! target.
//!
//! Source: the levels and each level's machining region are those of Z-level rough cutting
//! (B. K. Choi, R. B. Jerard, "Sculptured Surface Machining: Theory and Applications", Kluwer
//! 1998, the chapter on rough cutting; `super`). A level's region is cleared not with a
//! pocketing pattern but with the passes of `crate::adaptive`, whose module names what they
//! implement: rounded offsets (Pateloup, Duc and Ray 2004), corner loops (Choy and Chan 2003)
//! and trochoidal grooves (Ibaraki, Yamaji and Matsubara 2010), every move measured with the
//! engagement angle of Choy and Chan and of Bae, Ko, Kim and Choi 2003 (`crate::engagement`).
//! Nothing here plans a pass: this module finds what each level has to clear and hands it to
//! `adaptive::Planner`.
//!
//! **A level's region and material.** The region is the level's face of `super`'s material
//! chain: where the tool may cut at that height, the stock's outline (grown by the tool's
//! reach) less everything the part has above the level. The material is what stands in the
//! level's layer inside that region: the section of the setup's in-process material just above
//! the level (`pocket::material_at`), which is the stock's outline less what the earlier
//! operations cut there. The levels above take nothing out of it: the tool is a flat end mill
//! (any other is `unsupported`), which removes nothing below its tip, so a level's layer is
//! whole under the levels above, and what they cleared lies above it. What the levels above
//! did shows in the height the material still reaches over an entry (`Chain::material_top`),
//! measured from their paths as `super` measures it. That measure asks for a path within the
//! tool radius less the chord tolerance of every point of the entry's footprint, its rim
//! included, so the paths' chords can leave no sliver unseen; a footprint a level cut by
//! standing in it (a plunge at the same place, as on levels that share a plan) has its rim
//! at the tool radius exactly and is seen only where other moves pass close by. So an entry on
//! a level's own path is also read exactly: the flat tool stood there at that level's height,
//! and its footprint is cut down to it ([`ON_PATH`]).
//!
//! **Entries (D71)** are `adaptive`'s on every level: a chain starts where the tool's footprint
//! is free of material at that level (beside the stock, or where an earlier operation cut), else
//! in the second of two vertical plunges. No chain asks linking for a ramp or a helix.
//!
//! **Levels open beside the stock** ([`edge`]). The material chain's outline is the stock's
//! grown not only by `base` but by a reach beyond it: the outermost pass runs the tool radius and
//! [`EDGE_CLEARANCE`] outside the stock, a whole number of stepovers from the pass that cuts the
//! stock's first stepover. Each face is then planned both ways: from the stock's edge inwards,
//! entered from beside the stock (`adaptive`'s module note), and as closed material on its part
//! within the stock's outline grown by `base` (as without the reach); the plan that costs less
//! (`adaptive::cost`: each move's length over its feed scale, at most the machine's cutting
//! limit over the cut feed, and each chain about its retract
//! and way down) is kept. A third plan, the morphed passes (`adaptive::morph`: one family of
//! closed curves from the stock's edge to the walls), is kept instead unless it costs more than
//! [`MORPH_MARGIN`] more than the cheapest of the others (D152): they cut more evenly than the
//! passes around the stock cut apart by the part. The part cuts the passes around the stock
//! into pieces. The tool goes
//! on from one to the next round the part's walls in the same chain where a link through what
//! the level has cut, or through the air beside the stock, costs less than a new chain on that
//! level, if need be over a bridge cut across a boss's band (`adaptive`'s module note); the
//! others are entered apart, which on a part with bosses in the middle can still cost more than
//! the closed material's plunges and groove save. A
//! chain that starts with the tool's footprint the clearance off the stock's outline has no
//! material over it at any height (the stock is a box, the zone keeps the tool off everything
//! of the part above the level): its material top is the level itself, and the rapid goes down
//! beside the stock. The reach is given up for the whole operation when
//! a fixture of the setup stands where the tool would go beside the stock ([`edge`]): above the
//! lowest level less the clearance, within the clearance of the band the tool and its widest
//! part below the fixture's top would sweep there.
//!
//! **Levels that repeat.** Two levels with the same region and the same material (the levels
//! between two steps of a prismatic part) are planned once and written at both heights.
//!
//! **What stays uncut** is reported with its place and levels: what no tool of this diameter
//! reaches (`unreachable`, as `super` reports it), what the walk could not cut within the
//! target and what the walls' corner radius leaves (`engagement_limited`, as `adaptive`
//! reports them: a corner's sliver as an info, a part of the region too narrow for a pass as
//! a warning), and what a level keeps off (below).
//!
//! **Material the levels above left** stands over the next level's layer too: a part of a
//! level's region too narrow for a pass, a corner's sliver, what the walk could not cut, the
//! strip a closed plan leaves between the part and the stock's edge. A level whose passes meet
//! it would cut it at more than one step's depth, which the engagement angle does not weigh.
//! So each level keeps what its plan left of its layer (`LevelPlan::remaining`), and a face
//! whose plan would cut into what the level above left (a piece wider than twice
//! [`COLUMN_TOL`]) is planned again (the column):
//!
//! 1. The column is cut a step at a time from the top: at each level above, from the highest
//!    whose material left reaches into the face, the face is planned on that level's material
//!    left, less what still stands above that level, which it keeps off. The face keeps the tool
//!    off everything of the part above its own level, so off everything above the higher one
//!    too. Each step comes after the levels below it that were already cut, and before the
//!    face's own level; its tool cuts only that level's layer. A step that cannot be planned
//!    leaves its part of the column standing.
//! 2. The face is then planned keeping off what still stands over its layer, as off a wall of
//!    the part. That material is left, and reported as a warning with its place and levels.
//!
//! No move then cuts deeper than the step-down. Plans that meet no such material are kept as
//! they were planned.
//!
//! **Determinism.** The levels' sections and the distinct levels' plans run side by side on
//! the order-preserving `par` map; everything that accumulates is put together afterwards in
//! the levels' order.

use super::Piece;
use super::Prepared;
use super::Swept;
use super::material;
use super::material_top;
use super::num;
use super::segments;
use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::adaptive::Fail;
use crate::adaptive::Left;
use crate::adaptive::LevelPlan;
use crate::adaptive::MAX_POINTS;
use crate::adaptive::Open;
use crate::adaptive::Planner;
use crate::adaptive::Report;
use crate::code;
use crate::par;
use crate::pocket;
use pathcraft_geom::Aabb3;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::offset_regions;
use std::borrow::Cow;

/// What the walls' corner radius leaves is a part too narrow for a pass, not a corner's
/// sliver, when its area passes this many squares of the tool radius (a corner of 25° leaves
/// about half of one at the default corner radius, a right angle a twentieth).
const NECK_AREA: f64 = 1.0;
/// How much more than the cheapest of a level's other plans its morphed passes may cost and
/// still be kept, as a share of that cost (D152, the owner's value): one family of passes from
/// the stock's edge to the walls cuts more evenly than the passes around the outline cut apart
/// by the part, at a little more time.
pub const MORPH_MARGIN: f64 = 0.3;
/// An entry this near (mm) to a level's path lies on it: the tool stood there at that level.
const ON_PATH: f64 = 1e-9;
/// How far (mm) beyond its radius the tool keeps off the stock's outline, and off a fixture,
/// where it goes down beside the stock: facing's overrun clearance.
pub(super) const EDGE_CLEARANCE: f64 = crate::facing::OVERRUN_CLEARANCE;
/// What the offsets' arithmetic may leave of a distance from the stock's outline (mm).
const EDGE_TOL: f64 = 1e-6;
/// How far (mm) the material chain's outline lies beyond the outermost pass's reach: the chain
/// writes the outline's arcs as chords (within 1e-4 mm), which the pass must not cross.
const EDGE_SLACK: f64 = 0.01;
/// Material the levels above left over a level counts for its column (module note) where a piece
/// of it is wider than twice this (mm) and larger than [`COLUMN_MIN_AREA`]: two levels' bands
/// along one path leave slivers of their arithmetic between them.
const COLUMN_TOL: f64 = 0.005;
/// See [`COLUMN_TOL`] (mm²).
const COLUMN_MIN_AREA: f64 = 1e-4;
/// How often a face less the column over it is tried, each time with the column grown twice
/// as far (`off`).
const OFF_TRIES: usize = 4;

/// Where the levels of `ctx` are open beside the stock, for a tool of `radius` whose lowest
/// level is at `lowest` and passes `over` apart: the outermost pass runs at least the radius
/// and [`EDGE_CLEARANCE`] outside the stock's outline, at a whole number of passes from the one
/// that cuts the outline's first `over` (so the first pass that cuts takes a full stepover).
/// `None` when a fixture stands where the tool would go beside the stock:
/// a box that reaches above the lowest level less the clearance and comes within the clearance
/// of the band the tool would sweep there (from its radius inside the outline to the outermost
/// pass's reach outside it), the tool's widest part below the fixture's top counted (flutes,
/// shank and holder). A box with a coordinate that is not finite counts as standing there.
pub(super) fn edge(ctx: &Context, radius: f64, over: f64, lowest: f64) -> Option<Open> {
    let (min, max) = (ctx.stock.min.xy(), ctx.stock.max.xy());
    let passes = ((over + EDGE_CLEARANCE) / over).ceil();
    if !(passes.is_finite() && passes >= 1.0) {
        return None;
    }
    let open = Open {
        min,
        max,
        reach: radius - over + over * passes,
        clearance: EDGE_CLEARANCE,
        slack: EDGE_SLACK,
        chain_cost: 0.0,
        bridges: true,
        morph: false,
    };
    let blocks = |f: &Aabb3| {
        let finite = [f.min, f.max]
            .iter()
            .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite());
        if !finite {
            return true;
        }
        let above = f.max.z - lowest;
        if above <= -EDGE_CLEARANCE {
            return false;
        }
        let wide = widest(&ctx.tool, above + EDGE_CLEARANCE).max(radius);
        if !wide.is_finite() {
            return true;
        }
        let out = open.reach + wide + EDGE_CLEARANCE;
        let meets_outer = f.max.x > min.x - out
            && f.min.x < max.x + out
            && f.max.y > min.y - out
            && f.min.y < max.y + out;
        let inset = wide + EDGE_CLEARANCE;
        let inside_inner = f.min.x >= min.x + inset
            && f.max.x <= max.x - inset
            && f.min.y >= min.y + inset
            && f.max.y <= max.y - inset;
        meets_outer && !inside_inner
    };
    (!ctx.fixtures.iter().any(blocks)).then_some(open)
}

/// The radius (mm) of the widest part of `tool` within `height` of its tip: the flutes, the
/// shank above them, the holder's sections that start below that height.
fn widest(tool: &pathcraft_tool::Tool, height: f64) -> f64 {
    let mut w = 0.5 * tool.effective_diameter();
    if height > tool.flute_length {
        w = w.max(0.5 * tool.shank_d);
    }
    for h in &tool.holder {
        if h.z0 < height || !h.z0.is_finite() {
            w = w.max(0.5 * h.d0).max(0.5 * h.d1);
        }
        if !(h.d0.is_finite() && h.d1.is_finite()) {
            return f64::INFINITY;
        }
    }
    w
}

/// A face's plan: `None` where its region leaves no room for a pass, else each part's plan with
/// what its walls' corner radius leaves; `true` with the closed material's plan.
type Planned = Option<(bool, Vec<(Vec<(Vec2, f64)>, LevelPlan)>)>;

/// What the levels are cleared in.
pub(super) struct Levels<'a> {
    pub ctx: &'a Context,
    pub axis: UnitVec3,
    /// The material chain, top-down.
    pub prepared: &'a [Prepared],
    pub radius: f64,
    /// How far the tool centre stays inside a level's region.
    pub base: f64,
    pub a_xy: f64,
    /// The height the material reaches before the first level.
    pub start_top: f64,
    /// The corner radius of the passes along the walls, for the notes.
    pub corner_radius: f64,
    /// Where the levels are open beside the stock ([`edge`]): the material chain's outline is
    /// then the stock's grown by `base` and the edge's reach.
    pub edge: Option<Open>,
    /// How much dearer than the cheapest other plan a level's morphed passes may be and still
    /// be kept ([`MORPH_MARGIN`]); `None` leaves them out (tests of the other plans).
    pub morph: Option<f64>,
}

/// One face of a level's region: what the tool cannot reach of it, where the tool centre may
/// go, and the material of the level's layer inside it.
#[derive(Clone)]
struct Seen {
    pieces: Vec<(Vec2, f64)>,
    zone: Vec<Region>,
    material: Vec<Region>,
    /// With the stock's open edge: the face within the stock's outline grown by `base` (the
    /// region without the open edge), its pieces each with its zone.
    closed: Vec<(Region, Vec<Region>)>,
    /// What the tool cannot reach in `closed`: where the closed plan is kept, the material the
    /// open edge would reach from outside the stock (a strip narrower than the tool between
    /// the part and the stock's edge) stays, and is reported instead of `pieces`.
    closed_pieces: Vec<(Vec2, f64)>,
}

/// Clears every level of `l` with `planner`'s passes: the chains in the levels' order, the
/// diagnostics, and what the plan did.
pub(super) fn clear(
    planner: &Planner,
    l: &Levels,
) -> Result<(Vec<Chain>, Vec<Diagnostic>, Report), StrategyError> {
    let ctx = l.ctx;
    let op = ctx.op_pointer.as_str();
    let at = format!("{op}/kind/zlevel/adaptive");
    let (smin, smax) = (ctx.stock.min.xy(), ctx.stock.max.xy());
    let in_stock = |p: Vec2| p.x > smin.x && p.x < smax.x && p.y > smin.y && p.y < smax.y;
    let geo_at = format!("{op}/geometry/part");

    // 1. Every face of every level: its zone and its material, side by side.
    let faces: Vec<(usize, usize)> = l
        .prepared
        .iter()
        .enumerate()
        .flat_map(|(pi, p)| (0..p.material.len()).map(move |fi| (pi, fi)))
        .collect();
    let face_of = |&(pi, fi): &(usize, usize)| {
        let p = l.prepared.get(pi)?;
        Some((p, p.material.get(fi)?))
    };
    // A face at the level `z`: `None` where it holds no material of the stock.
    let see = |face: &Region, z: f64| -> Result<Option<Seen>, StrategyError> {
        // Material outside the stock (the band the outline was grown by) is air.
        if !material::meets_rect(face, smin, smax) {
            return Ok(None);
        }
        let at_level = |e: pathcraft_geom::GeomError| {
            StrategyError::new(
                code::INVALID_VALUE,
                geo_at.clone(),
                format!("the material at z = {}: {e}", num(z)),
            )
        };
        let pieces = super::unreached(ctx, face, l.a_xy, l.radius, &at_level)?
            .into_iter()
            .filter(|(p, _)| in_stock(*p))
            .collect();
        let zone = face
            .offset(-l.base, OffsetLimits::default())
            .map_err(at_level)?;
        ctx.checkpoint()?;
        let material = if zone.is_empty() {
            Vec::new()
        } else {
            pocket::material_at(ctx, l.axis, face, z, &at)?
        };
        ctx.checkpoint()?;
        let mut closed = Vec::new();
        if let Some(o) = &l.edge {
            let grown = |by: f64| material::grown_rect(smin, smax, by).map_err(at_level);
            let band = pathcraft_geom::difference(
                &[grown(l.base + o.reach + o.slack + 1.0)?],
                &[grown(l.base)?],
                OffsetLimits::default(),
            )
            .map_err(at_level)?;
            for g in pathcraft_geom::difference(
                std::slice::from_ref(face),
                &band,
                OffsetLimits::default(),
            )
            .map_err(at_level)?
            {
                let z = g
                    .offset(-l.base, OffsetLimits::default())
                    .map_err(at_level)?;
                closed.push((g, z));
            }
            ctx.checkpoint()?;
        }
        let mut closed_pieces = Vec::new();
        for (g, _) in &closed {
            closed_pieces.extend(
                super::unreached(ctx, g, l.a_xy, l.radius, &at_level)?
                    .into_iter()
                    .filter(|(p, _)| in_stock(*p)),
            );
        }
        Ok(Some(Seen {
            pieces,
            zone,
            material,
            closed,
            closed_pieces,
        }))
    };
    let look = |key: &(usize, usize)| -> Result<Option<Seen>, StrategyError> {
        let Some((p, face)) = face_of(key) else {
            return Ok(None);
        };
        see(face, p.level.z)
    };
    let mut seen: Vec<Option<Seen>> = Vec::with_capacity(faces.len());
    for found in par::map_until(&faces, look, Result::is_err) {
        match found {
            Some(Ok(s)) => seen.push(s),
            Some(Err(e)) => return Err(e),
            // Left out after an earlier face stopped; that face's error was returned above.
            None => return Err(crate::cancelled(op)),
        }
    }

    // 2. The distinct faces with material: a face whose region and material equal an earlier
    // one's takes that one's plan.
    let mut distinct: Vec<usize> = Vec::new();
    let mut plan_of: Vec<Option<usize>> = Vec::with_capacity(faces.len());
    for (i, s) in seen.iter().enumerate() {
        let Some(s) = s.as_ref().filter(|s| !s.material.is_empty()) else {
            plan_of.push(None);
            continue;
        };
        let face = faces.get(i).and_then(face_of).map(|(_, f)| f);
        let same = distinct.iter().position(|&j| {
            faces.get(j).and_then(face_of).map(|(_, f)| f) == face
                && seen
                    .get(j)
                    .and_then(Option::as_ref)
                    .is_some_and(|other| other.material == s.material)
        });
        plan_of.push(Some(same.unwrap_or_else(|| {
            distinct.push(i);
            distinct.len() - 1
        })));
    }

    // 3. Their plans, side by side, each with what its walls' corner radius leaves. `None`: the
    // region leaves no room for a pass. Where the face is open beside the stock, it is planned
    // both from the stock's edge inwards and as closed material (its part within the stock's
    // outline grown by `base`, as without the open edge), and the plan that costs less is kept
    // (`adaptive::cost`): the passes around the stock need an entry of their own wherever the
    // part cuts them apart, which can cost more than the closed material's entries save.
    // `true` with the closed material's plan.
    // The plan of `face` at the level `z`, `s` being what it holds there.
    let plan_on = |face: &Region, s: &Seen, z: f64| -> Result<Planned, Fail> {
        let closed_plan = |region: &Region, zone: &[Region]| -> Result<Option<_>, Fail> {
            let Some(g) = planner.ground(region, zone, None, &ctx.cancel)? else {
                return Ok(None);
            };
            let lp = planner.clear(&g, &s.material, &ctx.cancel)?;
            Ok(Some((g.corners, lp)))
        };
        // A chain costs about its retract to the safe height and the way back down, as if
        // cut: the rapids are faster than the cut feed, the last step down slower.
        let chain_cost = (2.0 * (ctx.safe_z - z)).max(0.0);
        // Moves count at the feed the machine runs them at (`adaptive::scale_cap`).
        let cap = crate::adaptive::scale_cap(ctx);
        let Some(edge) = l.edge.as_ref() else {
            return Ok(closed_plan(face, &s.zone)?.map(|x| (false, vec![x])));
        };
        let edge = Open {
            chain_cost,
            ..*edge
        };
        // A bridge changes what the region's own passes find after it, which can cost more
        // than the chain it saves: where the plan cut one, or failed, the plan without bridges
        // is made too (as without them), and the cheaper kept.
        let open = match planner.ground(face, &s.zone, Some(&edge), &ctx.cancel)? {
            Some(g) => {
                let bridged = planner.clear(&g, &s.material, &ctx.cancel);
                let again = match &bridged {
                    Ok(lp) => lp.bridged,
                    Err(Fail::Geom(_) | Fail::TooLarge(_)) => true,
                    Err(_) => false,
                };
                let bridged = match bridged {
                    Ok(lp) => Some(lp),
                    Err(Fail::Geom(_) | Fail::TooLarge(_)) if again => None,
                    Err(e) => return Err(e),
                };
                let plain = if again {
                    match planner.clear(&g.without_bridges(), &s.material, &ctx.cancel) {
                        Ok(lp) => Some(lp),
                        // The passes around the stock meet the material's edges where the
                        // passes along the walls do not; where a boolean operation fails on
                        // what they leave, the face is planned as closed material.
                        Err(Fail::Geom(_)) => None,
                        Err(e) if bridged.is_none() || matches!(e, Fail::Cancelled) => {
                            return Err(e);
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                };
                let lp = match (bridged, plain) {
                    (Some(b), Some(p)) => {
                        if crate::adaptive::cost(&p, chain_cost, cap)
                            < crate::adaptive::cost(&b, chain_cost, cap)
                        {
                            Some(p)
                        } else {
                            Some(b)
                        }
                    }
                    (b, p) => b.or(p),
                };
                lp.map(|lp| (g.corners, lp))
            }
            None => None,
        };
        // Each piece of the closed face needs room for a pass, else that alternative is out.
        let mut closed = Vec::new();
        for (g, z) in &s.closed {
            match closed_plan(g, z)? {
                Some(x) => closed.push(x),
                None => {
                    closed.clear();
                    break;
                }
            }
        }
        let closed = (!closed.is_empty()).then_some(closed);
        // The morphed passes (`adaptive::morph`): one family from the stock's edge to the walls.
        // Where they do not apply, or a boolean operation fails on what they leave, the face
        // keeps its other plans.
        let morph = Open {
            morph: true,
            bridges: false,
            ..edge
        };
        let morphed = match l.morph {
            None => None,
            Some(_) => match planner.ground(face, &s.zone, Some(&morph), &ctx.cancel) {
                Ok(Some(g)) => match planner.clear(&g, &s.material, &ctx.cancel) {
                    Ok(lp) => Some((g.corners, lp)),
                    Err(Fail::Geom(_) | Fail::TooLarge(_)) => None,
                    Err(e) => return Err(e),
                },
                Ok(None) | Err(Fail::Geom(_) | Fail::TooLarge(_)) => None,
                Err(e) => return Err(e),
            },
        };
        let cost = |plans: &[(Vec<(Vec2, f64)>, LevelPlan)]| -> f64 {
            plans
                .iter()
                .map(|(_, lp)| crate::adaptive::cost(lp, chain_cost, cap))
                .sum()
        };
        // The morphed plan unless it costs more than `MORPH_MARGIN` more than the cheapest of
        // the others (D152); else the cheapest of the passes around the outline and the closed
        // material's plan.
        let others = [
            open.as_ref().map(|o| cost(std::slice::from_ref(o))),
            closed.as_ref().map(|c| cost(c)),
        ]
        .into_iter()
        .flatten()
        .reduce(f64::min);
        if let Some(m) = morphed
            && others.is_none_or(|c| {
                cost(std::slice::from_ref(&m)) <= (1.0 + l.morph.unwrap_or(0.0)) * c
            })
        {
            return Ok(Some((false, vec![m])));
        }
        Ok(match (open, closed) {
            (Some(o), Some(c)) => {
                if cost(std::slice::from_ref(&o)) <= cost(&c) {
                    Some((false, vec![o]))
                } else {
                    Some((true, c))
                }
            }
            (Some(o), None) => Some((false, vec![o])),
            (None, Some(c)) => Some((true, c)),
            (None, None) => closed_plan(face, &s.zone)?.map(|x| (false, vec![x])),
        })
    };
    let plan_face = |&i: &usize| -> Result<Planned, Fail> {
        let (Some((p, face)), Some(s)) = (
            faces.get(i).and_then(face_of),
            seen.get(i).and_then(Option::as_ref),
        ) else {
            return Err(Fail::Geom("a level without its region".to_owned()));
        };
        plan_on(face, s, p.level.z)
    };
    let mut plans: Vec<Planned> = Vec::with_capacity(distinct.len());
    for (&i, found) in distinct
        .iter()
        .zip(par::map_until(&distinct, plan_face, Result::is_err))
    {
        match found {
            Some(Ok(p)) => plans.push(p),
            Some(Err(f)) => {
                let z = faces
                    .get(i)
                    .and_then(face_of)
                    .map_or(f64::NAN, |(p, _)| p.level.z);
                let place = format!("the level at z = {}", num(z));
                return Err(planner.error(f, op, &at, &place, ctx.tool.number));
            }
            None => return Err(crate::cancelled(op)),
        }
    }

    // 4. The levels in order. A face's plan that would cut material the levels above left
    // standing over its layer is planned again (the module note's column).
    let geo = |e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            geo_at.clone(),
            format!("the material the levels left: {e}"),
        )
    };
    let fail = |f: Fail, z: f64| {
        let place = format!("the level at z = {}", num(z));
        planner.error(f, op, &at, &place, ctx.tool.number)
    };
    let mut report = Report::default();
    let mut out = Emit {
        l,
        chains: Vec::new(),
        points: 0,
        swept: Vec::new(),
        tool_at: None,
    };
    let mut unreachable: Vec<Piece> = Vec::new();
    let mut left: Vec<Piece> = Vec::new();
    let mut corners: Vec<Piece> = Vec::new();
    let mut narrow: Vec<Piece> = Vec::new();
    let mut tall: Vec<Piece> = Vec::new();
    let mut at_min: (usize, Option<Vec3>) = (0, None);
    let mut at_max: (usize, Option<Vec3>) = (0, None);
    // What each level left of its layer, top-down: its index, its height and the material.
    let mut uncut: Vec<(usize, f64, Vec<Region>)> = Vec::new();
    // The steps up a column planned so far: the face, the level and its material then.
    let mut tried: Vec<(Region, usize, Vec<Region>)> = Vec::new();
    let mut next = 0usize;
    for (pi, prep) in l.prepared.iter().enumerate() {
        let (li, z) = (prep.li, prep.level.z);
        // This level's faces with their plans: a face's own (`None`: no material), or the plans
        // of its parts off the column over it.
        let mut work: Vec<(Cow<Seen>, Option<Cow<Planned>>)> = Vec::new();
        let mut left_here: Vec<Region> = Vec::new();
        while faces.get(next).is_some_and(|f| f.0 == pi) {
            let i = next;
            next += 1;
            let (Some(s), Some((_, face))) = (
                seen.get(i).and_then(Option::as_ref),
                faces.get(i).and_then(face_of),
            ) else {
                continue;
            };
            let planned = plan_of.get(i).copied().flatten().and_then(|k| plans.get(k));
            let rest = left_by(&s.material, planned).map_err(geo)?;
            let over = match uncut.last() {
                Some(u) => common(&u.2, std::slice::from_ref(face)).map_err(geo)?,
                None => Vec::new(),
            };
            let meets = matches!(planned, Some(Some(_)))
                && !over.is_empty()
                && stands(
                    &pathcraft_geom::difference(&over, &rest, OffsetLimits::default())
                        .map_err(geo)?,
                )
                .map_err(geo)?;
            if !meets {
                left_here.extend(rest);
                work.push((Cow::Borrowed(s), planned.map(Cow::Borrowed)));
                continue;
            }
            // The column first, a step at a time from the highest level whose material left
            // reaches into the face, each step planned with this face (which keeps the tool
            // off everything of the part above that level too) on that level's material left,
            // less what still stands above it.
            let mut first = uncut.len();
            for (j, u) in uncut.iter().enumerate() {
                if stands(&common(&u.2, std::slice::from_ref(face)).map_err(geo)?).map_err(geo)? {
                    first = j;
                    break;
                }
            }
            for j in first..uncut.len() {
                let keep = match j.checked_sub(1).and_then(|k| uncut.get(k)) {
                    Some(u) => over_face(&u.2, face).map_err(geo)?,
                    None => Vec::new(),
                };
                let parts = off(face, &keep).map_err(geo)?;
                let Some(&(lj, zj, _)) = uncut.get(j) else {
                    continue;
                };
                for part in &parts {
                    let Some(u) = uncut.get(j) else {
                        continue;
                    };
                    let mat = common(&u.2, std::slice::from_ref(part)).map_err(geo)?;
                    if !stands(&mat).map_err(geo)? {
                        continue;
                    }
                    let key = (part.clone(), j, mat.clone());
                    if tried.contains(&key) {
                        continue;
                    }
                    tried.push(key);
                    ctx.checkpoint()?;
                    let Some(mut sj) = see(part, zj)? else {
                        continue;
                    };
                    sj.material = mat.clone();
                    if no_steps() {
                        continue;
                    }
                    // A step that cannot be planned leaves the column standing: the face keeps
                    // off it below, and it is reported.
                    let pj = match plan_on(part, &sj, zj) {
                        Ok(p) => p,
                        Err(Fail::Cancelled) => return Err(crate::cancelled(op)),
                        Err(_) => continue,
                    };
                    let cut = pathcraft_geom::difference(
                        &mat,
                        &left_by(&mat, Some(&pj)).map_err(geo)?,
                        OffsetLimits::default(),
                    )
                    .map_err(geo)?;
                    if let Some(u) = uncut.get_mut(j) {
                        u.2 = pathcraft_geom::difference(&u.2, &cut, OffsetLimits::default())
                            .map_err(geo)?;
                    }
                    let mut todo: Vec<&LevelPlan> = Vec::new();
                    for (_, lp) in pj.iter().flat_map(|(_, v)| v) {
                        tally(&mut report, &mut at_min, &mut at_max, lp, zj);
                        if !lp.chains.is_empty() {
                            todo.push(lp);
                        }
                    }
                    out.level(todo, zj, lj, ctx)?;
                }
            }
            // Then the face, its passes kept off what still stands over its layer: that stays,
            // and is reported.
            let keep = match uncut.last() {
                Some(u) => over_face(&u.2, face).map_err(geo)?,
                None => Vec::new(),
            };
            let staying = staying(&s.material, &keep).map_err(geo)?;
            for g in &staying {
                if let Some(p) = g.outer().vertices().first() {
                    tall.push(Piece {
                        at: p.p,
                        area: g.area(),
                        z,
                    });
                }
            }
            left_here.extend(staying);
            for part in off(face, &keep).map_err(geo)? {
                ctx.checkpoint()?;
                let Some(sp) = see(&part, z)? else {
                    continue;
                };
                if sp.material.is_empty() {
                    work.push((Cow::Owned(sp), None));
                    continue;
                }
                let pp = plan_on(&part, &sp, z).map_err(|f| fail(f, z))?;
                left_here.extend(left_by(&sp.material, Some(&pp)).map_err(geo)?);
                work.push((Cow::Owned(sp), Some(Cow::Owned(pp))));
            }
        }
        // This level's faces that have a plan with chains, and what the others report.
        let mut todo: Vec<&LevelPlan> = Vec::new();
        for (s, planned) in &work {
            let kept_closed = matches!(planned.as_deref(), Some(Some((true, _))));
            let pieces = if kept_closed {
                &s.closed_pieces
            } else {
                &s.pieces
            };
            unreachable.extend(pieces.iter().map(|&(at, area)| Piece { at, area, z }));
            let Some(planned) = planned.as_deref() else {
                continue;
            };
            let Some((_, planned)) = planned else {
                // No room for a pass: the whole of the face's material stays.
                let area: f64 = s.material.iter().map(Region::area).sum();
                if let Some(at) = s
                    .material
                    .iter()
                    .find_map(|g| Some(g.outer().vertices().first()?.p))
                {
                    narrow.push(Piece { at, area, z });
                }
                continue;
            };
            for (face_corners, lp) in planned {
                // A corner of the stock's grown outline is air.
                let real = || face_corners.iter().filter(|(p, _)| in_stock(*p));
                for &(at, area) in real() {
                    // A piece larger than any corner's sliver is a part of the region too narrow
                    // for a pass: a warning, like a whole region that narrow.
                    let list = if area > NECK_AREA * l.radius * l.radius {
                        &mut narrow
                    } else {
                        &mut corners
                    };
                    list.push(Piece { at, area, z });
                }
                report
                    .corners
                    .extend(real().map(|&(p, area)| (li, p, area)));
                left.extend(lp.left.iter().map(|&(at, area)| Piece { at, area, z }));
                report.left.extend(lp.left.iter().map(|&(at, area)| Left {
                    region: li,
                    z,
                    at,
                    area,
                }));
                tally(&mut report, &mut at_min, &mut at_max, lp, z);
                if !lp.chains.is_empty() {
                    todo.push(lp);
                }
            }
        }
        out.level(todo, z, li, ctx)?;
        uncut.push((li, z, left_here));
    }
    let chains = out.chains;

    let mut diagnostics = super::report(&unreachable, l.radius, &format!("{op}/geometry"));
    let target = planner.target;
    diagnostics.extend(super::noted(
        &left,
        l.radius,
        &super::Note {
            severity: Severity::Warning,
            code: code::ENGAGEMENT_LIMITED,
            pointer: &at,
        },
        &|at, levels, area| {
            format!(
                "material near ({}, {}) {levels} is left uncut (up to {} mm² per level): the \
                 tool reaches it, but not within the engagement target of {target}° (a place \
                 without room for a loop)",
                num(at.x),
                num(at.y),
                num(area)
            )
        },
        &|n| format!("{n} more places are left uncut for the engagement target of {target}°"),
    ));
    diagnostics.extend(super::noted(
        &narrow,
        l.radius,
        &super::Note {
            severity: Severity::Warning,
            code: code::ENGAGEMENT_LIMITED,
            pointer: &at,
        },
        &|at, levels, area| {
            format!(
                "the material near ({}, {}) {levels} lies where the tool has no room for a pass \
                 with a corner radius of {} mm; it is not cut (about {} mm² per level)",
                num(at.x),
                num(at.y),
                num(l.corner_radius),
                num(area)
            )
        },
        &|n| format!("{n} more places without room for a pass are not cut"),
    ));
    diagnostics.extend(super::noted(
        &tall,
        l.radius,
        &super::Note {
            severity: Severity::Warning,
            code: code::ENGAGEMENT_LIMITED,
            pointer: &at,
        },
        &|at, levels, area| {
            format!(
                "material near ({}, {}) {levels} is left uncut (up to {} mm² per level): the \
                 levels above left it, so it stands more than one step over the level, and the \
                 passes keep off it rather than cut deeper than the step-down",
                num(at.x),
                num(at.y),
                num(area)
            )
        },
        &|n| format!("{n} more places standing more than one step over a level are not cut"),
    ));
    diagnostics.extend(super::noted(
        &corners,
        l.radius,
        &super::Note {
            severity: Severity::Info,
            code: code::ENGAGEMENT_LIMITED,
            pointer: &at,
        },
        &|at, levels, area| {
            format!(
                "material near ({}, {}) {levels} stays in a corner (up to {} mm² per level): the \
                 pass along the walls keeps a corner radius of {} mm, since a sharper turn \
                 cannot be cut within an engagement target",
                num(at.x),
                num(at.y),
                num(area),
                num(l.corner_radius)
            )
        },
        &|n| format!("{n} more such corners"),
    ));
    diagnostics.extend(crate::adaptive::scale_notes(at_min, at_max, &at));
    Ok((chains, diagnostics, report))
}

/// What the levels have put out so far: the chains, their points, where each level's tool went
/// and where the tool stands.
struct Emit<'a, 'b> {
    l: &'a Levels<'b>,
    chains: Vec<Chain>,
    points: usize,
    swept: Vec<Swept>,
    tool_at: Option<Vec2>,
}

impl Emit<'_, '_> {
    /// Puts out the chains of `todo` at the level `z` (index `li`): the plan nearest to the tool
    /// comes next, and a plan's chains keep their order (a chain starts in the hole the plunge
    /// before it made).
    fn level(
        &mut self,
        mut todo: Vec<&LevelPlan>,
        z: f64,
        li: usize,
        ctx: &Context,
    ) -> Result<(), StrategyError> {
        let l = self.l;
        let op = ctx.op_pointer.as_str();
        ctx.checkpoint()?;
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        while !todo.is_empty() {
            let start = |lp: &LevelPlan| lp.chains.first().and_then(|c| c.track.first());
            let pick = self.tool_at.map_or(0, |p| {
                todo.iter()
                    .enumerate()
                    .map(|(i, lp)| (i, start(lp).map_or(f64::INFINITY, |s| (s - p).length())))
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                    .map_or(0, |(i, _)| i)
            });
            let lp = todo.remove(pick.min(todo.len().saturating_sub(1)));
            for c in &lp.chains {
                let Some(first) = c.track.first() else {
                    continue;
                };
                self.points = self.points.saturating_add(c.track.pts.len());
                if self.points > MAX_POINTS {
                    return Err(StrategyError::new(
                        code::TOO_LARGE,
                        format!("{op}/geometry"),
                        format!("more than {MAX_POINTS} points"),
                    ));
                }
                // The material over the entry: what the levels before left there, and no
                // higher than the lowest level whose tool stood at the entry itself; a step up a
                // column comes after lower levels, and its tool stands no lower than
                // its own level.
                let stood = self
                    .swept
                    .iter()
                    .filter(|s| s.distance(first).is_some_and(|d| d <= ON_PATH))
                    .map(|s| s.z)
                    .fold(f64::INFINITY, f64::min);
                // Beside the stock is handled below (`beside`), with the edge's clearance.
                let top = material_top(
                    &self.swept,
                    l.start_top,
                    first,
                    l.radius,
                    &|rho| ctx.tool.profile(rho + super::CHORD_TOL),
                    None,
                )
                .min(stood)
                .max(z);
                // Beside the stock no material stands over the footprint at any height: the
                // rapid goes down to the level (and its standoff).
                let beside = l
                    .edge
                    .is_some_and(|o| o.outside(first) >= l.radius + o.clearance - EDGE_TOL);
                let top = if beside { z } else { top };
                self.chains.push(crate::adaptive::lift(c, z, top, li));
                if c.track.pts.len() == 1 {
                    segs.push((first, first));
                } else {
                    segments(&c.track, &mut segs);
                }
                self.tool_at = c.track.last();
            }
        }
        ctx.checkpoint()?;
        if !segs.is_empty() {
            self.swept
                .push(Swept::new(z, l.radius.max(1.0), segs, l.radius));
        }
        Ok(())
    }
}

/// What a level plan did, into the report and the feed scale's bounds (at the level `z`).
fn tally(
    report: &mut Report,
    at_min: &mut (usize, Option<Vec3>),
    at_max: &mut (usize, Option<Vec3>),
    lp: &LevelPlan,
    z: f64,
) {
    report.max_engagement_deg = report
        .max_engagement_deg
        .max(lp.max_engagement.to_degrees());
    report.loops += lp.loops;
    report.plunges += lp.plunges;
    report
        .links
        .extend(lp.links.iter().map(|moves| crate::adaptive::Link {
            z,
            moves: moves.clone(),
        }));
    report
        .bridges
        .extend(lp.bridges.iter().map(|moves| crate::adaptive::Link {
            z,
            moves: moves.clone(),
        }));
    for (t, bound) in [(at_min, &lp.at_min), (at_max, &lp.at_max)] {
        t.0 = t.0.saturating_add(bound.0);
        if t.1.is_none() {
            t.1 = bound.1.map(|q| Vec3::new(q.x, q.y, z));
        }
    }
}

/// What a face's plan leaves of its `material`: all of it without a plan, else what none of
/// the plan's parts cut (each part is planned on the whole material).
fn left_by(material: &[Region], planned: Option<&Planned>) -> Result<Vec<Region>, GeomError> {
    let Some(Some((_, plans))) = planned else {
        return Ok(material.to_vec());
    };
    if let [(_, lp)] = plans.as_slice() {
        return Ok(lp.remaining.clone());
    }
    let mut rest = material.to_vec();
    for (_, lp) in plans {
        let cut = pathcraft_geom::difference(material, &lp.remaining, OffsetLimits::default())?;
        rest = pathcraft_geom::difference(&rest, &cut, OffsetLimits::default())?;
    }
    Ok(rest)
}

/// `face` less `keep` opened by [`COLUMN_TOL`] and grown by as much again, so that no boundary
/// of the two coincides: what the levels above left often lies along the part's walls, which
/// bound the face, and a band no wider than twice the tolerance along them (the wall margin)
/// does not count for a column. The opened pieces are grown together ([`offset_regions`]): two
/// pieces closer than twice the growth merge into one region, where grown apart they would
/// overlap, and the difference takes only regions that do not. Where its edges still come so
/// close to the face's that the boolean operation cannot close a boundary, `keep` is grown by
/// twice as much, up to [`OFF_TRIES`] times.
pub(super) fn off(face: &Region, keep: &[Region]) -> Result<Vec<Region>, GeomError> {
    let core = core(keep)?;
    if core.is_empty() {
        return Ok(vec![face.clone()]);
    }
    let mut by = COLUMN_TOL;
    let mut last = None;
    for _ in 0..OFF_TRIES {
        let grown = offset_regions(&core, COLUMN_TOL + by, OffsetLimits::default())?;
        match pathcraft_geom::difference(
            std::slice::from_ref(face),
            &grown,
            OffsetLimits::default(),
        ) {
            Ok(parts) => return Ok(parts),
            Err(e @ GeomError::BooleanFailed { .. }) => last = Some(e),
            Err(e) => return Err(e),
        }
        by *= 2.0;
    }
    Err(last.unwrap_or(GeomError::BooleanFailed {
        at: face.outer().vertices().first().map_or(Vec2::ZERO, |v| v.p),
    }))
}

/// `keep` shrunk by [`COLUMN_TOL`]: what [`off`] grows back and keeps the parts off.
fn core(keep: &[Region]) -> Result<Vec<Region>, GeomError> {
    let mut core = Vec::new();
    for g in keep {
        core.extend(g.offset(-COLUMN_TOL, OffsetLimits::default())?);
    }
    Ok(core)
}

/// The part of `material` that stays standing in `keep`, with [`off`]'s parts the rest of the
/// face: the material in `keep` opened as `off` opens it. A tip of `keep` thinner than twice
/// [`COLUMN_TOL`] falls to a part, whose plan takes its material; counted here as well, it
/// overlapped what that part leaves, and the material the levels left was no set of disjoint
/// regions (corpus 17 at z = -14 with the closed plan kept there, issue #437).
pub(super) fn staying(material: &[Region], keep: &[Region]) -> Result<Vec<Region>, GeomError> {
    common(material, &opened(keep)?)
}

/// `keep` opened by [`COLUMN_TOL`] (shrunk and grown back by as much): the material of it that
/// [`off`] keeps its parts off, which lies at least `COLUMN_TOL` inside what it takes from the
/// face. Tips and bands of `keep` thinner than twice the tolerance are left out: they fall to the
/// parts.
fn opened(keep: &[Region]) -> Result<Vec<Region>, GeomError> {
    let core = core(keep)?;
    if core.is_empty() {
        return Ok(Vec::new());
    }
    offset_regions(&core, COLUMN_TOL, OffsetLimits::default())
}

/// The pieces of `left` (material a level left) of which a part that counts for a column
/// ([`standing`]) lies in `face`, whole: their own edges cross the part's walls, which bound the
/// face, where the face's edges would run along them.
fn over_face(left: &[Region], face: &Region) -> Result<Vec<Region>, GeomError> {
    let mut out = Vec::new();
    for g in left {
        if stands(&common(
            std::slice::from_ref(g),
            std::slice::from_ref(face),
        )?)? {
            out.push(g.clone());
        }
    }
    Ok(out)
}

/// The points of `a` that lie in `b`.
fn common(a: &[Region], b: &[Region]) -> Result<Vec<Region>, GeomError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    let outside = pathcraft_geom::difference(a, b, OffsetLimits::default())?;
    pathcraft_geom::difference(a, &outside, OffsetLimits::default())
}

/// The pieces of `set` that count for a column (module note): wider than twice [`COLUMN_TOL`] and
/// larger than [`COLUMN_MIN_AREA`].
fn standing(set: Vec<Region>) -> Result<Vec<Region>, GeomError> {
    let mut out = Vec::new();
    for g in set {
        if g.area() > COLUMN_MIN_AREA && !g.offset(-COLUMN_TOL, OffsetLimits::default())?.is_empty()
        {
            out.push(g);
        }
    }
    Ok(out)
}

/// Whether `set` holds a piece that counts for a column ([`standing`]).
fn stands(set: &[Region]) -> Result<bool, GeomError> {
    Ok(!standing(set.to_vec())?.is_empty())
}

#[cfg(test)]
thread_local! {
    /// Tests turn the steps up a column off, to see a face keep off it.
    pub(super) static NO_STEPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn no_steps() -> bool {
    NO_STEPS.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn no_steps() -> bool {
    false
}
