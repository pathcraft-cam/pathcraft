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
//! (`adaptive::cost`: each move's length over its feed scale, and each chain about its retract
//! and way down) is kept. The part cuts the passes around the stock into pieces. The tool goes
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
//! a warning). Material a level above left stands over the next level's layer too; that
//! level cuts it at more than one step's depth if its passes meet it, which the engagement
//! angle does not weigh.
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
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;

/// What the walls' corner radius leaves is a part too narrow for a pass, not a corner's
/// sliver, when its area passes this many squares of the tool radius (a corner of 25° leaves
/// about half of one at the default corner radius, a right angle a twentieth).
const NECK_AREA: f64 = 1.0;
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
}

/// One face of a level's region: what the tool cannot reach of it, where the tool centre may
/// go, and the material of the level's layer inside it.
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
    let look = |key: &(usize, usize)| -> Result<Option<Seen>, StrategyError> {
        let Some((p, face)) = face_of(key) else {
            return Ok(None);
        };
        // Material outside the stock (the band the outline was grown by) is air.
        if !material::meets_rect(face, smin, smax) {
            return Ok(None);
        }
        let z = p.level.z;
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
    type Planned = Option<(bool, Vec<(Vec<(Vec2, f64)>, LevelPlan)>)>;
    let plan_face = |&i: &usize| -> Result<Planned, Fail> {
        let (Some((p, face)), Some(s)) = (
            faces.get(i).and_then(face_of),
            seen.get(i).and_then(Option::as_ref),
        ) else {
            return Err(Fail::Geom("a level without its region".to_owned()));
        };
        let closed_plan = |region: &Region, zone: &[Region]| -> Result<Option<_>, Fail> {
            let Some(g) = planner.ground(region, zone, None, &ctx.cancel)? else {
                return Ok(None);
            };
            let lp = planner.clear(&g, &s.material, &ctx.cancel)?;
            Ok(Some((g.corners, lp)))
        };
        // A chain costs about its retract to the safe height and the way back down, as if
        // cut: the rapids are faster than the cut feed, the last step down slower.
        let chain_cost = (2.0 * (ctx.safe_z - p.level.z)).max(0.0);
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
                        if crate::adaptive::cost(&p, chain_cost)
                            < crate::adaptive::cost(&b, chain_cost)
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
        let cost = |plans: &[(Vec<(Vec2, f64)>, LevelPlan)]| -> f64 {
            plans
                .iter()
                .map(|(_, lp)| crate::adaptive::cost(lp, chain_cost))
                .sum()
        };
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

    // 4. The levels in order.
    let mut report = Report::default();
    let mut chains: Vec<Chain> = Vec::new();
    let mut points = 0usize;
    let mut swept: Vec<Swept> = Vec::new();
    let mut tool_at: Option<Vec2> = None;
    let mut unreachable: Vec<Piece> = Vec::new();
    let mut left: Vec<Piece> = Vec::new();
    let mut corners: Vec<Piece> = Vec::new();
    let mut narrow: Vec<Piece> = Vec::new();
    let mut at_min: (usize, Option<Vec3>) = (0, None);
    let mut at_max: (usize, Option<Vec3>) = (0, None);
    let mut next = 0usize;
    for (pi, prep) in l.prepared.iter().enumerate() {
        let (li, z) = (prep.li, prep.level.z);
        // This level's faces that have a plan with chains, and what the others report.
        let mut todo: Vec<&LevelPlan> = Vec::new();
        while faces.get(next).is_some_and(|f| f.0 == pi) {
            let i = next;
            next += 1;
            let Some(s) = seen.get(i).and_then(Option::as_ref) else {
                continue;
            };
            let planned = plan_of.get(i).copied().flatten().and_then(|k| plans.get(k));
            let kept_closed = matches!(planned, Some(Some((true, _))));
            let pieces = if kept_closed {
                &s.closed_pieces
            } else {
                &s.pieces
            };
            unreachable.extend(pieces.iter().map(|&(at, area)| Piece { at, area, z }));
            let Some(planned) = planned else {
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
                for (tally, bound) in [(&mut at_min, &lp.at_min), (&mut at_max, &lp.at_max)] {
                    tally.0 = tally.0.saturating_add(bound.0);
                    if tally.1.is_none() {
                        tally.1 = bound.1.map(|q| Vec3::new(q.x, q.y, z));
                    }
                }
                if !lp.chains.is_empty() {
                    todo.push(lp);
                }
            }
        }
        // The face nearest to the tool comes next; a face's chains keep their order (a chain
        // starts in the hole the plunge before it made).
        ctx.checkpoint()?;
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        while !todo.is_empty() {
            let start = |lp: &LevelPlan| lp.chains.first().and_then(|c| c.track.first());
            let pick = tool_at.map_or(0, |p| {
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
                points = points.saturating_add(c.track.pts.len());
                if points > MAX_POINTS {
                    return Err(StrategyError::new(
                        code::TOO_LARGE,
                        format!("{op}/geometry"),
                        format!("more than {MAX_POINTS} points"),
                    ));
                }
                // The material over the entry: what the levels above left there, and no
                // higher than the lowest level whose tool stood at the entry itself.
                let stood = swept
                    .iter()
                    .filter(|s| s.distance(first).is_some_and(|d| d <= ON_PATH))
                    .map(|s| s.z)
                    .fold(f64::INFINITY, f64::min);
                let top = material_top(&swept, l.start_top, first, l.radius, &|rho| {
                    ctx.tool.profile(rho + super::CHORD_TOL)
                })
                .min(stood);
                // Beside the stock no material stands over the footprint at any height: the
                // rapid goes down to the level (and its standoff).
                let beside = l
                    .edge
                    .is_some_and(|o| o.outside(first) >= l.radius + o.clearance - EDGE_TOL);
                let top = if beside { z } else { top };
                chains.push(crate::adaptive::lift(c, z, top, li));
                if c.track.pts.len() == 1 {
                    segs.push((first, first));
                } else {
                    segments(&c.track, &mut segs);
                }
                tool_at = c.track.last();
            }
        }
        ctx.checkpoint()?;
        if !segs.is_empty() {
            swept.push(Swept::new(z, l.radius.max(1.0), segs, l.radius));
        }
    }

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
