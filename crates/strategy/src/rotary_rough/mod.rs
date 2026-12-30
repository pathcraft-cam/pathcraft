//! Rotary roughing (`rotary_rough`, roadmap M7.15): radial levels from the cylinder stock down to
//! the part plus its allowance, the part turning on the setup's rotary axis under a radial tool
//! (architecture §12.1, "`Simultaneous`").
//!
//! Source: level (Z-level) roughing as in B. K. Choi, R. B. Jerard, "Sculptured Surface
//! Machining: Theory and Applications" (Kluwer, 1998), with the levels laid on cylinders about
//! the rotary axis instead of planes, each pass riding on the higher of its level and the radial
//! cutter-location surface of the part grown by its allowance (`rotary_finish`, whose module note
//! has the surface, the samples, the moves between them, the shank's floor, the fixtures and the
//! radial tool); a radial line's crossings of the part's surface are found by ray casting
//! (`pathcraft_mesh::Bvh::ray_hit`; T. Möller, B. Trumbore, "Fast, Minimum Storage Ray/Triangle
//! Intersection", Journal of Graphics Tools 2(1), 1997).
//!
//! **Passes.** Those of `rotary_finish` (`around` or `along`), at most `stepover` times the
//! effective diameter apart.
//!
//! **Levels.** First the passes are traced on the cutter-location surface alone: the lowest
//! tip radius on it, `bottom`, is where the levels end. The levels are the cylinders
//! `r_s − k·step` (`r_s` the stock's reach, `step` the `heights.step_down`, default
//! `facing::DEFAULT_STEP_DOWN` times the effective diameter) above `bottom`, and then `bottom`
//! itself. On a level the tip stays at the higher of the level and the surface, and stands at
//! the level where the cutter has no part within its radius (it clears stock there). So no
//! level puts the tool below the part plus its allowance (the surface's guarantee, as in
//! finishing), and after the last level the tool has stood on the surface at every sample of
//! the passes: what stays above the part plus its allowance between passes is their scallop,
//! never a level's step. A pass of a level keeps only the stretches where the tip lies below the
//! level before (where material stands above it), each with one sample more at either end, so a
//! level cuts nothing twice; every kept move is one the trace has checked. The surface and all
//! the levels share one budget of `dropcutter::MAX_DROPS` cutter locations: a plan that needs
//! more is `too_large` at `heights.step_down` (at `stepover` for the surface alone).
//!
//! **Chains.** One per kept stretch of a level, the levels from the outside in, in pass order
//! (linking keeps it, `reorder` off). A chain starts on its level and ends with a radial move out
//! to the stock's reach (as finishing's: the cutter's column above the tip is empty, the
//! material beside it is not). `material_above` is how far the top of the material before the
//! level, the level before plus the scallop its passes leave there, stands above the chain's
//! first point: linking enters it from there. Under the cutter's whole footprint the material
//! stands higher than that where the levels before rode up over the part beside the entry (a
//! flat's entry beside a corner): `material_above` takes the highest tip radius those levels
//! left within the cutter's radius and one pass more of the entry (`ridge_under`), plus the
//! scallop there, and never more than the stock's reach.
//!
//! **What the levels cannot reach** (warnings, with the first place):
//! * `unreachable`: a radial line that, from the outside in, crosses the part's surface a
//!   second time leaves the part there below where it entered it, whatever the triangles'
//!   winding (`Radial::crossings`: crossings alternate, a grazed face is no crossing), and has
//!   stock under part material (an undercut seen from outside, or a bore): the radial tool
//!   cannot reach it. A place counts when the lines `MIN_STEP` before and after it along the
//!   axis both cross twice, so a wall in the plane of one of them (whose edges it meets without
//!   passing through the part) does not make one. Counted on the surface trace's samples, away
//!   from the part's ends along the axis by `MIN_STEP` (where the end faces lie along the line);
//!   the message gives the count, the first place and the depth of its gap;
//! * `off_part`: where the cutter has no part within its radius (a gap between two parts, a
//!   hole), the levels clear the stock down to `bottom` only.
//!
//! **Scallop** (declared): `rotary_finish::scallop` for the passes on the cylinder of the stock's
//! reach plus `allowance_z`, as for finishing; an error where neighbouring passes do not meet.
//!
//! **Heights.** `step_down` (above 0), `allowance_xy` and `allowance_z` as for `rotary_finish`;
//! `top` and `bottom` do not apply and are errors.

use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::context::Context;
use crate::dropcutter;
use crate::dropcutter::surface;
use crate::facing::DEFAULT_STEP_DOWN;
use crate::rotary_finish::Kind;
use crate::rotary_finish::Param;
use crate::rotary_finish::PosePlan;
use crate::rotary_finish::Radial;
use crate::rotary_finish::Sample;
use crate::rotary_finish::UNREACHABLE;
use crate::rotary_finish::scallop;
use pathcraft_geom::m;
use pathcraft_job::RotaryPasses;
use pathcraft_kin::Chain as KinChain;
use pathcraft_mesh::Mesh;

#[cfg(test)]
mod tests;

/// The parameters of a rotary roughing operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotaryRough {
    /// Distance between passes as a fraction of the effective diameter, above 0 and at most 1.
    pub stepover: f64,
    pub passes: RotaryPasses,
}

impl RotaryRough {
    /// The parameters of a job's `rotary_rough` operation.
    pub fn of(r: &pathcraft_job::RotaryRough) -> RotaryRough {
        RotaryRough {
            stepover: r.stepover,
            passes: r.passes,
        }
    }
}

/// The scallop rotary roughing `p` declares before any plan exists (mm), for a cutter of
/// effective diameter `dia`, a stock that reaches `r_s` from the axis and an `allowance_z` of
/// `a_z`: rotary finishing's declaration (`rotary_finish::declared_scallop`, which says how it
/// relates to the plan's) for passes `stepover` times `dia` apart, the spacing [`plan`] asks
/// for. `None` where finishing's is, and for values no plan takes.
pub fn declared_scallop(
    cutter: pathcraft_tool::Cutter,
    dia: f64,
    p: &RotaryRough,
    r_s: f64,
    a_z: f64,
) -> Option<f64> {
    if !(p.stepover.is_finite() && p.stepover > 0.0 && p.stepover <= 1.0 && dia.is_finite()) {
        return None;
    }
    crate::rotary_finish::declared_scallop(
        cutter,
        &crate::rotary_finish::RotaryFinish {
            stepover: p.stepover * dia,
            passes: p.passes,
        },
        r_s,
        a_z,
    )
}

fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

fn deg(q: f64) -> f64 {
    q * 180.0 / m::PI
}

/// Splits `run` into the stretches whose tips lie below `top` (material stands above them),
/// each with one sample more at either end.
fn kept(run: &[Sample], top: f64) -> Vec<&[Sample]> {
    let below = |s: &Sample| s.rho.is_some_and(|r| r < top);
    let mut out = Vec::new();
    let mut k = 0;
    while k < run.len() {
        if !run.get(k).is_some_and(below) {
            k += 1;
            continue;
        }
        let start = k.saturating_sub(1);
        let mut end = k;
        while run.get(end + 1).is_some_and(below) {
            end += 1;
        }
        let stop = (end + 2).min(run.len());
        if let Some(stretch) = run.get(start..stop) {
            out.push(stretch);
        }
        k = end + 1;
    }
    out
}

/// The highest tip radius the levels down to `top` left within `reach` of `at` (mm along the
/// axis, and on the cylinder of the stock's reach `r_s` around it, whole turns apart being one
/// place): on each sample of the surface trace the tip stood at the higher of `top` and the
/// surface, so the material under a cutter entering at `at` stands no higher than this plus the
/// passes' scallop there. At least `top`.
fn ridge_under(runs: &[Vec<Sample>], at: Param, reach: f64, r_s: f64, top: f64) -> f64 {
    let turn = 2.0 * m::PI;
    let near = |s: &Sample| {
        let dq = (s.at.q - at.q).rem_euclid(turn);
        let arc = dq.min(turn - dq) * r_s;
        // A place that is not a number counts as near: the bound stays on the safe side.
        !((s.at.x - at.x).abs() > reach || arc > reach)
    };
    runs.iter()
        .flatten()
        .filter(|s| near(s))
        .filter_map(|s| s.rho)
        .fold(top, f64::max)
}

/// Plans rotary roughing of `part` (a mesh in the workpiece frame) with the tool of `ctx`, on
/// the machine's kinematic chain `kin`, for stock that reaches `stock_r` from the rotary axis
/// (`job::rotary::StockSolid::reach`). The module note has the rules.
pub fn plan(
    p: &RotaryRough,
    ctx: &Context,
    kin: &KinChain,
    part: &Mesh,
    stock_r: f64,
) -> Result<PosePlan, StrategyError> {
    plan_within(p, ctx, kin, part, stock_r, None)
}

/// [`plan`], held to `budget` drop-cutter queries instead of `MAX_DROPS` (tests).
fn plan_within(
    p: &RotaryRough,
    ctx: &Context,
    kin: &KinChain,
    part: &Mesh,
    stock_r: f64,
    budget: Option<usize>,
) -> Result<PosePlan, StrategyError> {
    let kind = Kind {
        what: "rotary roughing",
        at: "/kind/rotary_rough",
        levels: true,
    };
    let mut radial = Radial::prepare(ctx, kind, kin, part, stock_r)?;
    #[cfg(test)]
    if let Some(n) = budget {
        radial.set_budget(n);
    }
    #[cfg(not(test))]
    let _ = budget;
    if !(p.stepover.is_finite() && p.stepover > 0.0 && p.stepover <= 1.0) {
        return Err(radial.fail(
            code::INVALID_VALUE,
            &format!("{}/stepover", kind.at),
            format!(
                "{} is not above 0 and at most 1 (a fraction of the tool diameter)",
                p.stepover
            ),
        ));
    }
    let dia = ctx.tool.effective_diameter();
    let step = ctx.heights.step_down.unwrap_or(DEFAULT_STEP_DOWN * dia);
    if !(step.is_finite() && step > 0.0) {
        return Err(radial.fail(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!("{step} mm is not above 0"),
        ));
    }
    let path = radial.passes(p.passes, p.stepover * dia)?;
    let r_s = radial.r_s;
    let (cutter, between) = (radial.cutter, path.between);
    let cusp = |rho: f64| scallop(cutter, p.passes, between, rho);
    let declared = cusp(r_s + radial.a_z).ok_or_else(|| {
        radial.fail(
            code::INVALID_VALUE,
            &format!("{}/stepover", kind.at),
            format!(
                "passes {} mm apart on the stock's surface ({} mm from the rotary axis) leave \
                 strips between them that the cutter never touches; use a smaller stepover",
                num(p.stepover * dia),
                num(r_s)
            ),
        )
    })?;

    // The surface alone: where the levels end, and what they cannot reach.
    let surface = radial.trace(&path, None, &format!("{}/stepover", kind.at))?;
    // The shank's floor holds the tool up on the surface itself, and so on every level that
    // reaches it: reported once, from the surface.
    radial.report_lift(&surface);
    let bottom = surface
        .runs
        .iter()
        .flatten()
        .filter_map(|s| s.rho)
        .fold(f64::INFINITY, f64::min);
    if !bottom.is_finite() {
        return Err(radial.fail(
            code::NOTHING_TO_CUT,
            "/geometry/part",
            "the cutter touches the part nowhere inside the stock".to_owned(),
        ));
    }
    undercuts(&mut radial, &surface.runs)?;
    if !surface.gaps.is_empty() {
        let (a, _) = surface.gaps.first().copied().unwrap_or_default();
        let name = radial.turn_name().to_owned();
        radial.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: dropcutter::OFF_PART,
            pointer: format!("{}/geometry/part", ctx.op_pointer),
            message: format!(
                "the cutter has no part within its radius along {} stretches of the passes, the \
                 first from {} mm along the axis at {}° of joint {name}: the levels clear the \
                 stock there down to {} mm from the axis only",
                surface.gaps.len(),
                num(a.x),
                num(deg(a.q)),
                num(bottom)
            ),
            // Where the first stretch starts, at the bottom the levels reach there.
            at: Some(radial.place(a, bottom)),
        });
    }

    // The levels, from the outside in.
    let count = ((r_s - bottom) / step).ceil();
    if !(count.is_finite() && count <= dropcutter::MAX_DROPS as f64) {
        return Err(radial.fail(
            code::TOO_LARGE,
            "/heights/step_down",
            format!(
                "{} mm levels from {} mm to {} mm from the axis are too many",
                num(step),
                num(r_s),
                num(bottom)
            ),
        ));
    }
    let mut levels: Vec<f64> = (1..count as usize)
        .map(|k| r_s - step * k as f64)
        .filter(|&l| l > bottom)
        .collect();
    levels.push(bottom);
    // How far from an entry the passes whose ridges can stand under the cutter lie: its
    // radius, and the distance to the nearest pass beyond it.
    let between_mm = match p.passes {
        RotaryPasses::Around => between,
        RotaryPasses::Along => between * r_s,
    };
    let reach = dia / 2.0 + between_mm.max(dia / 2.0);
    let mut chains = Vec::new();
    let mut top = r_s;
    let mut top_cusp = 0.0_f64;
    for level in levels {
        // One budget for the surface and every level (`Radial::trace`): the step decides how
        // many levels there are.
        let traced = radial.trace(&path, Some(level), "/heights/step_down")?;
        for run in &traced.runs {
            for stretch in kept(run, top) {
                let first = stretch.first().and_then(|s| s.rho).unwrap_or(level);
                let over = match stretch.first() {
                    // Before the first level the material is the stock's cylinder.
                    Some(s) if top < r_s => {
                        let ridge = ridge_under(&surface.runs, s.at, reach, r_s, top);
                        let cusp_there = cusp(ridge + radial.a_z).unwrap_or(0.0).max(0.0);
                        (ridge + top_cusp.max(cusp_there)).min(r_s)
                    }
                    _ => r_s,
                };
                if let Some(c) = radial.chain(stretch, over - first, chains.len())? {
                    chains.push(c);
                }
            }
        }
        top = level;
        top_cusp = cusp(level + radial.a_z).unwrap_or(0.0).max(0.0);
    }
    let toolpath = radial.finish(chains, kin)?;
    Ok(PosePlan {
        toolpath,
        diagnostics: radial.diagnostics,
        scallop: declared,
    })
}

/// Warns of the samples of the surface trace whose radial line leaves the part below where it
/// entered it (module note); checks the cancel token at each.
fn undercuts(radial: &mut Radial<'_>, runs: &[Vec<Sample>]) -> Result<(), StrategyError> {
    let (lo, hi) = radial.extent();
    let mut count = 0usize;
    let mut first = None;
    for s in runs.iter().flatten() {
        if s.rho.is_none() || s.at.x <= lo + surface::MIN_STEP || s.at.x >= hi - surface::MIN_STEP {
            continue;
        }
        radial.checkpoint()?;
        // Two lines, `MIN_STEP` before and after the sample along the axis: a wall in the plane
        // of one (whose edges it meets without passing through the part) is in no plane of the
        // other. From the outside in a line enters at its first crossing and leaves at its
        // second: a second crossing on both has stock under part material.
        let second = |dx: f64| {
            let c = radial.crossings(s.at, dx);
            match (c.first(), c.get(1)) {
                (Some(&outer), Some(&inner)) => Some((outer, inner)),
                _ => None,
            }
        };
        let left = match (second(surface::MIN_STEP), second(-surface::MIN_STEP)) {
            (Some(a), Some(_)) => Some(a),
            _ => None,
        };
        if let Some((outer, inner)) = left {
            count = count.saturating_add(1);
            if first.is_none() {
                first = Some((s.at, outer, inner));
            }
        }
    }
    if let Some((at, outer, inner)) = first {
        let name = radial.turn_name().to_owned();
        let pointer = format!("{}/geometry/part", radial.op_pointer());
        // Where the radial line leaves the part above the stock it cannot reach.
        let place = radial.place(at, inner);
        radial.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: UNREACHABLE,
            pointer,
            message: format!(
                "the part covers stock that a radial tool cannot reach at {count} places of the \
                 passes, the first at {} mm along the axis at {}° of joint {name}: there the \
                 radial line leaves the part {} mm from the axis under its surface at {} mm \
                 (an undercut or a bore), and that stock stays",
                num(at.x),
                num(deg(at.q)),
                num(inner),
                num(outer)
            ),
            at: Some(place),
        });
    }
    Ok(())
}
