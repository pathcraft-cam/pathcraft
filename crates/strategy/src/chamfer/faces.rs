//! The edges a chamfer bevels from picked slopes of a 3D part (M2j.6): the bands of
//! `strategy::picked`, read against the operation's own values.
//!
//! Source: the elementary geometry of a slope at a constant angle φ between its normal and the
//! tool axis: a strip of it that rises Δz along the axis is Δz / tan φ wide across it, and a cone
//! whose half angle θ is 90° − φ lies on it (`pathcraft_tool`'s cone, module docs of
//! `chamfer`); the bands are `picked`'s (de Berg et al., §2.2, as cited there).
//!
//! **The edge.** Each band's lower loop, where the slopes meet the wall below them, is the edge
//! the bevel starts from: the region it bounds is the part's material for an `outside` chamfer
//! and the cavity for an `inside` one, and the bevel's lower end lies at the band's lowest
//! point. The tool bevels it as it bevels a drawing's edge at the stock top (module docs of
//! `chamfer`), with the bevel's lower end at the band's height in place of `top` − D: the cone
//! reaches the operation's `width` across the axis at D = `width` / tan θ above that end. Bands
//! whose lower ends lie at one height (within `picked::FLAT_TOL`) are grown together, as a
//! drawing's regions are.
//!
//! **Values from the faces (D132).** Each band gives the chamfer's side (from its normals), its
//! width (each face's Δz / tan φ) and the half angle of the cone that lies on it (90° − φ). The
//! operation runs with its own values; one the faces contradict is a warning naming the value
//! the faces give: a `side` other than the band's, a `width` more than [`WIDTH_TOL`] from the
//! band's, a tool whose half angle is more than [`ANGLE_TOL_DEG`] from a face's.
//!
//! **Refusals.** A chamfer takes slopes, planar strips and cones alike (each face at one angle
//! to the axis, `picked`'s kinds): a picked floor, wall or curved face (one whose angle varies)
//! is `invalid_value` at its entry, one turned away from the tool `unsupported_axis_mode` (`Picked::refuse`). A
//! band whose faces are not of one width (more than [`WIDTH_TOL`] apart: two chamfers of
//! different sizes joined) is an error at its widest face, naming the narrowest. A band whose top
//! does not lie at the stock top is `unsupported`: an edge below it, after a facing, needs the
//! cone read against the part and the in-process material (D136).

use super::Cone;
use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::picked;
use crate::picked::Band;
use crate::picked::FaceKind;
use crate::picked::Picked;
use crate::picked::ToolSide;
use pathcraft_geom::Region;
use pathcraft_geom::m;
use pathcraft_job::Chamfer;
use pathcraft_job::ChamferSide;

/// A band's width (mm) the operation's `width` may differ from without a warning, and that the
/// widths of one band's faces may spread over (decided by the owner, 2026-12-20).
pub const WIDTH_TOL: f64 = 0.01;
/// How far (degrees) the tool's half angle may lie from a face's without a warning: the facets
/// of one slope already spread this far (`picked::SLOPE_TOL_DEG`; decided by the owner,
/// 2026-12-20).
pub const ANGLE_TOL_DEG: f64 = picked::SLOPE_TOL_DEG;
/// A band's top lies at the stock top when it is this close to it (mm): one height, as for a
/// floor (`picked::FLAT_TOL`).
pub const TOP_TOL: f64 = picked::FLAT_TOL;

/// Edges at one height: the regions their lower loops bound and the height of the bevel's lower
/// end.
#[derive(Debug, Clone)]
pub(super) struct Edges {
    pub regions: Vec<Region>,
    pub low: f64,
}

/// The edges of the picked bands, grouped by height (lowest first), with the warnings of the
/// values the faces contradict appended to `diagnostics` (module docs).
pub(super) fn edges(
    op: &Chamfer,
    ctx: &Context,
    cone: &Cone,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Edges>, StrategyError> {
    let picked = picked::read(ctx)?;
    if let Some((i, _)) = picked.refused(|k| matches!(k, FaceKind::Slope { .. })) {
        return Err(picked.refuse(
            i,
            "a chamfer bevels along slopes, each at one angle to the tool axis (a planar or \
             conical chamfer face; a curved face's angle varies); pick the band of a chamfer's \
             slopes",
        ));
    }
    let bands = picked.bands()?;
    let stock_top = ctx.stock.max.z;
    let tool_half = m::atan(cone.t).to_degrees();
    let mut groups: Vec<Edges> = Vec::new();
    for band in &bands {
        ctx.checkpoint()?;
        let width = band_width(&picked, band)?;
        let first = band.faces.first().copied().unwrap_or(0);
        let named = entries(&picked, &band.faces);
        if (band.high - stock_top).abs() > TOP_TOL {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                picked.at(first),
                format!(
                    "the chamfer of faces {named} ends at {:.3}, not at the stock top \
                     {stock_top}: chamfer bevels edges at the stock top; an edge below it, after \
                     a facing, is not implemented",
                    band.high
                ),
            ));
        }
        warn_values(op, ctx, &picked, band, width, tool_half, diagnostics);
        let region = lower_region(&picked, band)?;
        match groups
            .iter_mut()
            .find(|g| (g.low - band.low).abs() <= picked::FLAT_TOL)
        {
            Some(g) => g.regions.push(region),
            None => groups.push(Edges {
                regions: vec![region],
                low: band.low,
            }),
        }
    }
    if groups.is_empty() {
        return Err(StrategyError::new(
            code::NOTHING_TO_CUT,
            picked.select_pointer().to_owned(),
            "no chamfer faces among the picked faces",
        ));
    }
    groups.sort_by(|a, b| a.low.total_cmp(&b.low));
    Ok(groups)
}

/// The band's width across the axis from its faces (each Δz / tan φ), or an error at its widest
/// face where they are not one width.
fn band_width(picked: &Picked, band: &Band) -> Result<f64, StrategyError> {
    let widths: Vec<(usize, f64)> = band
        .faces
        .iter()
        .filter_map(|&i| {
            let f = picked.faces.get(i)?;
            let FaceKind::Slope { angle_deg } = f.kind else {
                return None;
            };
            let tan = m::tan(angle_deg.to_radians());
            (tan.is_finite() && tan > 0.0).then(|| (i, (f.high - f.low) / tan))
        })
        .collect();
    let narrow = widths.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1));
    let wide = widths.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1));
    let (Some((ni, nw)), Some((wi, ww))) = (narrow, wide) else {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            picked.at(band.faces.first().copied().unwrap_or(0)),
            "the band's slopes give no width",
        ));
    };
    if ww - nw > WIDTH_TOL {
        let entry = |i: usize| picked.faces.get(i).map_or(0, |f| f.entry);
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            picked.at(wi),
            format!(
                "the chamfer is not one width: face {} is {ww:.3} mm wide, face {} {nw:.3} mm; \
                 a chamfer cuts one width, so pick the faces of each width in an operation of \
                 its own",
                entry(wi),
                entry(ni)
            ),
        ));
    }
    Ok(0.5 * (nw + ww))
}

/// The warnings of the operation's values that the band contradicts (D132).
fn warn_values(
    op: &Chamfer,
    ctx: &Context,
    picked: &Picked,
    band: &Band,
    width: f64,
    tool_half: f64,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let named = entries(picked, &band.faces);
    let at = |field: &str| format!("{}{field}", ctx.op_pointer);
    let side = match band.side {
        ToolSide::Outside => ChamferSide::Outside,
        ToolSide::Inside => ChamferSide::Inside,
    };
    if side != op.side {
        let name = |s: ChamferSide| match s {
            ChamferSide::Outside => "outside",
            ChamferSide::Inside => "inside",
        };
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::FACES_DIFFER,
            pointer: at("/kind/chamfer/side"),
            message: format!(
                "the chamfer of faces {named} lies {} its edge, the side is `{}`; the operation \
                 cuts on the side it names",
                name(side),
                name(op.side)
            ),
        });
    }
    if (op.width - width).abs() > WIDTH_TOL {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::FACES_DIFFER,
            pointer: at("/kind/chamfer/width"),
            message: format!(
                "the chamfer of faces {named} is {width:.3} mm wide, the width is {} mm; the \
                 operation cuts the width it names",
                op.width
            ),
        });
    }
    // The half angle of the cone that lies on a face: 90° less the angle of its normal.
    let halves: Vec<f64> = band
        .faces
        .iter()
        .filter_map(|&i| match picked.faces.get(i)?.kind {
            FaceKind::Slope { angle_deg } => Some(90.0 - angle_deg),
            _ => None,
        })
        .collect();
    if halves.iter().any(|h| (h - tool_half).abs() > ANGLE_TOL_DEG) {
        let lo = halves.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = halves.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let faces = if hi - lo > ANGLE_TOL_DEG {
            format!("between {lo:.1}° and {hi:.1}°")
        } else {
            format!("{:.1}°", 0.5 * (lo + hi))
        };
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::FACES_DIFFER,
            pointer: at("/tool"),
            message: format!(
                "the half angle of tool T{} ({}) is {tool_half:.1}°, that of the chamfer of \
                 faces {named} {faces}: the tool's flank does not lie on the faces",
                ctx.tool.number, ctx.tool.name
            ),
        });
    }
}

/// The region the band's lower loop bounds (the part for an outside chamfer, the cavity for an
/// inside one).
fn lower_region(picked: &Picked, band: &Band) -> Result<Region, StrategyError> {
    let at = || picked.at(band.faces.first().copied().unwrap_or(0));
    let area = band.lower.signed_area().ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            at(),
            "the chamfer's lower edge is not closed",
        )
    })?;
    let ccw = if area >= 0.0 {
        band.lower.clone()
    } else {
        band.lower.reversed()
    };
    Region::new(ccw, Vec::new()).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            at(),
            format!("the chamfer's lower edge bounds no region: {e}"),
        )
    })
}

/// The entries of the faces `of` (indices into `picked.faces`), as a message lists them.
fn entries(picked: &Picked, of: &[usize]) -> String {
    let list: Vec<String> = of
        .iter()
        .filter_map(|&i| picked.faces.get(i).map(|f| f.entry.to_string()))
        .collect();
    list.join(", ")
}
