//! Drilling: plunge at the centre of every selected full circle of a 2D drawing.
//!
//! Source: no published algorithm. The cycles follow the RS274/NGC semantics of G81 (feed to the
//! bottom, retract), G82 (with a dwell at the bottom) and G83 (pecks, retracting after each),
//! NIST IR 6556 (Kramer, Proctor, Messina, 2000) §3.5.16, expressed as plain moves: canned cycles
//! are off by default on every dialect (architecture §6), so each hole is one chain per peck.
//! Linking retracts fully to `safe_z` after every chain (strict rapid policy, architecture §3),
//! which clears chips like a G83 retract.
//!
//! The rapid descent of a chain stops 1 mm above its `material_top`. For the first peck that is
//! raised to the R plane (`clearance` above the top) less 1 mm, so the feed starts at the R
//! plane; a higher `material_top` than the real material only makes the rapid stop earlier. A
//! later peck descends at rapid to 1 mm above the previous peck's depth, inside the hole.

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::Strategy;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::fixed_axis;
use crate::flat_end_mill;
use crate::planar;
use pathcraft_geom::Vec3;
use pathcraft_job::DRILL_CLEARANCE;
use pathcraft_job::Drill;
use pathcraft_job::DrillKind;

/// How much larger than the tool a drawn hole may be before drilling it is reported (D48): a
/// drill cuts its own diameter, and a drawing's hole a few hundredths larger is a fit, not a
/// different hole.
const HOLE_FIT: f64 = 0.05;

/// Rapids stop this far above `material_top` (the linking rule).
const STANDOFF: f64 = 1.0;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_HOLES: usize = 100_000;
pub const MAX_PECKS: usize = 10_000;

/// The selected circles, filtered by diameter, with diagnostics for what was left out.
#[allow(clippy::type_complexity)]
pub(crate) fn holes(
    drill: &Drill,
    ctx: &Context,
) -> Result<(Vec<(usize, Vec3, f64)>, Vec<Diagnostic>), StrategyError> {
    let op = ctx.op_pointer.as_str();
    let select = &ctx.select;
    let curves = planar::selected_curves(ctx, select)?;
    let explicit = !matches!(select, pathcraft_job::Selection::All);
    let mut holes = Vec::new();
    let mut not_circles = Vec::new();
    let mut filtered = Vec::new();
    for (i, c) in curves {
        match planar::circle(c) {
            None => not_circles.push(i),
            Some((p, d)) => match drill.diameters {
                Some([lo, hi]) if d < lo - 1e-9 || d > hi + 1e-9 => filtered.push(i),
                _ => holes.push((i, Vec3::new(p.x, p.y, 0.0), d)),
            },
        }
    }
    let mut diags = Vec::new();
    let list = |v: &[usize]| {
        v.iter()
            .take(10)
            .map(|&i| crate::contour_number(i).to_string())
            .collect::<Vec<_>>()
            .join(", ")
            + if v.len() > 10 { ", …" } else { "" }
    };
    if !not_circles.is_empty() {
        diags.push(Diagnostic {
            // Selected by hand, a curve that is not drilled is worth a warning; under `all`
            // the outlines of other operations are expected.
            severity: if explicit {
                Severity::Warning
            } else {
                Severity::Info
            },
            code: code::NOT_DRILLED,
            pointer: format!("{op}/geometry/select"),
            message: format!(
                "{} curves are not full circles and are not drilled: contours {}",
                not_circles.len(),
                list(&not_circles)
            ),
            at: None,
        });
    }
    if !filtered.is_empty() {
        diags.push(Diagnostic {
            severity: Severity::Info,
            code: code::NOT_DRILLED,
            pointer: format!("{op}/kind/drill/diameters"),
            message: format!(
                "{} circles are outside the diameter range and are not drilled: contours {}",
                filtered.len(),
                list(&filtered)
            ),
            at: None,
        });
    }
    if holes.len() > MAX_HOLES {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/geometry/select"),
            format!("more than {MAX_HOLES} holes"),
        ));
    }
    Ok((holes, diags))
}

/// How much smaller than the tool a drawn hole may be before drilling it is refused: the
/// tolerance of the comparison, not a fit (a drill cuts its own diameter).
const HOLE_SMALLER: f64 = 1e-3;

/// Refuses holes the tool is larger than, before anything is planned: drilling them would cut
/// them oversized, a gouge the verifier reports only as unnamed findings after the whole program
/// is computed. The error names both diameters and every such contour, each as a detail at its
/// curve and centre.
fn too_small(holes: &[(usize, Vec3, f64)], d_tool: f64, op: &str) -> Result<(), StrategyError> {
    let small: Vec<_> = holes
        .iter()
        .filter(|&&(_, _, d)| d < d_tool - HOLE_SMALLER)
        .collect();
    let Some(&&(first, _, d_first)) = small.first() else {
        return Ok(());
    };
    let mm = crate::engrave::mm;
    let what = if small.len() == 1 {
        format!(
            "the hole of contour {} (diameter {} mm)",
            crate::contour_number(first),
            mm(d_first)
        )
    } else {
        format!(
            "{} selected holes, the first of them contour {} (diameter {} mm)",
            small.len(),
            crate::contour_number(first),
            mm(d_first)
        )
    };
    let mut e = StrategyError::new(
        code::HOLE_SMALLER_THAN_TOOL,
        format!("{op}/tool"),
        format!(
            "the tool cuts {} mm, larger than {what}. Choose a tool no larger than the hole, or \
             leave the hole out of the selection",
            mm(d_tool)
        ),
    );
    e.details = small
        .iter()
        .map(|&&(i, p, d)| crate::ErrorDetail {
            code: code::HOLE_SMALLER_THAN_TOOL,
            message: format!(
                "contour {} is a hole of diameter {} mm; the tool cuts {} mm",
                crate::contour_number(i),
                mm(d),
                mm(d_tool)
            ),
            curves: vec![i],
            at: Some(pathcraft_geom::Vec2::new(p.x, p.y)),
        })
        .collect();
    Err(e)
}

impl Strategy for Drill {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let d_tool = flat_end_mill(ctx, "drill")?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        if ctx.tool.ramp_limit() < 90.0 {
            return err(
                code::INVALID_VALUE,
                "/tool",
                "drilling plunges straight down; this tool cannot cut at its centre".to_owned(),
            );
        }
        let (holes, mut diagnostics) = holes(self, ctx)?;
        if holes.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry/select",
                "no full circles to drill among the selected curves".to_owned(),
            );
        }
        too_small(&holes, d_tool, op)?;
        let top = ctx.heights.top.unwrap_or(ctx.stock.max.z);
        let Some(bottom) = ctx.heights.bottom else {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                "required: a 2D drawing has no depth of its own".to_owned(),
            );
        };
        if bottom >= top {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!("{bottom} is not below the top {top}"),
            );
        }
        let flutes = ctx.tool.flute_length;
        if top - bottom > flutes {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!(
                    "the holes are {} mm deep, more than the flute length {flutes} mm",
                    top - bottom
                ),
            );
        }
        let clearance = self.clearance.unwrap_or(DRILL_CLEARANCE);
        let r_plane = top + clearance;
        if r_plane + STANDOFF > ctx.safe_z {
            return err(
                code::INVALID_VALUE,
                "/kind/drill/clearance",
                format!(
                    "the R plane {r_plane} must be at least {STANDOFF} mm below safe_z {}",
                    ctx.safe_z
                ),
            );
        }
        let depths = match self.cycle {
            DrillKind::Peck { depth } => {
                let n = ((top - bottom) / depth - 1e-9).ceil().max(1.0);
                if !(n.is_finite() && n <= MAX_PECKS as f64) {
                    return err(
                        code::TOO_LARGE,
                        "/kind/drill/cycle/peck/depth",
                        format!("more than {MAX_PECKS} pecks per hole"),
                    );
                }
                let n = n as usize;
                (1..=n)
                    .map(|k| {
                        if k == n {
                            bottom
                        } else {
                            top - depth * k as f64
                        }
                    })
                    .collect()
            }
            DrillKind::Simple | DrillKind::Dwell { .. } => vec![bottom],
        };
        let dwell = match self.cycle {
            DrillKind::Dwell { seconds } => Some(seconds),
            _ => None,
        };

        let mut chains = Vec::with_capacity(holes.len() * depths.len());
        for (i, p, d) in holes {
            if d > d_tool + HOLE_FIT {
                // D48: drilling cuts the tool's diameter, so the hole comes out undersized.
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: code::HOLE_LARGER_THAN_TOOL,
                    pointer: format!("{op}/geometry/select"),
                    message: format!(
                        "contour {no} is a hole of diameter {d} mm at ({:.3}, {:.3}); drilling cuts \
                         it at the tool's {d_tool} mm. Use a drill of the hole's diameter, or cut \
                         the hole with a pocket or a profile",
                        p.x,
                        p.y,
                        no = crate::contour_number(i)
                    ),
                    at: Some(Vec3::new(p.x, p.y, bottom)),
                });
            }
            let mut above = (top).max(r_plane - STANDOFF);
            for (k, &z) in depths.iter().enumerate() {
                chains.push(Chain {
                    points: vec![Vec3::new(p.x, p.y, z)],
                    bends: vec![],
                    material_top: above,
                    enters_material: true,
                    dwell: if k + 1 == depths.len() { dwell } else { None },
                    group: i,
                    entry_room: 0.0,
                    waste: None,
                    lead_room: [0.0, 0.0],
                    line_room: [0.0, 0.0],
                    feed_scale: Vec::new(),
                    power: Vec::new(),
                });
                above = z;
            }
        }
        Ok(Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: true,
                links: Vec::new(),
            },
            diagnostics,
        })
    }
}

#[cfg(test)]
mod tests;
