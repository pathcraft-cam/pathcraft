//! Facing: flatten the stock top with parallel passes of a flat end mill.
//!
//! Source: no published algorithm; elementary geometry. Direction-parallel (raster) passes are the
//! standard face-milling pattern in machining textbooks. Pass centres are spread evenly so that
//! the outer passes are flush with the stock edges and no gap between neighbours exceeds the
//! stepover; levels are spread evenly between top and bottom.
//!
//! The passes cover the stock outline (the box, seen along the tool axis) in levels from
//! `heights.top` to `heights.bottom`. Each pass runs `overrun` past the stock its swath touches
//! (the band within the tool radius of its centre line) on both ends, so with the default overrun
//! the tool enters and leaves the stock from the side, outside the material; at an angle the
//! passes near the corners of the turned outline are shorter. A zigzag's neighbours meet at the
//! outer of their two ends, so the link between them keeps the same distance from the stock.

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
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Facing;
use pathcraft_job::FacingPattern;

/// Default depth per level as a fraction of the effective tool diameter.
pub const DEFAULT_STEP_DOWN: f64 = 0.25;
/// Default overrun beyond the tool radius (mm), so the tool clears the stock edge.
pub const OVERRUN_CLEARANCE: f64 = 1.0;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = 10_000;
pub const MAX_PASSES: usize = 100_000;

/// Heights closer than this are equal.
const EPS: f64 = 1e-9;

impl Strategy for Facing {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };

        let d = flat_end_mill(ctx, "facing")?;
        let r = d / 2.0;
        let stock = ctx.stock;
        let h = ctx.heights;

        let top = h.top.unwrap_or(stock.max.z);
        if top < stock.max.z - EPS {
            return err(
                code::INVALID_VALUE,
                "/heights/top",
                format!(
                    "{top} is below the stock top {}; the first level would cut more than one step down",
                    stock.max.z
                ),
            );
        }
        let bottom = match (h.bottom, ctx.part_top) {
            (Some(b), _) => b,
            (None, Some(p)) => p + h.allowance_z.unwrap_or(0.0),
            (None, None) => {
                return err(
                    code::INVALID_VALUE,
                    "/heights/bottom",
                    "needed: the operation has no part to face down to".to_owned(),
                );
            }
        };
        if bottom < stock.min.z - EPS {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!("{bottom} is below the stock bottom {}", stock.min.z),
            );
        }
        if let Some(p) = ctx.part_top
            && bottom < p - EPS
        {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!("{bottom} is below the part top {p}; facing would cut into the part"),
            );
        }

        let toolpath = |chains| Toolpath {
            axis,
            chains,
            reorder: false,
            links: Vec::new(),
        };
        if top - bottom <= EPS {
            return Ok(Plan {
                toolpath: toolpath(vec![]),
                diagnostics: vec![Diagnostic {
                    severity: Severity::Warning,
                    code: code::NOTHING_TO_CUT,
                    pointer: format!("{op}/heights"),
                    message: format!("top {top} and bottom {bottom} leave nothing to face"),
                    at: None,
                }],
            });
        }

        let step_down = h.step_down.unwrap_or(DEFAULT_STEP_DOWN * d);
        // Job validation checks these too; a context built in code must not bypass them.
        if !(step_down.is_finite() && step_down > 0.0) {
            return err(
                code::INVALID_VALUE,
                "/heights/step_down",
                format!("must be above 0, is {step_down}"),
            );
        }
        if !(self.stepover.is_finite() && self.stepover > 0.0 && self.stepover <= 1.0) {
            return err(
                code::INVALID_VALUE,
                "/kind/facing/stepover",
                format!("must be above 0 and at most 1, is {}", self.stepover),
            );
        }
        if step_down > ctx.tool.flute_length {
            return err(
                code::INVALID_VALUE,
                "/heights/step_down",
                format!(
                    "{step_down} is more than the flute length {}",
                    ctx.tool.flute_length
                ),
            );
        }
        let levels = ((top - bottom) / step_down - EPS).ceil().max(1.0);
        if !(levels.is_finite() && levels <= MAX_LEVELS as f64) {
            return err(
                code::TOO_LARGE,
                "/heights/step_down",
                format!("{levels} levels; the limit is {MAX_LEVELS}"),
            );
        }
        let levels = levels as usize;

        let overrun = self.overrun.unwrap_or(r + OVERRUN_CLEARANCE);
        let enters_material = overrun < r;
        if enters_material && ctx.tool.ramp_limit() < 90.0 {
            return err(
                code::INVALID_VALUE,
                "/kind/facing/overrun",
                format!(
                    "{overrun} is less than the tool radius {r}, so each pass plunges into material, which this tool cannot do"
                ),
            );
        }

        // Pass direction u, across direction w, both perpendicular to the tool axis (+Z).
        let (sin, cos) = m::sin_cos_deg(self.angle);
        let u = Vec3::new(cos, sin, 0.0);
        let w = Vec3::new(-sin, cos, 0.0);
        let corners = [
            Vec3::new(stock.min.x, stock.min.y, 0.0),
            Vec3::new(stock.max.x, stock.min.y, 0.0),
            Vec3::new(stock.min.x, stock.max.y, 0.0),
            Vec3::new(stock.max.x, stock.max.y, 0.0),
        ];
        let range = |dir: Vec3| {
            corners
                .iter()
                .map(|c| c.dot(dir))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                    (lo.min(x), hi.max(x))
                })
        };
        let (s0, s1) = range(u);
        let (t0, t1) = range(w);

        let centres = pass_centres(t0, t1, r, self.stepover * d).ok_or_else(|| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/kind/facing/stepover"),
                format!("more than {MAX_PASSES} passes per level"),
            )
        })?;
        // Each pass spans what its swath (the band within r of its centre line) holds of the
        // stock, plus the overrun on both ends; on a turned stock the outer passes are shorter.
        let outline: Vec<(f64, f64)> = [corners[0], corners[1], corners[3], corners[2]]
            .iter()
            .map(|c| (c.dot(u), c.dot(w)))
            .collect();
        let mut ends: Vec<(f64, f64)> = centres
            .iter()
            .map(|&t| {
                let (lo, hi) = band_span(&outline, t - r, t + r).unwrap_or((s0, s1));
                (lo - overrun, hi + overrun)
            })
            .collect();
        // A zigzag links neighbours at their shared end along the across direction: both take
        // the outer of the two, so the link stays as far from the stock as either pass end (the
        // two swaths together hold every band the link crosses).
        if self.pattern == FacingPattern::Zigzag {
            for i in 0..ends.len().saturating_sub(1) {
                let (Some(&(a0, b0)), Some(&(a1, b1))) = (ends.get(i), ends.get(i + 1)) else {
                    continue;
                };
                let (e0, e1) = if i % 2 == 0 {
                    ((a0, b0.max(b1)), (a1, b0.max(b1)))
                } else {
                    ((a0.min(a1), b0), (a0.min(a1), b1))
                };
                if let Some(x) = ends.get_mut(i) {
                    *x = e0;
                }
                if let Some(x) = ends.get_mut(i + 1) {
                    *x = e1;
                }
            }
        }
        let at = |s: f64, t: f64, z: f64| {
            let p = u * s + w * t;
            Vec3::new(p.x, p.y, z)
        };

        let mut chains = Vec::new();
        let mut material_top = stock.max.z;
        for k in 1..=levels {
            // The last level lands exactly on `bottom`.
            let z = if k == levels {
                bottom
            } else {
                top - (top - bottom) * (k as f64 / levels as f64)
            };
            match self.pattern {
                FacingPattern::Zigzag => {
                    let mut points = Vec::with_capacity(2 * centres.len());
                    for (i, (&t, &(a, b))) in centres.iter().zip(&ends).enumerate() {
                        let (from, to) = if i % 2 == 0 { (a, b) } else { (b, a) };
                        points.push(at(from, t, z));
                        points.push(at(to, t, z));
                    }
                    chains.push(Chain {
                        points,
                        bends: vec![],
                        material_top,
                        enters_material,
                        dwell: None,
                        group: 0,
                        entry_room: 0.0,
                        waste: None,
                        lead_room: [0.0, 0.0],
                        line_room: [0.0, 0.0],
                        feed_scale: Vec::new(),
                        power: Vec::new(),
                    });
                }
                FacingPattern::OneWay => {
                    for (&t, &(a, b)) in centres.iter().zip(&ends) {
                        chains.push(Chain {
                            points: vec![at(a, t, z), at(b, t, z)],
                            bends: vec![],
                            material_top,
                            enters_material,
                            dwell: None,
                            group: 0,
                            entry_room: 0.0,
                            waste: None,
                            lead_room: [0.0, 0.0],
                            line_room: [0.0, 0.0],
                            feed_scale: Vec::new(),
                            power: Vec::new(),
                        });
                    }
                }
            }
            material_top = material_top.min(z);
        }
        Ok(Plan {
            toolpath: toolpath(chains),
            diagnostics: vec![],
        })
    }
}

/// The extent along the pass direction of the part of the convex polygon `outline` (vertices
/// `(s, t)` in order, s along the passes, t across them) between `t = lo` and `t = hi`; `None`
/// when that part is empty.
fn band_span(outline: &[(f64, f64)], lo: f64, hi: f64) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    let mut add = |s: f64| {
        range = Some(range.map_or((s, s), |(a, b)| (a.min(s), b.max(s))));
    };
    let n = outline.len();
    for k in 0..n {
        let (Some(&(s0, t0)), Some(&(s1, t1))) = (outline.get(k), outline.get((k + 1) % n)) else {
            continue;
        };
        if (lo..=hi).contains(&t0) {
            add(s0);
        }
        // Where the edge crosses either bound.
        for bound in [lo, hi] {
            if (t0 - bound) * (t1 - bound) < 0.0 {
                add(s0 + (s1 - s0) * (bound - t0) / (t1 - t0));
            }
        }
    }
    range
}

/// Pass centres across `[t0, t1]` for a tool of radius `r`: the outer passes are flush with the
/// edges and neighbours are at most `step` apart. A strip no wider than the tool gets one pass
/// in the middle. `None` above `MAX_PASSES`.
fn pass_centres(t0: f64, t1: f64, r: f64, step: f64) -> Option<Vec<f64>> {
    let span = (t1 - r) - (t0 + r);
    if span <= EPS {
        return Some(vec![(t0 + t1) / 2.0]);
    }
    let gaps = (span / step - EPS).ceil().max(1.0);
    if !(gaps.is_finite() && gaps < MAX_PASSES as f64) {
        return None;
    }
    let gaps = gaps as usize;
    let spacing = span / gaps as f64;
    Some(
        (0..=gaps)
            .map(|i| {
                if i == gaps {
                    t1 - r
                } else {
                    t0 + r + spacing * i as f64
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
