//! Isolation passes of a profile (roadmap M5.9: PCB isolation milling): loops around the
//! regions (the copper), the first touching them, each further one `overlap` of the cut's width
//! less than a full width further out.
//!
//! Source: no published algorithm beyond the offset (`geom::offset`, Liu et al. 2007): the
//! passes are contour-parallel offsets of the regions, as in M. Held, "On the Computational
//! Geometry of Pocket Machining", LNCS 500, Springer 1991, ch. 2 (offsets at a fixed step).
//! The cut's width is the cutter's at the depth (`engrave::cut_width`, from
//! `pathcraft_tool::Cutter::radius_at`), which for a V-bit changes with every hundredth of a
//! millimetre: the plan reports it with the depth it was taken at (`cut_width`).

use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use pathcraft_job::MAX_ISOLATION_PASSES;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
use pathcraft_tool::Cutter;

/// Heights closer than this are equal.
const EPS: f64 = 1e-9;

/// The isolation passes a profile asks for, worked out for its tool and depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Passes {
    /// Loops around the regions, at least 1.
    pub passes: u32,
    /// The cut's width at the depth (mm): the first loop's tool centre is half of it (plus the
    /// allowance) from the regions.
    pub width: f64,
    /// How much further out each loop runs than the one inside it (mm).
    pub step: f64,
    /// The cutter is narrower at its tip than its body (a V-bit, an engraver): each chain
    /// leaves its cut straight up at feed (`crate::feed_out`).
    pub lift_out: bool,
}

/// What [`Passes::of`] needs of the operation's heights: its top (`heights.top`, or the stock
/// top) and its depth below that.
pub(crate) struct Depth {
    pub top: f64,
    pub depth: f64,
}

impl Passes {
    /// The passes of `profile` with `ctx`'s tool, cutting from `d.top` `d.depth` mm deep;
    /// `None` without `isolation`. An inside or on profile, a pass count or overlap out of
    /// range and a cutter isolation does not cut with are errors at their fields (the job's
    /// validation says the same; rule 2). A V-bit or an engraver meets the copper at the stock
    /// top, where it is widest: a `heights.top` below it would take the width too narrow and
    /// cut into the copper, so a top other than the stock top is `unsupported` for them.
    pub(crate) fn of(
        profile: &Profile,
        ctx: &Context,
        d: &Depth,
    ) -> Result<Option<Passes>, StrategyError> {
        let depth = d.depth;
        let Some(iso) = &profile.isolation else {
            return Ok(None);
        };
        let at = format!("{}/kind/profile/isolation", ctx.op_pointer);
        let err = |field: &str, msg: String| {
            Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{at}{field}"),
                msg,
            ))
        };
        if profile.side != ProfileSide::Outside {
            return err(
                "",
                "isolation runs around the regions: it needs `side: outside`".to_owned(),
            );
        }
        if iso.passes == 0 || iso.passes > MAX_ISOLATION_PASSES {
            return err(
                "/passes",
                format!("from 1 to {MAX_ISOLATION_PASSES}, is {}", iso.passes),
            );
        }
        if !(iso.overlap.is_finite() && (0.0..1.0).contains(&iso.overlap)) {
            return err(
                "/overlap",
                format!("at least 0 and below 1, is {}", iso.overlap),
            );
        }
        let tool = &ctx.tool;
        let cone = match tool.cutter {
            Cutter::Flat { .. } => false,
            Cutter::Vbit { .. } | Cutter::Engraver { .. } => true,
            Cutter::Ball { .. }
            | Cutter::Bull { .. }
            | Cutter::Chamfer { .. }
            | Cutter::ThreadMill { .. }
            | Cutter::Drill { .. } => {
                return Err(StrategyError::new(
                    code::UNSUPPORTED,
                    format!("{}/tool", ctx.op_pointer),
                    format!(
                        "isolation cuts with a flat end mill, a V-bit or an engraver: tool T{} \
                         ({}) is a {}",
                        tool.number,
                        tool.name,
                        tool.cutter.kind_name()
                    ),
                ));
            }
        };
        let stock_top = ctx.stock.max.z;
        if cone && (d.top - stock_top).abs() > EPS {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{}/heights/top", ctx.op_pointer),
                format!(
                    "isolation with a {} cuts into the stock top ({stock_top}), where the \
                     cutter meets the copper at its widest: a top of {} is not supported; \
                     remove `heights.top`",
                    tool.cutter.kind_name(),
                    d.top
                ),
            ));
        }
        // The profile's depth is within the flute length (checked before).
        let width = if cone {
            crate::engrave::cut_width(tool, depth)
        } else {
            Some(tool.effective_diameter())
        };
        let Some(width) = width.filter(|w| w.is_finite() && *w > EPS) else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/tool", ctx.op_pointer),
                format!(
                    "tool T{} ({}) cuts no width {depth} mm above its tip",
                    tool.number, tool.name
                ),
            ));
        };
        let lift_out = tool
            .cutting_radius(0.0)
            .is_none_or(|r| 2.0 * r < tool.effective_diameter() - EPS);
        Ok(Some(Passes {
            passes: iso.passes,
            width,
            step: width * (1.0 - iso.overlap),
            lift_out,
        }))
    }

    /// The `cut_width` note: the width and the depth it was taken at, and the band the passes
    /// clear around the regions.
    pub(crate) fn diagnostic(&self, ctx: &Context, depth: f64) -> Diagnostic {
        let band = self.width + f64::from(self.passes.saturating_sub(1)) * self.step;
        Diagnostic {
            severity: Severity::Info,
            code: code::CUT_WIDTH,
            pointer: format!("{}/kind/profile/isolation", ctx.op_pointer),
            message: format!(
                "{}; isolation: {} pass{} {} mm apart clear a band {} mm wide around the regions",
                crate::engrave::width_message(&ctx.tool, depth, self.width),
                self.passes,
                if self.passes == 1 { "" } else { "es" },
                crate::engrave::mm(self.step),
                crate::engrave::mm(band)
            ),
            at: None,
        }
    }
}
