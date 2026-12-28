//! Engrave: the tool's tip follows the selected curves of a drawing on centre at a depth.
//!
//! Source: no published algorithm: the tool-centre path is the drawing itself (`track`, arcs as
//! arcs), open curves in the direction they are drawn and closed ones as loops from their first
//! vertex, each at `heights.bottom`. The width of the line comes from the cutter's shape
//! (`pathcraft_tool`, module docs): at the depth `h` below the top a cutter cuts as wide as its
//! cross-section there, `2 ρ(h)`: `tip + 2 h tan(angle / 2)` for a V-bit or an engraver up to
//! its body diameter, the diameter for a flat end mill, `2 √(h (d − h))` for a ball below its
//! radius. Levels are spread evenly from the top to the bottom as in `profile`, one level by
//! default; a curve's levels form one group (depth first), so linking orders the curves.
//!
//! A cutter that is narrower at its tip than its body (a cone, a ball, a bull nose) leaves a
//! line narrower near its bottom than the body, at every depth: material stands beside and
//! above its tip. Rapids must not touch any (the oracle sweeps a rapid with the cylinder of the
//! cutter's radius from its tip), so every pass of such a cutter ends with a feed straight up
//! to the material top, as a waterline loop's does, and the next pass's rapid descent stops
//! above the material top, not in the line an earlier pass cut; linking feeds both like a
//! plunge. A flat end mill's cylinder is its own slot: its passes end at their depth, and a
//! deeper pass comes down at rapid to the one before.
//!
//! The engraving is cut into the stock top, which `heights.top` may only repeat: what an
//! earlier operation removed is not known here, so the depth, the width and the lift-out
//! could not be measured from a lower surface (as in `vcarve`). The depth stays within the
//! cutter's cutting length (`flute_length`): above it the shank would rub the line. Deeper than
//! a cone's flank is high, its cylindrical body cuts, and the line is as wide as the body; the
//! diagnostic says so. The points of all passes together stay within `profile::MAX_POINTS`.
//!
//! With `onto` the curves are engraved into a 3D part's surface instead ([`projected`]).

pub mod projected;
#[cfg(test)]
mod tests;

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
use crate::planar;
use crate::profile;
use crate::track::Traced;
use pathcraft_job::Engrave;

/// Heights closer than this are equal.
const EPS: f64 = 1e-9;

/// The width (mm) of the line the context's tool cuts with its tip `depth` below the surface:
/// twice its cutting radius at that height. `None` deeper than its cutting length, and for a
/// tool whose shape is none.
pub fn cut_width(tool: &pathcraft_tool::Tool, depth: f64) -> Option<f64> {
    tool.cutting_radius(depth).map(|r| 2.0 * r)
}

impl Strategy for Engrave {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let h = ctx.heights;
        let tool = &ctx.tool;
        // The tip runs on the curves at the bottom: nothing an allowance could be left on
        // (the job's validation says the same; rule 2).
        for (name, v) in [
            ("allowance_xy", h.allowance_xy),
            ("allowance_z", h.allowance_z),
        ] {
            if v.is_some() {
                return err(
                    code::UNSUPPORTED,
                    &format!("/heights/{name}"),
                    format!(
                        "an engraving follows its curves on centre at `bottom`; `{name}` does \
                         not apply, remove it"
                    ),
                );
            }
        }
        // Projected onto a 3D part (M5.14): its own planning.
        if let Some(onto) = &self.onto {
            return projected::plan(onto, ctx);
        }
        // The line is cut into the stock top: the depth, the width and the lift-out all count
        // from the surface that stands (module docs).
        let stock_top = ctx.stock.max.z;
        let top = h.top.unwrap_or(stock_top);
        if !(top.is_finite() && stock_top.is_finite()) {
            return err(
                code::INVALID_VALUE,
                "/heights/top",
                "must be finite".to_owned(),
            );
        }
        if (top - stock_top).abs() > EPS {
            return err(
                code::UNSUPPORTED,
                "/heights/top",
                format!(
                    "an engraving is cut into the stock top ({stock_top}): a top of {top} is \
                     not implemented (engraving a surface an earlier operation lowered needs \
                     the material it left); remove `heights.top`"
                ),
            );
        }
        let Some(bottom) = h.bottom else {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                "required: a 2D drawing has no depth of its own".to_owned(),
            );
        };
        let depth = top - bottom;
        if !(depth.is_finite() && depth > EPS) {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!("{bottom} is not below the top {top}"),
            );
        }
        if depth > tool.flute_length + EPS {
            // Deeper than the cutting length, the shank would rub the line it just cut.
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!(
                    "the engraving is {depth} mm deep, more than the cutting length \
                     (flute_length) {} mm of tool T{} ({})",
                    tool.flute_length, tool.number, tool.name
                ),
            );
        }
        let Some(width) = cut_width(tool, depth.min(tool.flute_length)) else {
            return err(
                code::INVALID_VALUE,
                "/tool",
                format!(
                    "tool T{} ({}) has no cutting shape at {depth} mm above its tip",
                    tool.number, tool.name
                ),
            );
        };
        let step = h.step_down.unwrap_or(depth);
        if !(step.is_finite() && step > 0.0) {
            return err(
                code::INVALID_VALUE,
                "/heights/step_down",
                format!("must be above 0, is {step}"),
            );
        }
        let levels = profile::levels(top, bottom, step, None).ok_or_else(|| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/heights/step_down"),
                format!("more than {} levels", profile::MAX_LEVELS),
            )
        })?;

        let mut diagnostics = vec![Diagnostic {
            severity: Severity::Info,
            code: code::CUT_WIDTH,
            pointer: format!("{op}/heights/bottom"),
            message: width_message(tool, depth, width),
            at: None,
        }];

        // Narrower at its tip than its body: the body's cylinder, which the oracle sweeps a
        // rapid with, does not fit the line this cutter leaves at any depth.
        let lift_out = tool
            .cutting_radius(0.0)
            .is_none_or(|r| 2.0 * r < tool.effective_diameter() - EPS);
        let mut budget = profile::MAX_POINTS;
        // The points every pass copies, across all curves and passes.
        let mut output = profile::MAX_POINTS;
        let mut chains = Vec::new();
        let mut group = 0;
        for (ci, c) in planar::selected_curves(ctx, &ctx.select)? {
            crate::checkpoint(&ctx.cancel, op)?;
            // On the curve itself both sides are cut: chords are as good as tangents.
            let path = Traced::new(c, None, false, &mut budget)
                .map_err(|m| StrategyError::new(code::TOO_LARGE, format!("{op}/geometry"), m))?;
            let whole = path.whole();
            if whole.pts.len() < 2 {
                // A drawing's curve has two vertices at least; never dropped without a word.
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
            let mut prev = top;
            for &z in &levels {
                output = output
                    .checked_sub(whole.pts.len().saturating_add(1))
                    .ok_or_else(|| {
                        StrategyError::new(
                            code::TOO_LARGE,
                            format!("{op}/heights/step_down"),
                            format!(
                                "the engraving's passes hold more than {} points; select \
                                 fewer curves or cut in fewer passes (a larger step_down)",
                                profile::MAX_POINTS
                            ),
                        )
                    })?;
                let (mut points, mut bends) = whole.lift(z);
                if lift_out {
                    crate::feed_out(&mut points, &mut bends, top);
                }
                chains.push(Chain {
                    points,
                    bends,
                    material_top: prev,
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
                // A flat end mill's slot takes its body: the next pass may come down in it.
                // Every other cutter left its line, and the stock beside it is at the top.
                if !lift_out {
                    prev = z;
                }
            }
            group += 1;
        }
        if chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no curves to engrave among the selection".to_owned(),
            );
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

/// The `cut_width` diagnostic: the line's width at the surface for the tool and depth, its
/// width at the bottom where the tool has a tip, and whether a cone's body cuts.
pub(crate) fn width_message(tool: &pathcraft_tool::Tool, depth: f64, width: f64) -> String {
    let cutter = tool.effective_cutter();
    let mut m = format!(
        "tool T{} ({}, {} {}) cuts a line {} mm wide at the top, {} mm deep",
        tool.number,
        tool.name,
        if cutter.kind_name().starts_with('e') {
            "an"
        } else {
            "a"
        },
        cutter.kind_name(),
        mm(width),
        mm(depth)
    );
    if let (Some(tip), Some(angle)) = (cutter.tip_diameter(), cutter.included_angle()) {
        m.push_str(&format!(
            " ({} mm at the tip, {}° included angle)",
            mm(tip),
            mm(angle)
        ));
        if let Some(cone) = cutter.cone_height()
            && depth > cone + EPS
        {
            m.push_str(&format!(
                "; this is deeper than its cone is high ({} mm), so its body cuts at the full \
                 diameter",
                mm(cone)
            ));
        }
    }
    m
}

/// A length to 0.001 mm, without trailing zeros.
pub(crate) fn mm(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}
