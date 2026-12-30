//! Z-level roughing: a 3D part cleared level by level from the top, each level pocketed with the
//! allowance left on the part.
//!
//! Source: Z-level (contour-parallel) rough cutting of sculptured parts as described in
//! B. K. Choi, R. B. Jerard, "Sculptured Surface Machining: Theory and Applications", Kluwer
//! 1998, the chapter on rough cutting: the part is sliced at the step-down levels and each level's
//! machining region (stock section minus part section, offset by the cutter radius and the
//! allowance) is cleared with a 2D pocketing pattern. For a tool along +Z the region a level must
//! keep out of is not only the part's section there but everything the part has above it
//! (overhangs), the projection of the part above the level (`material`). Each level is pocketed
//! with the M1 pocket (`pocket::clear`, after M. Held, "On the Computational Geometry of Pocket
//! Machining", LNCS 500, Springer 1991). Unreachable material is the opening of the region by
//! the tool (J. Serra, "Image Analysis and Mathematical Morphology", Academic Press 1982, ch. II;
//! `rest`).
//!
//! The rule that keeps the allowance: a level with its tip at height z keeps the tool centre
//! `radius + allowance_xy + WALL_MARGIN` away (in the plane) from every point of the part above
//! `z − allowance_z − WALL_MARGIN`. Every part point is then either that far beside the tool or
//! that far below its tip, so the tool stays at least the smaller allowance away from the part
//! everywhere, and never closer than `allowance_z` above any part surface within its footprint
//! grown by `allowance_xy` (the floor rule). The rule treats the cutter as the cylinder of its
//! radius from the tip up, which holds a ball or bull-nose end mill as well: they leave more
//! material (their corner radius) and never less.
//!
//! The material a rapid descent must stop above (`Chain::material_top`) is measured, not
//! assumed: at points around the chain's start, the lowest a cutter of an earlier level reached
//! (its tip height plus its profile at the point's distance from that level's path).
//!
//! A level's passes are cleared as a pocket's: sliver rings the other passes make redundant are
//! left out (`sliver`), then the edge ring is checked (`edge`), and the passes left are joined
//! into chains as the pocket joins them (`pocket::settle`), so a level needs an entry only where
//! no join reaches.
//!
//! **Rest roughing** (`rest`): each level clears only the material the earlier operations of
//! the setup left there, grown by the tool's reach (`leftover`, [`crate::rest3d`]); the
//! material under an entry is also bounded by the in-process heightfield.
//!
//! **Adaptive passes** (`adaptive`): each level's region is cleared with the passes of
//! `crate::adaptive` on the material of the level's layer, within an engagement target
//! (the module `adaptive` here).

pub mod slice;

mod adaptive;

pub use adaptive::MORPH_MARGIN;
mod edge;
mod leftover;
pub(crate) mod material;
mod sliver;
#[cfg(test)]
mod tests;

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::WALL_MARGIN;
use crate::code;
use crate::facing::DEFAULT_STEP_DOWN;
use crate::fixed_axis;
use crate::pocket;
use crate::pocket::ClearError;
use crate::pocket::Clearing;
use crate::rest;
use crate::rest3d::Rest;
use crate::track::Bend2;
use crate::track::Track;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_job::CutDirection;
use pathcraft_job::PocketPattern;
use pathcraft_job::Selection;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Cutter;
use std::collections::BTreeMap;

/// The default distance between passes, as a fraction of the effective diameter.
pub const DEFAULT_STEPOVER: f64 = 0.4;
/// The largest stepover: with at most half the diameter between offset rings the innermost ring
/// leaves no island, so each level clears what the next one starts from.
pub const MAX_STEPOVER: f64 = 0.5;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = pocket::MAX_LEVELS;
const MAX_ARRANGE_SEGMENTS: usize = 4_000_000;
/// Two levels closer than this (mm) are one.
const SAME_LEVEL: f64 = 1e-6;
/// Spacing (mm, at most) of the points at which the material under an entry is measured.
const SAMPLE: f64 = 0.1;
/// Arcs of the paths become chords within this (mm) where the material under an entry is
/// measured; the cutter's reach there is shortened by it.
pub(crate) const CHORD_TOL: f64 = 0.002;
/// Unreachable pieces closer than this many tool radii are one place.
const SAME_PLACE: f64 = 1.0;
/// At most this many unreachable places are reported one by one; the rest are counted.
const MAX_REPORTED: usize = 20;

/// The parameters of a Z-level roughing operation.
#[derive(Debug, Clone, PartialEq)]
pub struct ZLevel {
    /// Distance between passes as a fraction of the effective tool diameter, above 0 and at most
    /// [`MAX_STEPOVER`].
    pub stepover: f64,
    pub pattern: PocketPattern,
    /// Pass direction of `zigzag` in degrees from +X, counter-clockwise seen from +Z.
    pub angle: f64,
    pub direction: CutDirection,
    /// Clear only the material the earlier operations of the setup left (`leftover`).
    pub rest: bool,
    /// Clear each level with adaptive clearing's passes and these parameters (the module
    /// `adaptive`); `stepover`, `pattern`, `angle` and `direction` above then shape nothing
    /// (the job format refuses them changed), and `rest` with it is `unsupported`.
    pub adaptive: Option<pathcraft_job::Adaptive>,
}

impl ZLevel {
    /// The parameters of a job's `zlevel` operation.
    pub fn of(z: &pathcraft_job::Zlevel) -> ZLevel {
        ZLevel {
            stepover: z.stepover,
            pattern: z.pattern,
            angle: z.angle,
            direction: z.direction,
            rest: z.rest,
            adaptive: z.adaptive.clone(),
        }
    }
}

impl Default for ZLevel {
    fn default() -> Self {
        ZLevel {
            stepover: DEFAULT_STEPOVER,
            pattern: PocketPattern::default(),
            angle: 0.0,
            direction: CutDirection::default(),
            rest: false,
            adaptive: None,
        }
    }
}

/// One level: the tool's tip height and the height above which the part keeps the tool away.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Level {
    z: f64,
    h: f64,
}

/// A level of the material chain: its index among the levels, the level, the material there
/// and the leftover a rest pass clears around (an index into the leftovers).
struct Prepared {
    li: usize,
    level: Level,
    material: Vec<pathcraft_geom::Region>,
    left: Option<usize>,
}

/// What one face of a level's material needs: the material the tool cannot reach there and
/// the clearing paths, each with the room for a helix at its start.
#[derive(Default)]
struct FaceWork {
    pieces: Vec<Piece>,
    paths: Vec<(Track, f64)>,
    /// The edge ring left out or reduced to corners (`edge`), with its level and first point.
    edges: Vec<(f64, edge::Outcome, Vec2)>,
    /// The sliver rings left out (`sliver`): the level, how many and the first one's start.
    slivers: Vec<(f64, usize, Vec2)>,
}

/// Where earlier levels' tool centres went, for measuring the material they left.
struct Swept {
    z: f64,
    cell: f64,
    segs: Vec<(Vec2, Vec2)>,
    grid: BTreeMap<(i64, i64), Vec<u32>>,
}

impl Swept {
    fn new(z: f64, cell: f64, segs: Vec<(Vec2, Vec2)>, reach: f64) -> Swept {
        let mut grid: BTreeMap<(i64, i64), Vec<u32>> = BTreeMap::new();
        for (i, &(a, b)) in segs.iter().enumerate() {
            let lo = a.min(b) - Vec2::new(reach, reach);
            let hi = a.max(b) + Vec2::new(reach, reach);
            let (x0, y0) = cell_of(lo, cell);
            let (x1, y1) = cell_of(hi, cell);
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        Swept {
            z,
            cell,
            segs,
            grid,
        }
    }

    /// The distance from `p` to the nearest path segment, if one is within the reach the grid
    /// was built for.
    fn distance(&self, p: Vec2) -> Option<f64> {
        let ids = self.grid.get(&cell_of(p, self.cell))?;
        ids.iter()
            .filter_map(|&i| self.segs.get(i as usize))
            .map(|&(a, b)| seg_dist(p, a, b))
            .reduce(f64::min)
    }
}

fn cell_of(p: Vec2, cell: f64) -> (i64, i64) {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// The moves of a track as straight segments, its arcs as chords within [`CHORD_TOL`].
pub(crate) fn segments(t: &Track, out: &mut Vec<(Vec2, Vec2)>) {
    for (k, w) in t.pts.windows(2).enumerate() {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
            continue;
        };
        match t.bends.get(k).copied().unwrap_or(Bend2::Straight) {
            Bend2::Straight => out.push((a, b)),
            Bend2::Arc { center, ccw } => {
                let (r0, r1) = (a - center, b - center);
                let r = r0.length();
                let (a0, a1) = (m::atan2(r0.y, r0.x), m::atan2(r1.y, r1.x));
                let turn = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(2.0 * m::PI);
                let step = 2.0 * m::acos(1.0 - (CHORD_TOL / r.max(CHORD_TOL)).min(1.0));
                let n = (turn / step.max(1e-6)).ceil().clamp(1.0, 10_000.0) as usize;
                let sign = if ccw { 1.0 } else { -1.0 };
                let mut prev = a;
                for i in 1..n {
                    let ang = a0 + sign * turn * (i as f64 / n as f64);
                    let q = center + Vec2::new(m::cos(ang), m::sin(ang)) * r;
                    out.push((prev, q));
                    prev = q;
                }
                out.push((prev, b));
            }
        }
    }
}

/// An unreachable piece of material: where, how large, at which level.
#[derive(Debug, Clone, Copy)]
struct Piece {
    at: Vec2,
    area: f64,
    z: f64,
}

fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

/// Plans Z-level roughing of `part` (a closed mesh in the workpiece frame, like
/// `Context::planar`) inside the stock of `ctx`.
///
/// Heights: `top` (default: the stock top; the first level lies one step below it), `bottom`
/// (default: the part's lowest point, at least the stock bottom; below the stock bottom is an
/// error), `step_down` (default a quarter of the effective diameter, at most the flute length),
/// `allowance_xy` and `allowance_z` (default 0). Levels are spread evenly from `top` to
/// `bottom`, the last on `bottom`, and every horizontal face of the part between them gets a level
/// of its own at its height plus `allowance_z`, so floors keep exactly the allowance.
pub fn plan(z: &ZLevel, ctx: &Context, part: &Mesh) -> Result<Plan, StrategyError> {
    plan_with_report(z, ctx, part).map(|(p, _)| p)
}

/// [`plan`], with what the adaptive passes did beside their chains (`None` without `adaptive`;
/// a piece's `region` is the index of its level).
pub fn plan_with_report(
    z: &ZLevel,
    ctx: &Context,
    part: &Mesh,
) -> Result<(Plan, Option<crate::adaptive::Report>), StrategyError> {
    plan_morphed(z, ctx, part, Some(MORPH_MARGIN))
}

/// [`plan_with_report`] with the adaptive levels' morphed passes kept within `morph` of the
/// cheapest other plan, or left out with `None` (tests of the other plans).
pub(crate) fn plan_morphed(
    z: &ZLevel,
    ctx: &Context,
    part: &Mesh,
    morph: Option<f64>,
) -> Result<(Plan, Option<crate::adaptive::Report>), StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = fixed_axis(&ctx.tool_axis, op)?;
    let err =
        |code, field: &str, msg: String| Err(StrategyError::new(code, format!("{op}{field}"), msg));
    let tool = &ctx.tool;
    let d = tool.effective_diameter();
    let radius = d / 2.0;
    let mut diagnostics = Vec::new();
    if z.adaptive.is_some() {
        // The engagement of a level move is that of a cylinder; a rounded tip cuts otherwise.
        crate::flat_end_mill(ctx, "z-level roughing with adaptive passes")?;
        if z.rest {
            return err(
                code::UNSUPPORTED,
                "/kind/zlevel/rest",
                "adaptive passes already clear only the material the earlier operations left \
                 on each level; remove `rest` or `adaptive`"
                    .to_owned(),
            );
        }
    }
    match tool.effective_cutter() {
        Cutter::Flat { .. } => {}
        c @ (Cutter::Vbit { .. }
        | Cutter::Chamfer { .. }
        | Cutter::Engraver { .. }
        | Cutter::ThreadMill { .. }
        | Cutter::Drill { .. }) => {
            return err(
                code::UNSUPPORTED,
                "/tool",
                format!(
                    "z-level roughing models flat, ball and bull-nose end mills, not a cutter of \
                     kind `{}` ({})",
                    c.kind(),
                    c.kind_name()
                ),
            );
        }
        c @ (Cutter::Ball { .. } | Cutter::Bull { .. }) => {
            let r = c.corner_radius().unwrap_or(0.0);
            let half = z.stepover * d / 2.0;
            let scallop = tool.profile(half).unwrap_or(r);
            diagnostics.push(Diagnostic {
                severity: Severity::Info,
                code: code::ROUNDED_CUTTER,
                pointer: format!("{op}/tool"),
                message: format!(
                    "a {} keeps the clearance of a flat end mill of its diameter and leaves \
                     more material: its corner radius ({} mm) at the foot of every level's walls \
                     and up to {} mm between passes on each level's floor",
                    c.kind_name(),
                    num(r),
                    num(scallop)
                ),
                at: None,
            });
        }
    }

    if !(z.stepover > 0.0 && z.stepover <= MAX_STEPOVER) {
        return err(
            code::INVALID_VALUE,
            "/kind/zlevel/stepover",
            format!(
                "{} is not above 0 and at most {MAX_STEPOVER} (with more, the innermost ring of a \
                 level can leave an island the next level runs into)",
                z.stepover
            ),
        );
    }
    if !z.angle.is_finite() {
        return err(
            code::INVALID_VALUE,
            "/kind/zlevel/angle",
            format!("{} is not a finite angle", z.angle),
        );
    }
    let h = ctx.heights;
    let allowance = |v: Option<f64>, field: &str| -> Result<f64, StrategyError> {
        let a = v.unwrap_or(0.0);
        if a.is_finite() && a >= 0.0 {
            Ok(a)
        } else {
            Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/heights/{field}"),
                format!("{a} is not a finite allowance of at least 0"),
            ))
        }
    };
    let a_xy = allowance(h.allowance_xy, "allowance_xy")?;
    let a_z = allowance(h.allowance_z, "allowance_z")?;
    let base = radius + a_xy + WALL_MARGIN;
    let adaptive = match &z.adaptive {
        Some(a) => {
            let a = crate::adaptive_params(a, ctx);
            let planner = crate::adaptive::Planner::new(
                &a,
                d,
                base,
                tool.ramp_limit() >= 90.0,
                &format!("{op}/kind/zlevel/adaptive"),
            )?;
            Some((planner, a.corner_radius))
        }
        None => None,
    };

    let select = match &ctx.select {
        Selection::All => None,
        Selection::Faces(_) => Some("faces"),
        Selection::Edges(_) => Some("edges"),
        Selection::Curves(_) => Some("curves"),
        Selection::Regions(_) => Some("regions"),
    };
    if let Some(kind) = select {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/geometry/select/{kind}"),
            "Z-level roughing clears the whole part (`all`); selecting parts of it is not \
             implemented yet",
        ));
    }
    slice::check_closed(part).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry/part"),
            e.to_string(),
        )
    })?;

    let stock = ctx.stock;
    let stock_top = stock.max.z;
    let top = h.top.unwrap_or(stock_top);
    if !top.is_finite() || top < stock_top {
        return err(
            code::INVALID_VALUE,
            "/heights/top",
            format!(
                "{top} is below the stock top {stock_top}: the first level would cut more than \
                 one step"
            ),
        );
    }
    let bottom = h.bottom.unwrap_or(part.bbox().min.z.max(stock.min.z));
    if !bottom.is_finite() || bottom < stock.min.z {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!("{bottom} is below the stock bottom {}", stock.min.z),
        );
    }
    if bottom >= top {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!("{bottom} is not below the top {top}"),
        );
    }
    let step = h.step_down.unwrap_or(DEFAULT_STEP_DOWN * d);
    if !(step.is_finite() && step > 0.0) {
        return err(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!("{step} is not a positive step"),
        );
    }
    if step > tool.flute_length {
        return err(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!(
                "{step} mm is more than the flute length {} mm",
                tool.flute_length
            ),
        );
    }
    // How deep the tool goes into the stock (levels above it cut air).
    let depth = stock_top - bottom;
    if depth > tool.stickout {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!(
                "the roughing is {} mm deep, more than the tool's stickout {} mm: the holder \
                 would reach the stock",
                num(depth),
                tool.stickout
            ),
        );
    }
    diagnostics.extend(crate::flute_depth(
        ctx,
        "the roughing",
        depth,
        crate::Walls::Levels,
    )?);

    let levels = levels(part, top, bottom, step, a_z)?;
    let levels: Vec<Level> = levels.into_iter().filter(|l| l.z < stock_top).collect();
    let rest = if z.rest {
        Some(Rest::prepare(ctx, axis, "/kind/zlevel/rest")?)
    } else {
        None
    };

    let clearing = Clearing {
        base,
        over: z.stepover * d,
        pattern: z.pattern,
        angle: z.angle,
        reverse: z.direction == CutDirection::Conventional,
        helix_r: ctx.helix_r,
        join: true,
    };
    // The passes as they come, changed below before they are joined and entered (`settle`).
    let raw = Clearing {
        helix_r: None,
        join: false,
        ..clearing
    };
    let (smin, smax) = (stock.min.xy(), stock.max.xy());
    let in_stock = |p: Vec2| p.x > smin.x && p.x < smax.x && p.y > smin.y && p.y < smax.y;
    let geo_at = format!("{op}/geometry/part");
    let geo = |e: String| StrategyError::new(code::INVALID_VALUE, geo_at.clone(), e);
    let big = |e: String| StrategyError::new(code::TOO_LARGE, geo_at.clone(), e);

    // Adaptive levels open beside the stock reach beyond it (`adaptive::edge`).
    let edge = match (&adaptive, levels.last()) {
        (Some((planner, _)), Some(lowest)) => {
            adaptive::edge(ctx, radius, planner.stepover * d, lowest.z)
        }
        _ => None,
    };
    // The material chain, level by level from the top: each level's material is the one above
    // it minus what the part keeps there, so it runs in order. It stops where the material runs
    // out or at its first error, which is returned once the levels before it are done.
    let grow = base + edge.map_or(0.0, |o| o.reach + o.slack);
    let initial = vec![material::grown_rect(smin, smax, grow).map_err(|e| geo(e.to_string()))?];
    let mut prepared: Vec<Prepared> = Vec::new();
    let mut chain_end: Option<StrategyError> = None;
    let mut h_prev = f64::INFINITY;
    for (li, level) in levels.iter().enumerate() {
        let above = prepared.last().map_or(&initial, |p| &p.material);
        if above.is_empty() {
            break;
        }
        let next = (|| -> Result<_, StrategyError> {
            ctx.checkpoint()?;
            let slab = material::slab(part, level.h, h_prev);
            let section = slice::section(part, level.h).map_err(|e| geo(e.to_string()))?;
            ctx.checkpoint()?;
            let m = material::subtract(above, &slab, &section, MAX_ARRANGE_SEGMENTS, &ctx.cancel)
                .map_err(|e| match e {
                material::SubtractError::Geom(e) => {
                    geo(format!("the material at z = {}: {e}", num(level.z)))
                }
                material::SubtractError::Cancelled => crate::cancelled(op),
            })?;
            ctx.checkpoint()?;
            Ok(m)
        })();
        let material = match next {
            Ok(m) => m,
            // A cancel stops the run here: nothing after it is planned.
            Err(e) if e.code == code::CANCELLED => return Err(e),
            Err(e) => {
                chain_end = Some(e);
                break;
            }
        };
        h_prev = level.h;
        prepared.push(Prepared {
            li,
            level: *level,
            material,
            left: None,
        });
    }

    if let Some((planner, corner_radius)) = &adaptive {
        if let Some(e) = chain_end {
            return Err(e);
        }
        let (chains, notes, report) = adaptive::clear(
            planner,
            &adaptive::Levels {
                ctx,
                axis,
                prepared: &prepared,
                radius,
                base,
                a_xy,
                start_top: stock_top.max(top),
                corner_radius: *corner_radius,
                edge,
                morph,
            },
        )?;
        diagnostics.extend(notes);
        if chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no level has material the tool can cut within the engagement target".to_owned(),
            );
        }
        return Ok((
            Plan {
                toolpath: Toolpath {
                    axis,
                    chains,
                    reorder: false,
                    links: Vec::new(),
                },
                diagnostics,
            },
            Some(report),
        ));
    }

    // A rest pass's leftovers: the sections of the earlier operations' material, one for each
    // level whose section differs from the one above it (`leftover::same_section`), each on its
    // own core. A level whose leftover fails ends the chain there.
    let mut leftovers: Vec<leftover::Leftover> = Vec::new();
    if let Some(r) = &rest {
        let mut fresh: Vec<usize> = Vec::new();
        let mut leftover_z: Option<f64> = None;
        for (pi, p) in prepared.iter_mut().enumerate() {
            let z = p.level.z;
            if !matches!(leftover_z, Some(z_prev) if leftover::same_section(r, z, z_prev)) {
                fresh.push(pi);
                leftover_z = Some(z);
            }
            p.left = fresh.len().checked_sub(1);
        }
        let of = |&pi: &usize| {
            let z = prepared.get(pi).map_or(f64::NAN, |p| p.level.z);
            // The level above this one, whose material was its own to take.
            let above = pi
                .checked_sub(1)
                .and_then(|up| prepared.get(up))
                .map(|p| p.level.z)
                .filter(|a| *a > z);
            leftover::leftover(r, axis, z, above, radius, base).map_err(|e| match e {
                leftover::LeftoverError::Material(e) => e,
                leftover::LeftoverError::Geom(e) => geo(format!(
                    "the material left at z = {} by the earlier operations: {e}",
                    num(z)
                )),
            })
        };
        let found = crate::par::map_until(&fresh, of, Result::is_err);
        let mut failed: Option<(usize, StrategyError)> = None;
        for (pi, l) in fresh.iter().zip(found) {
            match l.unwrap_or_else(|| of(pi)) {
                Ok(l) => leftovers.push(l),
                Err(e) => {
                    failed = Some((*pi, e));
                    break;
                }
            }
        }
        if let Some((pi, e)) = failed {
            prepared.truncate(pi);
            chain_end = Some(e);
        }
    }

    // What each face of each level's material needs, on several cores (`crate::par`): the
    // target, the material the tool cannot reach, and the clearing paths. Each face is planned
    // with a point budget of its own; the shared budget is taken in order below, and a face
    // whose own planning failed or that would overrun what the faces before it left is planned
    // again in order with that budget, which gives exactly the sequential result.
    let faces: Vec<(usize, usize)> = prepared
        .iter()
        .enumerate()
        .flat_map(|(pi, p)| (0..p.material.len()).map(move |fi| (pi, fi)))
        .collect();
    let face_work = |&(pi, fi): &(usize, usize),
                     budget: &mut usize|
     -> Result<Option<FaceWork>, StrategyError> {
        let (Some(p), Some(face)) = (
            prepared.get(pi),
            prepared.get(pi).and_then(|p| p.material.get(fi)),
        ) else {
            return Ok(None);
        };
        let level = p.level;
        let left = p.left.and_then(|i| leftovers.get(i));
        // Material outside the stock (the band the outline was grown by) is air.
        if !material::meets_rect(face, smin, smax) {
            return Ok(None);
        }
        let mut out = FaceWork::default();
        ctx.checkpoint()?;
        let at_level = |e: pathcraft_geom::GeomError| {
            geo(format!("the material at z = {}: {e}", num(level.z)))
        };
        for (p, area) in unreached(ctx, face, a_xy, radius, &at_level)? {
            // A rest pass reports only what is still there.
            let left_there = left.is_none_or(|l| l.left.iter().any(|r| r.contains(p)));
            if in_stock(p) && left_there {
                out.pieces.push(Piece {
                    at: p,
                    area,
                    z: level.z,
                });
            }
        }
        // A rest level clears only the face's part around the leftover.
        let regions = match left {
            Some(l) => leftover::within(face, &l.grown).map_err(at_level)?,
            None => vec![face.clone()],
        };
        for region in &regions {
            let zone = region
                .offset(-base, OffsetLimits::default())
                .map_err(at_level)?;
            if zone.is_empty() {
                continue;
            }
            ctx.checkpoint()?;
            let clear_err = |e| match e {
                ClearError::Geom(e) => geo(format!("the material at z = {}: {e}", num(level.z))),
                ClearError::TooLarge(e) => big(e),
                ClearError::Cancelled => crate::cancelled(op),
            };
            let found =
                pocket::clear(region, &zone, &raw, budget, &ctx.cancel).map_err(clear_err)?;
            // Rings the other passes make redundant (`sliver`); the edge ring is checked next.
            let kept = |t: &Track| edge::kept_part(t, smin, smax);
            let (found, slivers, first) = sliver::drop(found, region, radius, &kept);
            if let Some(p) = first {
                out.slivers.push((level.z, slivers, p));
            }
            // A ring on the stock edge that cuts nothing more (`edge`).
            let (found, outcome) = edge::reduce(found, region, smin, smax, radius, base)
                .map_err(|e| geo(format!("the material at z = {}: {e}", num(level.z))))?;
            if let Some((o, p)) = outcome {
                out.edges.push((level.z, o, p));
            }
            let settled =
                pocket::settle(found, &zone, &clearing, budget, &ctx.cancel).map_err(clear_err)?;
            out.paths.extend(settled);
        }
        Ok(Some(out))
    };
    let planned = crate::par::map_until(
        &faces,
        |face| {
            let mut own = pocket::MAX_POINTS;
            let r = face_work(face, &mut own);
            (r, pocket::MAX_POINTS.saturating_sub(own))
        },
        |(r, _)| r.is_err(),
    );
    // A cancel ends the plan where it was met; nothing after it checks the token again.
    if let Some(e) = planned.iter().flatten().find_map(|(r, _)| match r {
        Err(e) if e.code == code::CANCELLED => Some(e.clone()),
        _ => None,
    }) {
        return Err(e);
    }
    let mut planned = faces.iter().zip(planned).peekable();

    let mut budget = pocket::MAX_POINTS;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut edges: Vec<(f64, edge::Outcome, Vec2)> = Vec::new();
    let mut slivers: Vec<(f64, usize, Vec2)> = Vec::new();
    let mut swept: Vec<Swept> = Vec::new();
    let mut chains: Vec<Chain> = Vec::new();
    let start_top = stock_top.max(top);
    let mut at: Option<Vec2> = None;
    for (pi, prep) in prepared.iter().enumerate() {
        let (li, level) = (prep.li, &prep.level);
        let mut paths: Vec<(Track, f64)> = Vec::new();
        while let Some((face, done)) = planned.next_if(|((p, _), _)| *p == pi) {
            let work = match done {
                // Planned alone within what the faces before it left: the same as in order.
                Some((Ok(w), used)) if used < budget => {
                    budget -= used;
                    w
                }
                _ => face_work(face, &mut budget)?,
            };
            if let Some(w) = work {
                pieces.extend(w.pieces);
                edges.extend(w.edges);
                slivers.extend(w.slivers);
                paths.extend(w.paths);
            }
        }

        // Nearest first from where the previous path ended.
        let mut order: Vec<(Track, f64)> = Vec::with_capacity(paths.len());
        let mut left = paths;
        while !left.is_empty() {
            let pick = match at {
                None => 0,
                Some(p) => left
                    .iter()
                    .enumerate()
                    .map(|(i, (t, _))| (i, t.first().map_or(f64::INFINITY, |s| (s - p).length())))
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                    .map_or(0, |(i, _)| i),
            };
            let next = left.remove(pick.min(left.len() - 1));
            at = next.0.last();
            order.push(next);
        }

        ctx.checkpoint()?;
        let mut segs = Vec::new();
        for (track, room) in &order {
            let Some(start) = track.first() else { continue };
            let mut top_here = material_top(
                &swept,
                start_top,
                start,
                radius,
                &|rho| tool.profile(rho + CHORD_TOL),
                Some(&stock),
            );
            if let Some(r) = &rest {
                // Two bounds on the same material: the lower holds.
                top_here = top_here.min(r.top_under(start, radius));
            }
            let (points, bends) = track.lift(level.z);
            chains.push(Chain {
                points,
                bends,
                material_top: top_here,
                enters_material: true,
                dwell: None,
                group: li,
                entry_room: if room.is_finite() { *room } else { 0.0 },
                waste: None,
                lead_room: [0.0, 0.0],
                line_room: [0.0, 0.0],
                feed_scale: Vec::new(),
                power: Vec::new(),
            });
            segments(track, &mut segs);
        }
        ctx.checkpoint()?;
        if !segs.is_empty() {
            swept.push(Swept::new(level.z, radius.max(1.0), segs, radius));
        }
    }
    if let Some(e) = chain_end {
        return Err(e);
    }

    diagnostics.extend(report(&pieces, radius, &format!("{op}/geometry")));
    diagnostics.extend(edge_note(&edges, &format!("{op}/geometry")));
    diagnostics.extend(sliver_note(&slivers, &format!("{op}/geometry")));
    if chains.is_empty() {
        if rest.is_some() {
            return err(
                code::NOTHING_TO_CUT,
                "/kind/zlevel/rest",
                format!(
                    "the earlier operations left no material this tool reaches more than {} mm \
                     deep on any level",
                    num(rest
                        .as_ref()
                        .map_or(crate::rest3d::REACH_MARGIN, Rest::reach_margin))
                ),
            );
        }
        return err(
            code::NOTHING_TO_CUT,
            "/geometry",
            "no level has material the tool can reach".to_owned(),
        );
    }
    Ok((
        Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: false,
                links: Vec::new(),
            },
            diagnostics,
        },
        None,
    ))
}

/// What of `face` (less the allowance) no tool of `radius` reaches: a point in each piece and
/// its area (mm²).
fn unreached(
    ctx: &Context,
    face: &pathcraft_geom::Region,
    a_xy: f64,
    radius: f64,
    at_level: &dyn Fn(pathcraft_geom::GeomError) -> StrategyError,
) -> Result<Vec<(Vec2, f64)>, StrategyError> {
    let target = if a_xy > 0.0 {
        face.offset(-a_xy, OffsetLimits::default())
            .map_err(at_level)?
    } else {
        vec![face.clone()]
    };
    ctx.checkpoint()?;
    let reached = rest::opening(&target, radius).map_err(at_level)?;
    ctx.checkpoint()?;
    rest::pieces(&target, &reached, radius, &ctx.cancel)
        .map_err(|_| crate::cancelled(&ctx.op_pointer))
}

/// The levels from just below `top` down to `bottom`: evenly spread, `step` apart at most, and
/// one at every horizontal face's height plus `a_z` (and the wall margin) in between; top-down.
fn levels(
    part: &Mesh,
    top: f64,
    bottom: f64,
    step: f64,
    a_z: f64,
) -> Result<Vec<Level>, StrategyError> {
    let too_many = || {
        StrategyError::new(
            code::TOO_LARGE,
            "/heights/step_down",
            format!("more than {MAX_LEVELS} levels"),
        )
    };
    let n = ((top - bottom) / step - 1e-9).ceil().max(1.0);
    if !(n.is_finite() && n <= MAX_LEVELS as f64) {
        return Err(too_many());
    }
    let n = n as usize;
    let lift = a_z + WALL_MARGIN;
    let mut out: Vec<Level> = (1..=n)
        .map(|k| {
            let z = if k == n {
                bottom
            } else {
                top - (top - bottom) * (k as f64 / n as f64)
            };
            Level { z, h: z - lift }
        })
        .collect();
    // Horizontal faces: a level at each one's height plus the allowance.
    let mut floors: Vec<f64> = part
        .iter_triangles()
        .filter_map(|c| {
            let hi = c.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
            let lo = c.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
            let area = (c[1] - c[0]).cross(c[2] - c[0]).length();
            (hi - lo <= 1e-9 && area > 0.0).then_some(hi)
        })
        .collect();
    floors.sort_by(f64::total_cmp);
    floors.dedup();
    for f in floors {
        let z = f + lift;
        if z <= bottom || z >= top {
            continue;
        }
        if out.iter().any(|l| (l.z - z).abs() <= SAME_LEVEL) {
            continue;
        }
        if out.len() >= MAX_LEVELS {
            return Err(too_many());
        }
        out.push(Level { z, h: f });
    }
    out.sort_by(|a, b| b.z.total_cmp(&a.z));
    Ok(out)
}

/// The highest material left under a tool of `radius` at `e` after the levels in `swept`
/// (top-down), starting from `start_top`: at points around `e`, the lowest any earlier cutter
/// reached there (its tip height plus `profile` at the point's distance from its path).
///
/// With `stock`, only the points inside its outline (seen along the axis) hold material: a
/// point beside the stock holds none at any height. Where no point of the footprint is inside
/// it, the result is the stock's bottom, so the rapid goes down to the level.
fn material_top(
    swept: &[Swept],
    start_top: f64,
    e: Vec2,
    radius: f64,
    profile: &dyn Fn(f64) -> Option<f64>,
    stock: Option<&pathcraft_geom::Aabb3>,
) -> f64 {
    let inside = |p: Vec2| {
        stock.is_none_or(|b| p.x >= b.min.x && p.x <= b.max.x && p.y >= b.min.y && p.y <= b.max.y)
    };
    let spacing = SAMPLE.min(radius / 8.0).max(1e-3);
    let n = (radius / spacing).ceil() as i64;
    let remaining = |p: Vec2| -> f64 {
        if !inside(p) {
            return f64::NEG_INFINITY;
        }
        let mut best = start_top;
        // A level cut after a lower one (`adaptive`'s steps up a column) can stand anywhere in
        // the list, so every level is read.
        for s in swept.iter().rev() {
            if s.z >= best {
                continue;
            }
            if let Some(h) = s.distance(p).and_then(profile) {
                best = best.min(s.z + h);
            }
        }
        best
    };
    let mut worst = f64::NEG_INFINITY;
    let mut check = |p: Vec2| {
        worst = worst.max(remaining(p));
    };
    for i in -n..=n {
        for j in -n..=n {
            let q = Vec2::new(i as f64 * spacing, j as f64 * spacing);
            if q.length() <= radius {
                check(e + q);
            }
        }
    }
    let ring = ((2.0 * m::PI * radius / spacing).ceil() as usize).max(8);
    for k in 0..ring {
        let a = 2.0 * m::PI * k as f64 / ring as f64;
        check(e + Vec2::new(m::cos(a), m::sin(a)) * radius);
    }
    if worst == f64::NEG_INFINITY {
        return stock.map_or(start_top, |b| b.min.z.min(start_top));
    }
    worst.min(start_top)
}

/// The info for the stock-edge rings left out or reduced to corner touches (`edge`), if any:
/// how many levels, and the first with its place.
fn edge_note(edges: &[(f64, edge::Outcome, Vec2)], pointer: &str) -> Option<Diagnostic> {
    let &(z, _, at) = edges.first()?;
    let dropped = edges
        .iter()
        .filter(|e| e.1 == edge::Outcome::Dropped)
        .count();
    let corners = edges.len() - dropped;
    Some(Diagnostic {
        severity: Severity::Info,
        code: code::EDGE_PASS_REDUCED,
        pointer: pointer.to_owned(),
        message: format!(
            "the pass along the stock edge cut nothing the passes inside it had not: left out \
             on {dropped} levels and cut only at the stock's corners on {corners} (the first at \
             z = {}, from ({}, {}))",
            num(z),
            num(at.x),
            num(at.y)
        ),
        at: None,
    })
}

/// The info for the sliver rings left out (`sliver`), if any: how many on how many levels, and
/// the first with its place.
fn sliver_note(slivers: &[(f64, usize, Vec2)], pointer: &str) -> Option<Diagnostic> {
    let &(z, _, at) = slivers.first()?;
    let rings: usize = slivers.iter().map(|s| s.1).sum();
    Some(Diagnostic {
        severity: Severity::Info,
        code: code::SLIVER_PASSES,
        pointer: pointer.to_owned(),
        message: format!(
            "{rings} small closed passes cut nothing the level's other passes did not and were \
             left out, on {} levels (the first at z = {}, at ({}, {}))",
            slivers.len(),
            num(z),
            num(at.x),
            num(at.y)
        ),
        at: Some(pathcraft_geom::Vec3::new(at.x, at.y, z)),
    })
}

/// The unreachable pieces as warnings, those near each other (within a tool radius) on any
/// level as one place with its range of levels.
fn report(pieces: &[Piece], radius: f64, pointer: &str) -> Vec<Diagnostic> {
    noted(
        pieces,
        radius,
        &Note {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer,
        },
        &|at, levels, area| {
            format!(
                "material near ({}, {}) {levels} is narrower than the tool and left uncut \
                 (up to {} mm² per level)",
                num(at.x),
                num(at.y),
                num(area)
            )
        },
        &|n| format!("{n} more places with material narrower than the tool are left uncut"),
    )
}

/// What the diagnostics of [`noted`] share.
struct Note<'a> {
    severity: Severity,
    code: &'static str,
    pointer: &'a str,
}

/// One diagnostic per place of `pieces`, those near each other (within a tool radius) on any
/// level as one place: `one` words a place from its first point, its levels ("on the level
/// z = …") and its largest area on a level; `more` words the count of the places beyond the
/// first [`MAX_REPORTED`].
fn noted(
    pieces: &[Piece],
    radius: f64,
    note: &Note,
    one: &dyn Fn(Vec2, &str, f64) -> String,
    more: &dyn Fn(usize) -> String,
) -> Vec<Diagnostic> {
    // Places: (first point, z range, largest area, pieces).
    let mut places: Vec<(Vec2, f64, f64, f64, usize)> = Vec::new();
    for p in pieces {
        if p.area < rest::MIN_AREA {
            continue;
        }
        match places
            .iter_mut()
            .find(|q| (q.0 - p.at).length() <= SAME_PLACE * radius)
        {
            Some(q) => {
                q.1 = q.1.min(p.z);
                q.2 = q.2.max(p.z);
                q.3 = q.3.max(p.area);
                q.4 += 1;
            }
            None => places.push((p.at, p.z, p.z, p.area, 1)),
        }
    }
    let diagnostic = |message: String| Diagnostic {
        severity: note.severity,
        code: note.code,
        pointer: note.pointer.to_owned(),
        message,
        at: None,
    };
    let mut out: Vec<Diagnostic> = places
        .iter()
        .take(MAX_REPORTED)
        .map(|&(at, lo, hi, area, _)| {
            let levels = if hi - lo > SAME_LEVEL {
                format!("on the levels from z = {} to {}", num(hi), num(lo))
            } else {
                format!("on the level z = {}", num(lo))
            };
            diagnostic(one(at, &levels, area))
        })
        .collect();
    if places.len() > MAX_REPORTED {
        out.push(diagnostic(more(places.len() - MAX_REPORTED)));
    }
    out
}
