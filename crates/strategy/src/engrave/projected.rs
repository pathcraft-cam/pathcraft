//! An engraving projected onto a 3D part (M5.14, `kind.engrave.onto`): the drawing's curves
//! followed along the tool axis (+Z) over the part's surface, the tool riding on the part's
//! drop-cutter surface and lowered by the engraving depth.
//!
//! Source: the cutter-location ("inverse tool offset") surface of B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998, sampled along each
//! curve with the drop-cutter of `pathcraft_mesh` and the chordal checks of
//! [`crate::dropcutter::surface`] (the module note of `dropcutter` has the argument); the curves'
//! arcs become chords within [`CHORD`].
//!
//! **Depth along the axis.** At its cutter-location height the cutter touches the part and lies
//! on or above its surface everywhere (that is the drop-cutter's definition). Lowered by `d`,
//! no point of the cutter lies more than `d` below the surface along the axis, whatever the
//! slope under it: a slope never makes the cut deeper than the depth (the overload a tip
//! simply moved down from the projected curve point would give, its rim cutting uphill). The
//! moves between samples stay within [`crate::dropcutter::surface::CHORD_TOL`] of the
//! cutter-location surface, so the cut is at most that deeper. `heights.step_down` cuts in
//! passes of growing depth along the same path, a curve's passes one group (depth first).
//!
//! **Shank and holder.** They clear the part and the material before the operation as in
//! raster finishing, with their heights above the tip less the depth: the tool is lowered by
//! it, and so are they ([`crate::dropcutter::body`]).
//!
//! **What is not engraved is said.** The tool engraves only where the part lies under the
//! curve (a needle finds its surface there, the part's edges found by bisection): where the
//! curve leaves the part the run feeds out at the edge and the next starts where the curve meets
//! the part again (`off_part`, with the first place and the length of curve off the part).
//! Riding the part's edge there instead would take the tool down the part's side into the stock
//! beside it, as deep as its flutes reach, where no surface bounds the depth. Where the cutter
//! has no part within its radius on the part's stretches the tool lifts out too (`off_part`,
//! with the first stretch and the total length). Where the lowered tip stays above the surface under the curve (a wall
//! steeper than the tool cuts holds its rim up, or the bottom does) the tool cuts the depth into
//! that wall and the line under the curve is missing there, and shallower than the depth beside
//! it: `unreachable`, with the first place, the count of samples and the most the tip stays
//! above the surface. That check drops the cutter alone; the shank and the holder have their own
//! warnings (`shank_lift`, `holder_lift`).
//!
//! **Cutters.** Every cutter `engrave` takes: flat, ball and bull-nose end mills, V-bits and
//! engravers (the drop-cutter models the cones too). With a cone the depth sets the line's
//! width, as on a flat engraving: `tip + 2 d tan(θ)` across the tool axis where the surface is
//! level ([`super::cut_width`], the `cut_width` info). On a slope no steeper than the flank
//! (90° − θ) a sharp cone touches the surface at its tip, so its tip runs exactly `d` below
//! the surface under the curve; on a steeper one its rim touches uphill and holds the tip up,
//! which is the `unreachable` warning once the tip stays above the surface there.
//!
//! **Exits.** Every run ends with a feed straight up to the stock top (`crate::feed_out`): a
//! rapid from inside the line would sweep the cutter's body through the material beside it.

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::dropcutter;
use crate::dropcutter::body;
use crate::dropcutter::surface::Surface;
use crate::dropcutter::surface::SurfaceError;
use crate::fixed_axis;
use crate::planar;
use crate::profile;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_job::Onto;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;
use pathcraft_tool::Cutter;

/// Arcs of the drawing become chords within this (mm).
pub const CHORD: f64 = 0.001;
/// Points of one curve's chords at most.
const MAX_CURVE_POINTS: usize = 1_000_000;
/// The diameter (mm) of the needle that finds the surface under a point of the curve.
const NEEDLE: f64 = 0.001;
/// The lowered tip may stay this far (mm) above the surface under the curve before the curve
/// counts as not engraved there.
const REACH_TOL: f64 = 0.001;
/// Bisection steps that find where the part's edge crosses a chord: the sample spacing (at
/// most 0.5 mm) halved 40 times, below 1e-12 mm.
const EDGE_STEPS: usize = 40;

/// Places of a kind along the curves: the first, how many samples, the most (mm), and the
/// length of curve they stand for (mm, M2m.15: each sample its step along the chord).
#[derive(Debug, Clone, Copy, Default)]
struct Found {
    first: Option<Vec2>,
    count: usize,
    most: f64,
    along: f64,
}

impl Found {
    fn add(&mut self, p: Vec2, by: f64) {
        self.first.get_or_insert(p);
        self.count = self.count.saturating_add(1);
        self.most = self.most.max(by);
    }

    /// A sample at `p` standing for `step` mm of the curve.
    fn add_along(&mut self, p: Vec2, step: f64) {
        self.add(p, 0.0);
        self.along += step;
    }
}

/// A coordinate for messages, to 0.001 mm.
fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

/// Plans engraving the selected curves of the context's drawing (`planar`) into the surface of
/// its 3D part (`solid`, the part `onto` names, which the engine loads there).
pub fn plan(onto: &Onto, ctx: &Context) -> Result<Plan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = fixed_axis(&ctx.tool_axis, op)?;
    let err =
        |code, field: &str, msg: String| Err(StrategyError::new(code, format!("{op}{field}"), msg));
    let h = ctx.heights;
    let tool = &ctx.tool;
    let at_onto = "/kind/engrave/onto";
    if h.top.is_some() {
        return err(
            code::UNSUPPORTED,
            "/heights/top",
            "an engraving projected onto a part cuts `onto.depth` below the part's surface; \
             `top` does not apply, remove it"
                .to_owned(),
        );
    }
    let depth = onto.depth;
    if !(depth.is_finite() && depth > 0.0) {
        return err(
            code::INVALID_VALUE,
            &format!("{at_onto}/depth"),
            format!("must be above 0, is {depth}"),
        );
    }
    if depth > tool.flute_length {
        return err(
            code::INVALID_VALUE,
            &format!("{at_onto}/depth"),
            format!(
                "the engraving is {depth} mm deep, more than the cutting length (flute_length) \
                 {} mm of tool T{} ({})",
                tool.flute_length, tool.number, tool.name
            ),
        );
    }
    // Every cutter `engrave` takes (end mills, V-bits, engravers) drops (`pathcraft_mesh`).
    let cutter = tool.effective_cutter();
    let stock = ctx.stock;
    let bottom = h.bottom.unwrap_or(stock.min.z);
    if !(bottom.is_finite() && bottom >= stock.min.z && bottom < stock.max.z) {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!(
                "{bottom} is not from the stock bottom {} up to below its top {}",
                stock.min.z, stock.max.z
            ),
        );
    }
    let step = h.step_down.unwrap_or(depth);
    if !(step.is_finite() && step > 0.0) {
        return err(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!("must be above 0, is {step}"),
        );
    }
    let passes = (depth / step - 1e-9).ceil().max(1.0);
    if !(passes.is_finite() && passes <= profile::MAX_LEVELS as f64) {
        return err(
            code::TOO_LARGE,
            "/heights/step_down",
            format!("more than {} passes", profile::MAX_LEVELS),
        );
    }
    let passes = passes as usize;
    let depths: Vec<f64> = (1..=passes)
        .map(|k| depth * k as f64 / passes as f64)
        .collect();
    let Some(part) = ctx.solid.as_deref() else {
        return err(
            code::INVALID_VALUE,
            &format!("{at_onto}/part"),
            format!(
                "part `{}` is not loaded as a 3D part for this operation",
                onto.part
            ),
        );
    };
    let width = super::cut_width(tool, depth).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/tool"),
            format!(
                "tool T{} ({}) has no cutting shape at {depth} mm above its tip",
                tool.number, tool.name
            ),
        )
    })?;

    let part_at = format!("{op}{at_onto}/part");
    let bvh =
        Bvh::new(part).map_err(|e| StrategyError::new(e.code(), part_at.clone(), e.to_string()))?;
    let drop_err = |e: SurfaceError| match e {
        SurfaceError::Drop(e @ DropError::BadPoint { .. }) => {
            StrategyError::new(code::INVALID_VALUE, format!("{op}/geometry"), e.to_string())
        }
        SurfaceError::Drop(e) => StrategyError::new(e.code(), format!("{op}/tool"), e.to_string()),
        SurfaceError::Budget { limit } => StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/geometry"),
            format!(
                "the curves need more than {limit} cutter locations; select fewer or shorter \
                 curves"
            ),
        ),
    };
    ctx.checkpoint()?;
    // The tool is lowered by the depth, and so are its shank and holder: they keep their
    // clearance from the lowered tip.
    let mut pieces = body::pieces(tool)
        .map_err(|msg| StrategyError::new(code::TOO_LARGE, format!("{op}/tool/holder"), msg))?;
    for p in &mut pieces {
        p.offset -= depth;
    }
    let grid = body::HeightGrid::new(part);
    // The tip before lowering never goes below the bottom plus the depth.
    let floor = bottom + depth;
    let lowest = pieces
        .iter()
        .map(|p| p.offset)
        .fold(f64::INFINITY, f64::min);
    let narrowest = pieces
        .iter()
        .map(|p| p.cutter.diameter() / 2.0)
        .fold(f64::INFINITY, f64::min);
    let material = if stock.max.z + dropcutter::surface::BODY_CLEARANCE > floor + lowest {
        Some(body::material(ctx, axis, narrowest)?)
    } else {
        None
    };
    let mut surf = Surface::new(&bvh, cutter, 0.0, 0.0, floor, dropcutter::MAX_DROPS)
        .and_then(|s| s.with_body(&pieces, 0.0, &grid, material.as_ref()))
        .map_err(drop_err)?;
    let spacing = dropcutter::sample_spacing(surf.grown(), surf.smallest_radius());
    let needle = DropCutter::new(&bvh, &Cutter::Ball { d: NEEDLE }, UnitVec3::Z)
        .map_err(|e| drop_err(SurfaceError::Drop(e)))?;
    // The cutter alone, for the check of the surface under the curve: the shank, the holder
    // and the budget are the trace's (`surf`), counted once there.
    let plain =
        DropCutter::new(&bvh, &cutter, UnitVec3::Z).map_err(|e| drop_err(SurfaceError::Drop(e)))?;

    let mut diagnostics = vec![Diagnostic {
        severity: Severity::Info,
        code: code::CUT_WIDTH,
        pointer: format!("{op}{at_onto}/depth"),
        message: format!(
            "{}, measured along the tool axis below the part's surface",
            super::width_message(tool, depth, width)
        ),
        at: None,
    }];
    let top = stock.max.z;
    let mut chains = Vec::new();
    let mut gaps: Vec<(Vec2, Vec2)> = Vec::new();
    let mut off_curve = Found::default();
    let mut held = Found::default();
    // The points every pass copies, across all curves and passes.
    let mut output = profile::MAX_POINTS;
    let mut group = 0;
    for (ci, c) in planar::selected_curves(ctx, &ctx.select)? {
        ctx.checkpoint()?;
        let mut pts = c.linearize(CHORD, MAX_CURVE_POINTS).map_err(|e| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/geometry"),
                format!("contour {no}: {e}", no = crate::contour_number(ci)),
            )
        })?;
        if c.is_closed()
            && let Some(&first) = pts.first()
        {
            pts.push(first);
        }
        if pts.len() < 2 {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::UNREACHABLE,
                pointer: format!("{op}/geometry"),
                message: format!(
                    "contour {no} has no length; it is not engraved",
                    no = crate::contour_number(ci)
                ),
                at: None,
            });
            continue;
        }
        // The curve's runs on the cutter-location surface, joined across its chords.
        let mut runs: Vec<Vec<Vec3>> = Vec::new();
        let mut open: Option<Vec<Vec3>> = None;
        for w in pts.windows(2) {
            let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
                continue;
            };
            if (b - a).length() < 1e-9 {
                continue;
            }
            // Where the part lies under the curve along this chord (the needle finds its
            // surface), sampled at `spacing` with the edges found by bisection: the tool
            // engraves only there. Beyond the part's edge it lifts out: riding the edge
            // there would take it down the part's side into the stock beside it, as deep as
            // the flutes reach (#364's review).
            let under = |p: Vec2| -> Result<Option<f64>, StrategyError> {
                Ok(needle
                    .drop_at(Vec3::new(p.x, p.y, 0.0))
                    .map_err(|e| drop_err(SurfaceError::Drop(e)))?
                    .map(|c| c.tip.z))
            };
            let k = ((b - a).length() / spacing).ceil().max(1.0) as usize;
            let at = |i: usize| {
                if i == k {
                    b
                } else {
                    a + (b - a) * (i as f64 / k as f64)
                }
            };
            let mut stretches: Vec<(Vec2, Vec2)> = Vec::new();
            let mut start: Option<Vec2> = None;
            let mut prev: Option<(Vec2, bool)> = None;
            for i in 0..=k {
                let p = at(i);
                let surface = under(p)?;
                match surface {
                    None => {
                        if i < k {
                            off_curve.add_along(p, (b - a).length() / k as f64);
                        }
                    }
                    Some(z) => {
                        // Where the lowered tip stays above the surface under the curve.
                        let cl = plain
                            .drop_at(Vec3::new(p.x, p.y, 0.0))
                            .map_err(|e| drop_err(SurfaceError::Drop(e)))?
                            .map(|c| c.tip.z.max(floor));
                        if i < k
                            && let Some(cl) = cl
                            && cl - depth > z + REACH_TOL
                        {
                            held.add(p, cl - depth - z);
                        }
                    }
                }
                let on = surface.is_some();
                match prev {
                    None if on => start = Some(p),
                    Some((q, was)) if was != on => {
                        // The last point on the part between q and p.
                        let (mut inn, mut out) = if was { (q, p) } else { (p, q) };
                        for _ in 0..EDGE_STEPS {
                            let mid = (inn + out) * 0.5;
                            if under(mid)?.is_some() {
                                inn = mid;
                            } else {
                                out = mid;
                            }
                        }
                        if on {
                            start = Some(inn);
                        } else if let Some(s0) = start.take() {
                            stretches.push((s0, inn));
                        }
                    }
                    _ => {}
                }
                prev = Some((p, on));
            }
            if let Some(s0) = start.take() {
                stretches.push((s0, b));
            }
            if stretches.first().is_none_or(|(s0, _)| *s0 != a)
                && let Some(done) = open.take()
            {
                // The curve leaves the part at this chord's start: its run ends there.
                runs.push(done);
            }
            for (s0, s1) in stretches {
                if (s1 - s0).length() < 1e-9 {
                    if let Some(done) = open.take() {
                        runs.push(done);
                    }
                    continue;
                }
                let t = surf.trace(s0, s1, spacing).map_err(drop_err)?;
                gaps.extend(t.gaps.iter().copied());
                let n = t.runs.len();
                for (j, run) in t.runs.into_iter().enumerate() {
                    let joins = j == 0 && t.from_start && s0 == a;
                    match (open.as_mut(), joins) {
                        (Some(o), true) => {
                            let skip = usize::from(o.last() == run.first());
                            o.extend(run.into_iter().skip(skip));
                        }
                        _ => {
                            if let Some(done) = open.take() {
                                runs.push(done);
                            }
                            open = Some(run);
                        }
                    }
                    // A run that does not reach the chord's end ends here.
                    if (j + 1 < n || !t.to_end || s1 != b)
                        && let Some(done) = open.take()
                    {
                        runs.push(done);
                    }
                }
                if n == 0
                    && let Some(done) = open.take()
                {
                    runs.push(done);
                }
            }
        }
        if let Some(done) = open.take() {
            runs.push(done);
        }
        if runs.is_empty() {
            continue;
        }
        for run in &runs {
            for &d in &depths {
                output = output
                    .checked_sub(run.len().saturating_add(1))
                    .ok_or_else(|| {
                        StrategyError::new(
                            code::TOO_LARGE,
                            format!("{op}/heights/step_down"),
                            format!(
                                "the engraving's passes hold more than {} points; select fewer \
                                 curves or cut in fewer passes (a larger step_down)",
                                profile::MAX_POINTS
                            ),
                        )
                    })?;
                let mut points: Vec<Vec3> =
                    run.iter().map(|p| Vec3::new(p.x, p.y, p.z - d)).collect();
                let mut bends = Vec::new();
                crate::feed_out(&mut points, &mut bends, top);
                chains.push(Chain {
                    points,
                    bends,
                    material_top: top,
                    enters_material: true,
                    dwell: None,
                    group,
                    entry_room: 0.0,
                    waste: None,
                    lead_room: [0.0, 0.0],
                    line_room: [0.0, 0.0],
                    feed_scale: Vec::new(),
                    power: Vec::new(),
                });
            }
        }
        group += 1;
    }

    // A stretch at most two bisection steps of the trace long is where its contact ends at a
    // stretch's end, within the trace's resolution, not a gap in it (as in raster finishing);
    // the part's edges themselves are the needle's (`off_part` below).
    gaps.retain(|(a, b)| (*b - *a).length() > 2.0 * dropcutter::surface::MIN_STEP);
    if !gaps.is_empty() {
        let total: f64 = gaps.iter().map(|(a, b)| (*b - *a).length()).sum();
        let (a, b) = gaps.first().copied().unwrap_or((Vec2::ZERO, Vec2::ZERO));
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: dropcutter::OFF_PART,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the cutter has no part within its radius along {} stretches of the curves ({} \
                 mm in all), the first from ({}, {}) to ({}, {}): they are not engraved",
                gaps.len(),
                num(total),
                num(a.x),
                num(a.y),
                num(b.x),
                num(b.y)
            ),
            at: None,
        });
    }
    if let Some(p) = off_curve.first {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: dropcutter::OFF_PART,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the curves leave part `{}` along {} mm, the first at ({}, {}): the tool \
                 feeds out at the part's edge and comes back down where the curve meets the \
                 part again; beyond the edge nothing is engraved",
                onto.part,
                num(off_curve.along),
                num(p.x),
                num(p.y)
            ),
            at: None,
        });
    }
    if let Some(p) = held.first {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the lowered tool stays above the surface under the curves at {} samples, the \
                 first at ({}, {}), up to {} mm above it: a wall steeper than the tool cuts (or \
                 the bottom) holds it up there. The tool cuts the depth into that wall, and the \
                 line under the curve is missing there and shallower than the depth beside \
                 those places",
                held.count,
                num(p.x),
                num(p.y),
                num(held.most)
            ),
            at: None,
        });
    }
    for (lift, code, what) in [
        (surf.shank_lift, dropcutter::SHANK_LIFT, "the shank"),
        (surf.holder_lift, dropcutter::HOLDER_LIFT, "the holder"),
    ] {
        if let Some(l) = lift {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code,
                pointer: format!("{op}/tool"),
                message: format!(
                    "{what} holds the tool up to {} mm above where the cutter would touch the \
                     part ({} cutter locations, the first at ({}, {}))",
                    num(l.most),
                    l.count,
                    num(l.at.x),
                    num(l.at.y)
                ),
                at: None,
            });
        }
    }
    if let Some((p, n)) = surf.floored {
        diagnostics.push(Diagnostic {
            severity: Severity::Info,
            code: dropcutter::HELD_AT_BOTTOM,
            pointer: format!("{op}/heights/bottom"),
            message: format!(
                "the tip rides on the bottom z = {} where the part lies lower ({n} cutter \
                 locations, the first at ({}, {}))",
                num(bottom),
                num(p.x),
                num(p.y)
            ),
            at: None,
        });
    }
    if chains.is_empty() {
        return err(
            code::NOTHING_TO_CUT,
            "/geometry",
            format!(
                "the cutter meets part `{}` nowhere along the selected curves",
                onto.part
            ),
        );
    }
    Ok(Plan {
        toolpath: Toolpath {
            axis,
            chains,
            reorder: true,
            // A keep-down link would run on the surface between curves, not in their lines.
            links: Vec::new(),
        },
        diagnostics,
    })
}

#[cfg(test)]
#[path = "projected_tests.rs"]
mod tests;
