//! The edges a chamfer bevels from picked slopes of a 3D part (M2j.6): the bands of
//! `strategy::picked`, read against the operation's own values.
//!
//! Source: the elementary geometry of a band of slopes between two level loops and of the cone
//! of the tool (`pathcraft_tool`'s cone, module docs of `chamfer`): in a section across the
//! edge, the band is the segment from its lower loop to its upper loop, Δz high and W wide, and
//! the cone's flank a line rising tan θ across the axis per unit of height, θ the tool's half
//! angle; the bands are `picked`'s (de Berg et al., §2.2, as cited there).
//!
//! **What a band is.** The picked faces must all be slopes, planar strips and cones alike (each
//! at one angle to the axis, `picked`'s kinds): a floor, a wall or a curved face (one whose
//! angle varies) is `invalid_value` at its entry, a face turned away from the tool
//! `unsupported_axis_mode` (`Picked::refuse`). A band's two loops must be level: every corner of
//! its boundary lies at the band's lowest or highest point (within `picked::FLAT_TOL`), or the
//! band is an error naming the corner; inside it a cone's tessellation puts vertices on its
//! surface between the two (M2j.11). Its top lies at or below the stock top (above it is an
//! error: the stock does not hold the part), and a wall must stand below its lower loop: a slope
//! that ends on a floor or on another slope is an error at the place, since the tool's tip
//! would run into it.
//!
//! **Its width and angle.** Each face's width across the axis is measured on its true surface:
//! a planar face's from its plane, Δz / tan φ with φ its normal's angle to the axis; a cone's
//! (a face whose facets are not one plane) as the least distance across the axis from a corner
//! of its lower edge to one of its upper edge, which runs along the cone's generator where the
//! tessellation puts corners above each other (the facets' own planes cut the cone's corners
//! and lie W·cos(δ/2) wide). The widths of a band's faces lie within [`WIDTH_TOL`] of each
//! other, or the band is an error at its widest face naming its narrowest; the band's width W
//! is their mean, and the half angle of the cone that lies on it is α = atan(W / Δz).
//!
//! **Values from the faces (D132).** The band gives the chamfer's side, width and the angle of
//! the tool that fits it. The operation runs with its own values where that never puts the
//! tool into the part:
//! - `side`: one other than the bands' is an error naming both, and so are bands of both sides
//!   in one operation;
//! - `width`: the bevel's top stays at the band's top and the width is measured down from it.
//!   A width more than [`WIDTH_TOL`] below the band's cuts that much of it and leaves the rest
//!   along its lower edge (a `faces_differ` warning naming the band's width; the tip runs at
//!   the cut's lower end, where the band goes on below it); one more than [`WIDTH_TOL`] above it
//!   would cut the wall below and is an error naming the band's width; within it the whole band
//!   is cut, the tip `tip_offset` below it beside the wall;
//! - the tool's half angle θ: the tool is placed so that its flank lies on the band where θ is
//!   α and on its free side otherwise, touching the band's top edge when θ is wider and the
//!   cut's lower end when it is narrower, so a flank never crosses the face. A θ more than
//!   [`ANGLE_TOL_DEG`] from α is a `faces_differ` warning naming both and the material left.
//!
//! **The placement.** In the section, with the tip at height z₀ and the flank at distance
//! a + (z − z₀)·tan θ from the tool's axis at height z, the centre lies s from the lower loop,
//! on the tool's side, where s is the least distance that keeps the flank off the material at
//! the band's top (the band W from the loop), at the cut's lower end or the loop (the band
//! (z − z_low)·W / Δz from it) and along the wall below (0): every constraint is linear in z,
//! so its ends bound it. The band's width there is each face's narrowest facet's: a cone's facets
//! are its chords, W·cos(δ/2) wide, and the flank must stay off them, while a planar strip is its
//! own width. Each segment of the lower loop takes the distance of the face whose facet runs
//! along it, so a band of strips and cones cuts every strip fully. Where the faces need
//! different distances, the path keeps each segment's own: the regions grown by the nearest,
//! joined with the capsule round each segment that needs more (`chamfer::stretched_sets`). In
//! such a band a cone's steepest facet over-states its clearance (a concave cone's chords tilt
//! across it), so when the whole band is cut a curved face is kept clear exactly instead: the
//! flank at height z is ρ(z) = a + (z − z₀)·tan θ wide, ρ is affine in z, so the points of a
//! planar facet keep the tool centre out of the hull of the discs ρ round its corners, which
//! the hulls of its edges cover together with the region; its segments then need only ρ at the
//! loop. A band of one cone keeps its one distance. A segment the path passes farther from than
//! it needs (beside one that needs more room, or in the valley between two facets of a concave
//! cone, which the round flank cannot fill) is cut short there, an `unreachable` warning with
//! the amount and the place. The checks beside and
//! above the band take the farthest distance. Bands whose cuts lie at one height with one
//! farthest distance (within `picked::FLAT_TOL`) are grown together, as a drawing's regions
//! are.
//!
//! **What stands beside it.** A wall below the loop next to it is not enough: a short wall over
//! a ledge, or the far wall of a groove, stands within the cone's reach. Part material above the
//! tip on the tool's side of the loop, within the tool's widest reach of it
//! (`Picked::material_over`), is an error with its place.
//!
//! **What stands above it (D136).** Above the band's top the tool widens into whatever stands
//! there: the cone up to its flank's top, the body up to the flutes' end, the shank up to the
//! stickout (the holder above it is the verifier's). Between the band's top and the stock top
//! the strip the tool sweeps is checked in slices, at those heights, each with the largest
//! radius in it, so a slice never misses what the tool meets. First the part in every slice
//! (`Picked::material_over`: a counterbore's wall round a hole chamfered at its floor, a step
//! behind the edge, a wall that only the shank reaches), then the in-process material at each
//! slice's foot (`InProcess::regions_at`; the material only shrinks upwards, so the foot's
//! section holds the slice's). Either is an error with its place; the stock still standing asks
//! for a facing (or another cut) down to the band's top first. The foot lies
//! `picked::MATERIAL_MARGIN` above the slice's bottom and the strip keeps that margin off its
//! boundary, as `Picked::material_over` does for the part, so that a facing exactly to the
//! band's top leaves nothing there; the section is read with the material's own tolerance
//! (`material::MIN_TOL`). Without the material in the context the stock stands whole. A
//! lead-in would leave the checked strip and is refused. A band at the stock top has nothing
//! above it to check, and a drawing's chamfer keeps the stock-top rule.

use super::Cone;
use super::Cut;
use super::Stretch;
use super::TaperedEdge;
use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::material;
use crate::picked;
use crate::picked::Band;
use crate::picked::FaceKind;
use crate::picked::MATERIAL_MARGIN;
use crate::picked::Picked;
use crate::picked::ToolSide;
use crate::picked::WallLoop;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::difference;
use pathcraft_geom::m;
use pathcraft_job::Chamfer;
use pathcraft_job::ChamferSide;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// A band's width (mm) the operation's `width` may differ from without a warning, and that the
/// widths of one band's faces may spread over (decided by the owner, 2026-12-20).
pub const WIDTH_TOL: f64 = 0.01;
/// How far (degrees) the tool's half angle may lie from a band's without a warning: the facets
/// of one slope already spread this far (`picked::SLOPE_TOL_DEG`; decided by the owner,
/// 2026-12-20).
pub const ANGLE_TOL_DEG: f64 = picked::SLOPE_TOL_DEG;
/// A band's top lies at the stock top, and its corners on its loops, when they are this close
/// (mm): one height, as for a floor (`picked::FLAT_TOL`).
pub const TOP_TOL: f64 = picked::FLAT_TOL;

/// At most this many corner pairs are measured for the widths of an operation's cones.
pub(super) const MAX_PAIRS: usize = 20_000_000;

/// The cuts of the picked bands, grouped by height (module docs), with the warnings of the
/// values the faces contradict appended to `diagnostics`.
pub(super) fn cuts(
    op: &Chamfer,
    ctx: &Context,
    cone: &Cone,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Cut>, StrategyError> {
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
    let Some(mesh) = ctx.solid.as_deref() else {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            picked.select_pointer().to_owned(),
            "the picked faces need their 3D part's mesh, which was not given",
        ));
    };
    if bands.is_empty() {
        return Err(StrategyError::new(
            code::NOTHING_TO_CUT,
            picked.select_pointer().to_owned(),
            "no chamfer faces among the picked faces",
        ));
    }
    check_sides(op, ctx, &picked, &bands)?;
    let stock_top = ctx.stock.max.z;
    for band in &bands {
        if band.high > stock_top + TOP_TOL {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                picked.at(band.faces.first().copied().unwrap_or(0)),
                format!(
                    "the chamfer of faces {} ends at {:.3}, above the stock top {stock_top}: \
                     the stock does not hold the part there",
                    entries(&picked, &band.faces),
                    band.high
                ),
            ));
        }
    }
    let edges = EdgeMap::of(mesh);
    let theta = m::atan(cone.t).to_degrees();
    let flank = ctx.tool.flute_length.min(cone.h);
    let bvh = Bvh::new(mesh).map_err(|e| {
        StrategyError::new(
            e.code(),
            format!("{}/geometry/part", ctx.op_pointer),
            e.to_string(),
        )
    })?;
    let mut pairs = 0usize;
    let mut out: Vec<Cut> = Vec::new();
    for band in &bands {
        ctx.checkpoint()?;
        check_level(ctx, &picked, mesh, band)?;
        check_wall_below(ctx, &picked, mesh, &edges, band)?;
        let measured = band_width(ctx, &picked, mesh, band, &mut pairs)?;
        let width = measured.width;
        let named = entries(&picked, &band.faces);
        let (low, high) = (band.low, band.high);
        let dz = high - low;
        // Across the axis per unit of height: the band's and the tool's.
        let g = width / dz;
        let t = cone.t;
        let warn = |field: &str, message: String| Diagnostic {
            severity: Severity::Warning,
            code: code::FACES_DIFFER,
            pointer: format!("{}{field}", ctx.op_pointer),
            message,
            at: None,
        };
        // The cut's lower end and how far the tip runs below it.
        let (z_end, under) = if op.width > width + WIDTH_TOL {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/kind/chamfer/width", ctx.op_pointer),
                format!(
                    "the chamfer of faces {named} is {width:.3} mm wide; a width of {} mm, \
                     measured down from its top, would cut {:.3} mm into the wall below it",
                    op.width,
                    op.width - width
                ),
            ));
        } else if op.width < width - WIDTH_TOL {
            diagnostics.push(warn(
                "/kind/chamfer/width",
                format!(
                    "the chamfer of faces {named} is {width:.3} mm wide; the operation cuts \
                     its top {} mm and leaves {:.3} mm of it along its lower edge (the tip runs \
                     at the cut's lower end, where the faces go on below it)",
                    op.width,
                    width - op.width
                ),
            ));
            (high - op.width / g, 0.0)
        } else {
            (low, op.tip_offset)
        };
        let tip = z_end - under;
        let reach = high - tip;
        if !(reach.is_finite() && reach <= flank * (1.0 + 1e-12)) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/kind/chamfer/width", ctx.op_pointer),
                format!(
                    "the chamfer of faces {named} is {dz:.3} mm high; with the tip {under} mm \
                     below the cut it needs {reach:.3} mm of flank, and the flank of tool T{} \
                     ({}) is {flank:.3} mm high",
                    ctx.tool.number, ctx.tool.name
                ),
            ));
        }
        // The least centre distance that keeps the flank off the band and the wall (module
        // docs): at the band's top, and at the cut's lower end or the loop, whichever is
        // higher (the wall's constraint at the loop is the same); against each face's narrowest
        // facet, which a cone's facets are (their chords cut its corners). Each stretch of
        // the lower loop takes its own face's; the checks take the farthest.
        let foot = z_end.max(low);
        let centre_for = |narrowest: f64| {
            let at_top = cone.a + (high - tip) * t - narrowest;
            let at_foot = cone.a + (foot - tip) * t - (foot - low) * (narrowest / dz);
            at_top.max(at_foot)
        };
        let face_centre: BTreeMap<usize, f64> = measured
            .narrowest
            .iter()
            .map(|(&f, &w)| (f, centre_for(w)))
            .collect();
        let farthest = face_centre
            .values()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let centre = if farthest.is_finite() {
            farthest
        } else {
            centre_for(width)
        };
        // A cone's chords are not the slope of its surface: placed by its steepest facet the
        // tool stands off where its true clearance is nearer. When the whole band is cut, each
        // curved face is kept clear exactly instead: the flank at height z is ρ(z) wide, so a
        // planar facet keeps the tool centre out of the hull of the discs ρ(z) round its corners
        // (module docs), and the hulls of its edges cover it with the region. Its stretches
        // then need only the lower loop's own distance, ρ at the loop.
        // Only a band of planar and curved faces together: a band of one cone (a countersink,
        // a pocket's chamfer) keeps its one distance.
        let exact = foot <= low + picked::FLAT_TOL
            && !measured.curved.is_empty()
            && measured.narrowest.len() > measured.curved.len();
        let mut face_centre = face_centre;
        let mut hulls: Vec<TaperedEdge> = Vec::new();
        if exact {
            let rho = |z: f64| cone.a + (z - tip).max(0.0) * t;
            let at_loop = rho(low);
            for (f, tris) in &measured.curved {
                face_centre.insert(*f, at_loop);
                for q in tris {
                    for k in 0..3 {
                        let (Some(&a), Some(&b)) = (q.get(k), q.get((k + 1) % 3)) else {
                            continue;
                        };
                        hulls.push(TaperedEdge {
                            a: Vec2::new(a.x, a.y),
                            ra: rho(a.z),
                            b: Vec2::new(b.x, b.y),
                            rb: rho(b.z),
                        });
                    }
                }
            }
        }
        let mut stretches = stretches(band, &measured, &face_centre, centre);
        if exact && stretches.is_empty() {
            // One distance on the loop, but the curved faces keep their own clearance.
            stretches = band
                .lower
                .segments()
                .map(|s| Stretch {
                    a: s.a,
                    b: s.b,
                    centre: face_centre.values().copied().fold(f64::INFINITY, f64::min),
                })
                .collect();
        }
        check_beside(ctx, &picked, &bvh, band, cone, tip, centre)?;
        check_above(ctx, &picked, &bvh, band, cone, tip, centre)?;
        let alpha = m::atan(g).to_degrees();
        if (theta - alpha).abs() > ANGLE_TOL_DEG {
            let (touches, left) = if theta > alpha {
                (
                    "its top edge, leaving up to",
                    format!(
                        "{:.3} mm along the cut's lower end",
                        (high - foot) * (t - g)
                    ),
                )
            } else {
                (
                    "the cut's lower end, leaving up to",
                    format!("{:.3} mm along its top edge", (high - foot) * (g - t)),
                )
            };
            diagnostics.push(warn(
                "/tool",
                format!(
                    "the half angle of tool T{} ({}) is {theta:.1}°, that of the chamfer of \
                     faces {named} {alpha:.1}°: the flank touches the faces at {touches} {left}",
                    ctx.tool.number, ctx.tool.name
                ),
            ));
        }
        let region = lower_region(&picked, band)?;
        let depth = high - z_end;
        match out.iter_mut().find(|c| {
            (c.depth - depth).abs() <= picked::FLAT_TOL
                && (c.under - under).abs() <= picked::FLAT_TOL
                && (c.centre - centre).abs() <= picked::FLAT_TOL
        }) {
            Some(c) => {
                c.regions.push(region);
                c.upper.push(band.upper.clone());
                c.stretches.extend(stretches);
                c.hulls.extend(hulls);
            }
            None => out.push(Cut {
                regions: vec![region],
                top: high,
                depth,
                under,
                centre,
                meet: false,
                upper: vec![band.upper.clone()],
                upper_width: width,
                stretches,
                hulls,
            }),
        }
    }
    Ok(out)
}

/// The error for part material on the tool's side of the band's lower loop, within the tool's
/// reach of it and above its tip at `tip` (module docs): a ledge below a short wall, the far
/// wall of a groove. `centre` is the tool centre's distance from the loop.
fn check_beside(
    ctx: &Context,
    picked: &Picked,
    bvh: &Bvh,
    band: &Band,
    cone: &Cone,
    tip: f64,
    centre: f64,
) -> Result<(), StrategyError> {
    let allow = ctx.heights.allowance_xy.unwrap_or(0.0).max(0.0);
    let widest = (cone.a + (band.high - tip) * cone.t).min(cone.big_r);
    let reach = centre.max(0.0) + allow + crate::WALL_MARGIN + widest;
    let walls = WallLoop {
        path: band.lower.clone(),
        side: band.side,
        low: band.low,
        high: band.high,
        faces: band.faces.clone(),
    };
    let region = tool_side(picked, &walls, reach)?;
    if let Some(at) = picked.material_over(bvh, &region, tip)? {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            picked.at(band.faces.first().copied().unwrap_or(0)),
            format!(
                "the part stands within the tool's reach beside the chamfer of faces {} near \
                 {at}, above the tip at {tip:.3}: a chamfer bevels an edge with a wall below it \
                 at least as deep as the tip, and the tool would cut what stands there",
                entries(picked, &band.faces)
            ),
        ));
    }
    Ok(())
}

/// The error for the part or the in-process material standing above the band's top within the
/// tool's reach of its path (module docs, D136): the tool's radius at each height above the top,
/// the cone's up to its flank's top, the body's up to the flutes' end and the shank's up to the
/// stickout (the holder above it is the verifier's), checked in slices from the band's top to
/// the stock top, each with its largest radius. `tip` is the tip's height, `centre` the tool
/// centre's distance from the lower loop on the tool's side.
fn check_above(
    ctx: &Context,
    picked: &Picked,
    bvh: &Bvh,
    band: &Band,
    cone: &Cone,
    tip: f64,
    centre: f64,
) -> Result<(), StrategyError> {
    let stock_top = ctx.stock.max.z;
    if band.high >= stock_top - TOP_TOL {
        // At the stock top: nothing stands above it.
        return Ok(());
    }
    let named = entries(picked, &band.faces);
    let at = picked.at(band.faces.first().copied().unwrap_or(0));
    // A lead-in's arc leaves the strip checked here: its room beside the band is not read
    // against what stands above it, so it is refused rather than left unchecked.
    if ctx.wants_leads {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/linking/lead_in", ctx.op_pointer),
            format!(
                "the chamfer of faces {named} lies below the stock top ({:.3} under                  {stock_top}): a lead-in would sweep the tool outside the area checked against                  what stands above it; remove `lead_in`",
                band.high
            ),
        ));
    }
    let axis = crate::fixed_axis(&ctx.tool_axis, &ctx.op_pointer)?;
    let tool = &ctx.tool;
    let flute = tool.flute_length.max(0.0);
    let radius = |z: f64| -> f64 {
        let h = z - tip;
        if h <= flute {
            (cone.a + h.max(0.0) * cone.t).min(cone.big_r)
        } else {
            (tool.shank_d / 2.0).max(0.0)
        }
    };
    let end = stock_top.min(tip + tool.stickout.max(0.0));
    let mut cuts: Vec<f64> = [band.high, tip + cone.h.min(flute), tip + flute, end]
        .into_iter()
        .filter(|z| z.is_finite() && *z >= band.high && *z <= end)
        .collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() <= MATERIAL_MARGIN);
    let off = centre + ctx.heights.allowance_xy.unwrap_or(0.0).max(0.0) + crate::WALL_MARGIN;
    // Each slice's foot, top and strip; the part first in every slice, so that a wall the
    // tool would cut is named before the stock still to be cut away.
    let mut slices: Vec<(f64, f64, f64, Vec<Region>)> = Vec::new();
    for w in cuts.windows(2) {
        ctx.checkpoint()?;
        let (Some(&z0), Some(&z1)) = (w.first(), w.get(1)) else {
            continue;
        };
        let r = radius(z0 + MATERIAL_MARGIN).max(radius(z1));
        slices.push((z0, z1, r, strip(picked, band, off, r)?));
    }
    if slices.is_empty() {
        // Below the stock top there is always something above the band to check.
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "the chamfer of faces {named} lies below the stock top {stock_top}, but the \
                 tool reaches no height above its top {:.3} (stickout {}): what stands above it \
                 cannot be checked",
                band.high, tool.stickout
            ),
        ));
    }
    for (z0, z1, r, strip) in &slices {
        let (z0, z1, r) = (*z0, *z1, *r);
        if let Some(p) = strip
            .iter()
            .map(|reg| picked.material_over(bvh, reg, z0))
            .find_map(|found| found.transpose())
            .transpose()?
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "the part stands above the chamfer of faces {named} near {p}, within the \
                     tool's reach between {z0:.3} and {z1:.3}: the tool, {:.3} mm wide there, \
                     would cut it",
                    2.0 * r
                ),
            ));
        }
    }
    for (z0, _, _, strip) in &slices {
        ctx.checkpoint()?;
        // Just above the slice's foot: a facing exactly to the band's top leaves nothing there.
        let foot = *z0 + MATERIAL_MARGIN;
        let material = match ctx.material.as_deref() {
            Some(ip) => ip.regions_at(axis, foot, material::MIN_TOL)?,
            // Without the material the stock stands whole.
            None => {
                let (lo, hi) = (ctx.stock.min, ctx.stock.max);
                let outer = Polyline::new(
                    [
                        Vec2::new(lo.x, lo.y),
                        Vec2::new(hi.x, lo.y),
                        Vec2::new(hi.x, hi.y),
                        Vec2::new(lo.x, hi.y),
                    ]
                    .into_iter()
                    .map(Vertex::line)
                    .collect(),
                    true,
                )
                .and_then(|o| Region::new(o, Vec::new()))
                .map_err(|e| geom_err(&at, e))?;
                if foot < hi.z { vec![outer] } else { Vec::new() }
            }
        };
        if material.is_empty() {
            continue;
        }
        let shrunk: Vec<Region> = strip
            .iter()
            .map(|r| r.offset(-MATERIAL_MARGIN, OffsetLimits::default()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| geom_err(&at, e))?
            .into_iter()
            .flatten()
            .collect();
        let outside = difference(&shrunk, &material, OffsetLimits::default())
            .map_err(|e| geom_err(&at, e))?;
        let inside =
            difference(&shrunk, &outside, OffsetLimits::default()).map_err(|e| geom_err(&at, e))?;
        if let Some(p) = inside
            .first()
            .and_then(|r| r.outer().vertices().first().map(|v| v.p))
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "the stock stands above the chamfer of faces {named} near {p}, at {:.3} and \
                     up to the stock top {stock_top}, within the tool's reach: cut it down to \
                     the chamfer's top {:.3} first (a facing, a pocket), or chamfer from a stock \
                     whose top is the chamfer's",
                    foot, band.high
                ),
            ));
        }
    }
    Ok(())
}

/// The points within `r` across the axis of the tool's path, `off` from the band's lower loop
/// on the tool's side.
fn strip(picked: &Picked, band: &Band, off: f64, r: f64) -> Result<Vec<Region>, StrategyError> {
    let at = picked.at(band.faces.first().copied().unwrap_or(0));
    let area = band.lower.signed_area().ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            at.clone(),
            format!(
                "the lower edge of the chamfer of faces {} is not closed",
                entries(picked, &band.faces)
            ),
        )
    })?;
    let ccw = if area >= 0.0 {
        band.lower.clone()
    } else {
        band.lower.reversed()
    };
    let loop_region = Region::new(ccw, Vec::new()).map_err(|e| geom_err(&at, e))?;
    // The area the loop bounds moved `d` towards the tool's side.
    let moved = |d: f64| -> Result<Vec<Region>, StrategyError> {
        let by = match band.side {
            ToolSide::Outside => d,
            ToolSide::Inside => -d,
        };
        loop_region
            .offset(by, OffsetLimits::default())
            .map_err(|e| geom_err(&at, e))
    };
    let (far, near) = (moved(off + r)?, moved(off - r)?);
    let out = match band.side {
        ToolSide::Outside => difference(&far, &near, OffsetLimits::default()),
        ToolSide::Inside => difference(&near, &far, OffsetLimits::default()),
    };
    out.map_err(|e| geom_err(&at, e))
}

fn geom_err(at: &str, e: pathcraft_geom::GeomError) -> StrategyError {
    StrategyError::new(
        code::INVALID_VALUE,
        at.to_owned(),
        format!("the area the tool reaches above the chamfer: {e}"),
    )
}

/// The area on the tool's side of wall loop `w` within `reach` of it: the loop's region grown
/// by `reach` with the loop as its hole (outside), or the loop's region with itself shrunk by
/// `reach` as its holes (inside).
fn tool_side(picked: &Picked, w: &WallLoop, reach: f64) -> Result<Region, StrategyError> {
    let at = || picked.at(w.faces.first().copied().unwrap_or(0));
    let geo = |e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            at(),
            format!("the area beside the chamfer's lower edge: {e}"),
        )
    };
    let area = w
        .path
        .signed_area()
        .ok_or_else(|| StrategyError::new(code::INVALID_VALUE, at(), "the loop is not closed"))?;
    let ccw = if area >= 0.0 {
        w.path.clone()
    } else {
        w.path.reversed()
    };
    let inner = Region::new(ccw.clone(), Vec::new()).map_err(geo)?;
    match w.side {
        ToolSide::Outside => {
            let grown = inner.offset(reach, OffsetLimits::default()).map_err(geo)?;
            let outer = grown
                .into_iter()
                .next()
                .map(|r| r.outer().clone())
                .unwrap_or_else(|| ccw.clone());
            Region::new(outer, vec![ccw.reversed()]).map_err(geo)
        }
        ToolSide::Inside => {
            let holes: Vec<Polyline> = inner
                .offset(-reach, OffsetLimits::default())
                .map_err(geo)?
                .into_iter()
                .map(|r| r.outer().reversed())
                .collect();
            Region::new(ccw, holes).map_err(geo)
        }
    }
}

/// The error for a `side` the bands contradict, or for bands of both sides (module docs).
fn check_sides(
    op: &Chamfer,
    ctx: &Context,
    picked: &Picked,
    bands: &[Band],
) -> Result<(), StrategyError> {
    let name = |s: ToolSide| match s {
        ToolSide::Outside => "outside",
        ToolSide::Inside => "inside",
    };
    let at = format!("{}/kind/chamfer/side", ctx.op_pointer);
    let outer = bands.iter().find(|b| b.side == ToolSide::Outside);
    let inner = bands.iter().find(|b| b.side == ToolSide::Inside);
    if let (Some(o), Some(i)) = (outer, inner) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "the picked chamfers lie on both sides of their edges (faces {} outside, faces {} \
                 inside); an operation cuts one side: pick each side's chamfers in an operation \
                 of its own",
                entries(picked, &o.faces),
                entries(picked, &i.faces)
            ),
        ));
    }
    let user = match op.side {
        ChamferSide::Outside => ToolSide::Outside,
        ChamferSide::Inside => ToolSide::Inside,
    };
    if let Some(b) = bands.iter().find(|b| b.side != user) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "the chamfer of faces {} lies {} its edge; the side `{}` would put the tool into \
                 the part",
                entries(picked, &b.faces),
                name(b.side),
                name(user)
            ),
        ));
    }
    Ok(())
}

/// The corners of a band's faces, each once.
fn corners(mesh: &Mesh, picked: &Picked, faces: &[usize]) -> Vec<(usize, Vec3)> {
    let mut seen: BTreeSet<[u64; 3]> = BTreeSet::new();
    let mut out = Vec::new();
    for &i in faces {
        let Some(f) = picked.faces.get(i) else {
            continue;
        };
        for &t in &f.triangles {
            for p in mesh.triangle(t).into_iter().flatten() {
                if seen.insert(key(p)) {
                    out.push((i, p));
                }
            }
        }
    }
    out
}

/// The error for a corner of the band's boundary between its lowest and highest point (module
/// docs): a corner of an edge only one of the band's triangles has. The corners inside the band
/// are not asked: a cone's tessellation puts vertices on its surface between the loops
/// (M2j.11).
fn check_level(
    ctx: &Context,
    picked: &Picked,
    mesh: &Mesh,
    band: &Band,
) -> Result<(), StrategyError> {
    // Each directed edge of the band's triangles, with its face and corner.
    let mut edges: BTreeMap<([u64; 3], [u64; 3]), (usize, Vec3)> = BTreeMap::new();
    for &i in &band.faces {
        let Some(f) = picked.faces.get(i) else {
            continue;
        };
        for &t in &f.triangles {
            ctx.checkpoint()?;
            let Some([a, b, c]) = mesh.triangle(t) else {
                continue;
            };
            for (p, q) in [(a, b), (b, c), (c, a)] {
                edges.insert((key(p), key(q)), (i, p));
            }
        }
    }
    for ((p, q), &(i, at)) in &edges {
        if edges.contains_key(&(*q, *p)) {
            continue;
        }
        if (at.z - band.low).abs() > TOP_TOL && (at.z - band.high).abs() > TOP_TOL {
            let entry = picked.faces.get(i).map_or(0, |f| f.entry);
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                picked.at(i),
                format!(
                    "the chamfer of faces {} is not level: face {entry} has a corner at {:.3} \
                     near {}, between its lower edge at {:.3} and its top at {:.3}; a chamfer \
                     bevels a level edge",
                    entries(picked, &band.faces),
                    at.z,
                    crate::place(Vec2::new(at.x, at.y)),
                    band.low,
                    band.high
                ),
            ));
        }
    }
    Ok(())
}

/// Each directed edge of the mesh, by its corners' positions, with its triangle.
struct EdgeMap(BTreeMap<([u64; 3], [u64; 3]), usize>);

impl EdgeMap {
    fn of(mesh: &Mesh) -> Self {
        let mut map = BTreeMap::new();
        for t in 0..mesh.triangle_count() {
            let Some(p) = mesh.triangle(t) else {
                continue;
            };
            for k in 0..3 {
                let (Some(&a), Some(&b)) = (p.get(k), p.get((k + 1) % 3)) else {
                    continue;
                };
                map.insert((key(a), key(b)), t);
            }
        }
        EdgeMap(map)
    }
}

/// The error for a band whose lower loop has no wall below it somewhere (module docs): the
/// part's face across each of the loop's edges must be parallel to the axis.
fn check_wall_below(
    ctx: &Context,
    picked: &Picked,
    mesh: &Mesh,
    edges: &EdgeMap,
    band: &Band,
) -> Result<(), StrategyError> {
    let mine: BTreeSet<usize> = band
        .faces
        .iter()
        .filter_map(|&i| picked.faces.get(i))
        .flat_map(|f| f.triangles.iter().copied())
        .collect();
    for &i in &band.faces {
        ctx.checkpoint()?;
        let Some(f) = picked.faces.get(i) else {
            continue;
        };
        for &t in &f.triangles {
            let Some(p) = mesh.triangle(t) else {
                continue;
            };
            for k in 0..3 {
                let (Some(&a), Some(&b)) = (p.get(k), p.get((k + 1) % 3)) else {
                    continue;
                };
                let on_loop = |q: Vec3| (q.z - band.low).abs() <= TOP_TOL;
                if !(on_loop(a) && on_loop(b)) || a == b {
                    continue;
                }
                let Some(&other) = edges.0.get(&(key(b), key(a))) else {
                    continue;
                };
                if mine.contains(&other) {
                    continue;
                }
                let Some(q) = mesh.triangle(other) else {
                    continue;
                };
                let n = (q[1] - q[0]).cross(q[2] - q[0]);
                let len = n.length();
                if len > 0.0 && (n.z / len).abs() > picked::WALL_COS {
                    let mid = (a + b) * 0.5;
                    return Err(StrategyError::new(
                        code::INVALID_VALUE,
                        picked.at(i),
                        format!(
                            "the chamfer of faces {} ends at {:.3} near {} on a floor or a \
                             slope, not on a wall: a chamfer bevels an edge with a wall below \
                             it, and the tool's tip would run into what lies there",
                            entries(picked, &band.faces),
                            band.low,
                            crate::place(Vec2::new(mid.x, mid.y))
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The band's width across the axis from its faces' true surfaces (module docs), or an error at
/// its widest face where they are not one width.
fn band_width(
    ctx: &Context,
    picked: &Picked,
    mesh: &Mesh,
    band: &Band,
    pairs: &mut usize,
) -> Result<BandWidth, StrategyError> {
    let mut widths: Vec<(usize, f64)> = Vec::new();
    let dz = band.high - band.low;
    // Each face's narrowest facet: each triangle's plane across the band's height; and the
    // edges of its facets along the lower loop.
    let mut narrowest: BTreeMap<usize, f64> = BTreeMap::new();
    let mut lower_edges: BTreeMap<([u64; 2], [u64; 2]), usize> = BTreeMap::new();
    let mut curved: BTreeMap<usize, Vec<[Vec3; 3]>> = BTreeMap::new();
    for &i in &band.faces {
        ctx.checkpoint()?;
        let Some(f) = picked.faces.get(i) else {
            continue;
        };
        let pts: Vec<Vec3> = corners(mesh, picked, &[i])
            .into_iter()
            .map(|c| c.1)
            .collect();
        let len = f.normal.length();
        let n = if len > 0.0 {
            f.normal * (1.0 / len)
        } else {
            continue;
        };
        let origin = pts.first().copied().unwrap_or(Vec3::ZERO);
        let planar = pts
            .iter()
            .all(|&p| (p - origin).dot(n).abs() <= picked::FLAT_TOL);
        let w = if planar {
            let across = (1.0 - n.z * n.z).max(0.0).sqrt();
            (across > 0.0 && n.z > 0.0).then(|| (f.high - f.low) * n.z / across)
        } else {
            let lower: Vec<Vec2> = pts
                .iter()
                .filter(|p| (p.z - f.low).abs() <= TOP_TOL)
                .map(|p| Vec2::new(p.x, p.y))
                .collect();
            let upper: Vec<Vec2> = pts
                .iter()
                .filter(|p| (p.z - f.high).abs() <= TOP_TOL)
                .map(|p| Vec2::new(p.x, p.y))
                .collect();
            *pairs = pairs.saturating_add(lower.len().saturating_mul(upper.len()));
            if *pairs > MAX_PAIRS {
                return Err(StrategyError::new(
                    code::TOO_LARGE,
                    picked.at(i),
                    format!(
                        "the chamfer's cones have too many corners to measure (more than \
                         {MAX_PAIRS} pairs)"
                    ),
                ));
            }
            lower
                .iter()
                .flat_map(|&l| upper.iter().map(move |&u| (u - l).length()))
                .fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d))))
        };
        if let Some(w) = w.filter(|w| w.is_finite() && *w > 0.0) {
            widths.push((i, w));
        }
        for &t in &f.triangles {
            let Some(q) = mesh.triangle(t) else {
                continue;
            };
            if !planar {
                curved.entry(i).or_default().push(q);
            }
            let n = (q[1] - q[0]).cross(q[2] - q[0]);
            let len = n.length();
            if len <= 0.0 || n.z <= 0.0 {
                continue;
            }
            let nz = n.z / len;
            let across = (1.0 - nz * nz).max(0.0).sqrt();
            if across > 0.0 {
                let w = narrowest.entry(i).or_insert(f64::INFINITY);
                *w = w.min(dz * nz / across);
            }
            for k in 0..3 {
                let (Some(&a), Some(&b)) = (q.get(k), q.get((k + 1) % 3)) else {
                    continue;
                };
                if (a.z - band.low).abs() <= TOP_TOL && (b.z - band.low).abs() <= TOP_TOL {
                    lower_edges.insert(edge_key(a, b), i);
                }
            }
        }
    }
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
    let width = widths.iter().map(|w| w.1).sum::<f64>() / widths.len() as f64;
    for w in narrowest.values_mut() {
        *w = w.min(width);
    }
    Ok(BandWidth {
        width,
        narrowest,
        lower_edges,
        curved,
    })
}

/// A band's width (its faces' mean), each face's narrowest facet across the band's height, and
/// which face each facet edge along the lower loop belongs to ([`edge_key`]).
struct BandWidth {
    width: f64,
    narrowest: BTreeMap<usize, f64>,
    lower_edges: BTreeMap<([u64; 2], [u64; 2]), usize>,
    /// The triangles of each face that is not one plane (a cone), for its exact clearance.
    curved: BTreeMap<usize, Vec<[Vec3; 3]>>,
}

/// An edge across the axis as a key, its ends in order: the same for either direction.
fn edge_key(a: Vec3, b: Vec3) -> ([u64; 2], [u64; 2]) {
    let k = |p: Vec3| [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits()];
    let (ka, kb) = (k(a), k(b));
    if ka <= kb { (ka, kb) } else { (kb, ka) }
}

/// The lower loop's segments, each with the centre distance of the face its facet belongs to
/// (`centre` where no face's facet runs along it, the farthest of the band): empty when every
/// face takes the same, so that the cut is a plain offset.
fn stretches(
    band: &Band,
    measured: &BandWidth,
    face_centre: &BTreeMap<usize, f64>,
    centre: f64,
) -> Vec<Stretch> {
    let nearest = face_centre.values().copied().fold(centre, f64::min);
    if centre - nearest <= picked::FLAT_TOL {
        return Vec::new();
    }
    band.lower
        .segments()
        .map(|s| {
            let c = measured
                .lower_edges
                .get(&edge_key(
                    Vec3::new(s.a.x, s.a.y, 0.0),
                    Vec3::new(s.b.x, s.b.y, 0.0),
                ))
                .and_then(|f| face_centre.get(f))
                .copied()
                .unwrap_or(centre);
            Stretch {
                a: s.a,
                b: s.b,
                centre: c,
            }
        })
        .collect()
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

/// A position as a key: its coordinates' bits (vertices are joined by position, as `picked`
/// joins them).
fn key(p: Vec3) -> [u64; 3] {
    // Adding 0 turns -0 into 0.
    [
        (p.x + 0.0).to_bits(),
        (p.y + 0.0).to_bits(),
        (p.z + 0.0).to_bits(),
    ]
}

/// The entries of the faces `of` (indices into `picked.faces`), as a message lists them.
fn entries(picked: &Picked, of: &[usize]) -> String {
    let list: Vec<String> = of
        .iter()
        .filter_map(|&i| picked.faces.get(i).map(|f| f.entry.to_string()))
        .collect();
    list.join(", ")
}
