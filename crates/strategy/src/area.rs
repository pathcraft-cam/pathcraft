//! The area an operation cuts, seen along its tool axis: what the 3D view shades while the
//! operation's geometry is chosen (M2d.2), from the strategies' own region building.
//!
//! Source: mathematical morphology (J. Serra, "Image Analysis and Mathematical Morphology",
//! Academic Press 1982, ch. II, dilation): a round tool of radius r whose centre covers a set C
//! sweeps C ⊕ r. The centre sets are the strategies' own: a pocket's zone (`pocket::zone`), whose
//! dilation is what its passes clear (adaptive clearing keeps its passes in the same zone; the
//! small corners its corner radius leaves are reported by its plan, not cut out here); an outside or inside profile's centre area
//! (`profile::outside_area`, `profile::centre_area`), whose boundary the tool follows, so it sweeps the band
//! (G ⊕ r) \ (G ⊖ r), the points within r of that boundary; a profile *on* the curves follows
//! the curves themselves and sweeps the points within r of them. Dilations are offsets
//! (`geom::offset_loops`, which keeps the raw offset pieces no closer than r to the curves);
//! the band's two boundaries become regions by even-odd nesting (`geom::regions_from_loops`).
//! The band of an open curve is the offset of the closed curve that runs along it and back,
//! whose raw offsets lie on both sides with half circles at its two ends. Drilling cuts the
//! tool's disc at the centre of every selected circle (`drill::holes`). Thread milling cuts the
//! ring between each selected circle and the thread's major diameter (a hole) or minor
//! diameter (a boss), the ISO 68-1 basic profile's (`thread::rings`).

use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::fixed_axis;
use crate::flat_end_mill;
use crate::planar;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_geom::offset_loops;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::OpKind;
use pathcraft_job::ProfileSide;

/// What an operation cuts, in the setup's workpiece frame, seen along `axis`.
#[derive(Debug, Clone, PartialEq)]
pub struct CutArea {
    /// The tool axis the area is seen along (v1: +Z only).
    pub axis: UnitVec3,
    /// The diameter the tool cuts, mm.
    pub tool_diameter: f64,
    /// The area the tool sweeps: a pocket's cleared area, a profile's band. Empty for drilling.
    pub regions: Vec<Region>,
    /// Drilling: the selected circles drilled, by curve index, centre and drawn diameter.
    pub holes: Vec<(usize, Vec2, f64)>,
    /// What is not cut, and why (a region too narrow for the tool, a curve not drilled).
    pub diagnostics: Vec<Diagnostic>,
}

/// The area operation `kind` cuts in `ctx` (its drawing's curves in `ctx.planar`): for a
/// pocket, a profile and drilling; every other kind is `unsupported`. Errors are the
/// strategy's (an open curve in a pocket's selection, crossing curves, a tool that is not a
/// flat end mill, a tool axis other than +Z: `unsupported_axis_mode`).
pub fn cut_area(kind: &OpKind, ctx: &Context) -> Result<CutArea, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = fixed_axis(&ctx.tool_axis, op)?;
    let name = kind.name();
    let d = match kind {
        OpKind::Pocket(_) | OpKind::Adaptive(_) | OpKind::Profile(_) | OpKind::Drill(_) => {
            flat_end_mill(ctx, name)?
        }
        // The thread mill's crest diameter; the tool itself is checked by its plan.
        OpKind::Thread(_) => ctx.tool.cutter.diameter(),
        _ => {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op}/kind"),
                format!(
                    "the cut area is shown for profile, pocket, adaptive clearing, drilling and \
                     thread milling, not for {name}"
                ),
            ));
        }
    };
    let r = d / 2.0;
    let mut out = CutArea {
        axis,
        tool_diameter: d,
        regions: Vec::new(),
        holes: Vec::new(),
        diagnostics: Vec::new(),
    };
    let geo = |what: String, e: GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry"),
            format!("{what}: {e}"),
        )
    };
    match kind {
        // Adaptive clearing keeps its passes in the pocket's tool-centre zone (`adaptive`), so
        // it sweeps the pocket's area.
        OpKind::Pocket(_) | OpKind::Adaptive(_) => {
            let base = crate::pocket::centre_inset(ctx, d);
            for (ri, region) in planar::selected_regions(ctx, &ctx.select)?
                .iter()
                .enumerate()
            {
                let Some(zone) =
                    crate::pocket::zone(ctx, region, ri, base, d, &mut out.diagnostics)?
                else {
                    continue;
                };
                let boundaries: Vec<Polyline> = zone
                    .iter()
                    .flat_map(|z| std::iter::once(z.outer()).chain(z.holes()).cloned())
                    .collect();
                // Every boundary has its zone on the left: growing moves them to the right.
                let grown = offset_loops(&boundaries, -r, OffsetLimits::default())
                    .map_err(|e| geo(format!("region {ri}"), e))?;
                out.regions.extend(
                    regions_from_loops(&grown).map_err(|e| geo(format!("region {ri}"), e))?,
                );
            }
        }
        OpKind::Profile(p) => match p.side {
            ProfileSide::Outside => {
                let parts = crate::profile::distinct(planar::selected_regions(ctx, &ctx.select)?);
                for g in &crate::profile::outside_area(ctx, &parts, d)? {
                    out.regions
                        .extend(band(&g.area, r).map_err(|e| geo("regions".to_owned(), e))?);
                }
            }
            ProfileSide::Inside => {
                for (ri, region) in planar::selected_regions(ctx, &ctx.select)?
                    .iter()
                    .enumerate()
                {
                    let centre = crate::profile::centre_area(ctx, region, ri, false, d)?;
                    if centre.is_empty() {
                        let b = region.bbox();
                        out.diagnostics.push(Diagnostic {
                            severity: Severity::Warning,
                            code: code::UNREACHABLE,
                            pointer: format!("{op}/geometry"),
                            message: format!(
                                "region {ri} ({} to {}) is narrower than the tool ({d} mm) plus \
                                 allowance; it is not cut",
                                b.min, b.max
                            ),
                            at: None,
                        });
                    }
                    for g in &centre {
                        out.regions
                            .extend(band(g, r).map_err(|e| geo(format!("region {ri}"), e))?);
                    }
                }
            }
            ProfileSide::On => {
                for (i, c) in planar::selected_curves(ctx, &ctx.select)? {
                    match curve_band(c, r) {
                        Ok(b) => out.regions.extend(b),
                        // Never silently: the curve is still cut, only its band is not shown.
                        Err(e) => out.diagnostics.push(Diagnostic {
                            severity: Severity::Warning,
                            code: code::INVALID_VALUE,
                            pointer: format!("{op}/geometry"),
                            message: format!(
                                "the band the tool sweeps along contour {no}: {e}",
                                no = crate::contour_number(i)
                            ),
                            at: None,
                        }),
                    }
                }
            }
        },
        OpKind::Drill(dr) => {
            let (holes, diagnostics) = crate::drill::holes(dr, ctx)?;
            out.diagnostics.extend(diagnostics);
            out.holes = holes
                .into_iter()
                .map(|(i, p, dia)| (i, Vec2::new(p.x, p.y), dia))
                .collect();
        }
        OpKind::Thread(t) => {
            let (rings, diagnostics) = crate::thread::rings(t, ctx)?;
            out.diagnostics.extend(diagnostics);
            for (x, y, lo, hi) in rings {
                let c = Vec2::new(x, y);
                let circle = |r: f64| {
                    Polyline::new(
                        vec![
                            Vertex::arc(c + Vec2::new(r, 0.0), 1.0),
                            Vertex::arc(c - Vec2::new(r, 0.0), 1.0),
                        ],
                        true,
                    )
                };
                let ring = circle(hi)
                    .and_then(|outer| Ok(vec![outer, circle(lo)?]))
                    .and_then(|loops| regions_from_loops(&loops))
                    .map_err(|e| geo(format!("the thread at ({x}, {y})"), e))?;
                out.regions.extend(ring);
            }
        }
        _ => {}
    }
    Ok(out)
}

/// The points within `r` of the boundaries of `g`: (g ⊕ r) \ (g ⊖ r).
fn band(g: &Region, r: f64) -> Result<Vec<Region>, GeomError> {
    let mut loops = Vec::new();
    for part in g
        .offset(r, OffsetLimits::default())?
        .into_iter()
        .chain(g.offset(-r, OffsetLimits::default())?)
    {
        loops.push(part.outer().clone());
        loops.extend(part.holes().iter().cloned());
    }
    regions_from_loops(&loops)
}

/// The points within `r` of curve `c`, open or closed.
pub(crate) fn curve_band(c: &Polyline, r: f64) -> Result<Vec<Region>, GeomError> {
    if c.is_closed() {
        // Both sides of the closed curve, each offset closing by itself.
        let mut loops = offset_loops(std::slice::from_ref(c), r, OffsetLimits::default())?;
        loops.extend(offset_loops(
            std::slice::from_ref(c),
            -r,
            OffsetLimits::default(),
        )?);
        return regions_from_loops(&loops);
    }
    let loops = offset_loops(&[there_and_back(c)?], r, OffsetLimits::default())?;
    regions_from_loops(&loops)
}

/// The closed curve along open curve `c` and back: its raw offsets lie on both sides of `c`,
/// joined by half circles at its ends.
fn there_and_back(c: &Polyline) -> Result<Polyline, GeomError> {
    // A closed curve needs three vertices: one segment is split at its middle (an arc into two
    // arcs of half its sweep, bulge tan(θ/8)).
    let split;
    let c = match c.vertices() {
        [a, b] => {
            let d = b.p - a.p;
            // The arc's middle lies off the chord's by the sagitta, bulge·chord/2, on its right
            // for a counter-clockwise arc.
            let mid = (a.p + b.p) * 0.5 + Vec2::new(d.y, -d.x) * (a.bulge / 2.0);
            let half = m::tan(m::atan(a.bulge) / 2.0);
            split = Polyline::new(
                vec![
                    Vertex::arc(a.p, half),
                    Vertex::arc(mid, half),
                    Vertex::line(b.p),
                ],
                false,
            )?;
            &split
        }
        _ => c,
    };
    let fwd = c.vertices();
    let back = c.reversed();
    let back = back.vertices();
    let (Some(last), Some(turn)) = (fwd.last(), back.first()) else {
        return Err(GeomError::NotClosed);
    };
    let mut v: Vec<Vertex> = fwd.get(..fwd.len() - 1).unwrap_or_default().to_vec();
    // The end vertex starts the way back.
    v.push(Vertex::arc(last.p, turn.bulge));
    v.extend(
        back.get(1..back.len().saturating_sub(1))
            .unwrap_or_default()
            .iter()
            .copied(),
    );
    Polyline::new(v, true)
}

#[cfg(test)]
mod tests;
