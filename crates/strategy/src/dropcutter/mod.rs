//! Drop-cutter raster finishing: parallel passes across a boundary, each pass the tool tip
//! riding on the cutter-location surface of the part.
//!
//! Source: CL-based ("inverse tool offset") tool-path generation for sculptured surfaces as
//! described in B. K. Choi, R. B. Jerard, "Sculptured Surface Machining: Theory and
//! Applications", Kluwer 1998: the passes are lines in the plane (direction-parallel, "raster"
//! machining), the cutter-location height along them comes from the drop-cutter of
//! `pathcraft_mesh` (M3.6), and the step along a pass is bounded by the chordal deviation, a step
//! of `√(8·ρ·e)` on a path of curvature radius ρ for a chord error e (the same book's
//! step-length and path-interval calculation). The passes are clipped to the boundary by the
//! even-odd crossing rule of scan-line polygon filling (J. D. Foley, A. van Dam, S. K. Feiner,
//! J. F. Hughes, "Computer Graphics: Principles and Practice", 2nd ed., Addison-Wesley 1990,
//! §3.6). The chord bound on a concave function and the upper bound by a widened cutter are
//! elementary (S. Boyd, L. Vandenberghe, "Convex Optimization", 2004, §3.1; the profile is
//! nondecreasing), the allowance as a grown cutter is the Minkowski-sum identity of
//! mathematical morphology (J. Serra, "Image Analysis and Mathematical Morphology", Academic
//! Press 1982, ch. II).
//!
//! **Passes.** Lines at `angle` from +X, spread evenly across the boundary at most `stepover`
//! apart, the first and last on its extremes; the tool centre stays inside the boundary: by
//! default the stock's top outline grown by the cutter's radius (rounded corners), so that the
//! cutter reaches every point of the stock top whatever the slope there (on a slope it touches
//! the part uphill of its centre), or regions in the workpiece XY. `zigzag` alternates the
//! direction and joins each pass to the next along the boundary where that move stays inside it
//! and on the part; `one_way` cuts every pass in the same direction. Linking adds the rapids
//! between chains and orders nothing (`reorder` off).
//!
//! **Samples and the moves between them.** Each pass is sampled at most `2·√(2·R·e − e²)`
//! apart, with e = [`surface::CHORD_TOL`]: a part feature the cutter reaches at neither of two
//! neighbouring samples lies at least `√(R² − (s/2)²) ≥ R − e` from the move between them, so
//! it enters the cutter's side by at most e. A rounded cutter's samples also lie at most
//! `√(8·r·e)` apart (`r` its corner radius, the sharpest convex curvature of its
//! cutter-location surface: the chord of that circle with sag e); never more than 0.5 mm.
//! Between two samples A and B the straight move must stay on or above the cutter-location
//! surface (the lowest tip height at which the cutter does not enter the part). Two tests decide
//! it:
//!
//! * the bound: the drop height of the cutter widened by half the move (its profile moved out
//!   by h, `profile(max(0, ρ − h))`) at the mid-point is at least the tip height anywhere on the
//!   move, because every part point is at most h nearer to any point of the move than to the
//!   mid-point and the profile does not decrease. If it lies within e of the lower end the move
//!   is safe (a flat floor, the stock edge);
//! * the mid-point and the quarter points: the tip height there lies within e/2 of the move,
//!   above or below it (far below is a valley, or a jump where the cutter's rim reaches a wall
//!   between the point and an end, which only splitting finds). Where the
//!   surface is concave along the move (a ball riding over a dome: each part point's
//!   `z − profile(ρ)` is concave, and so is the surface between the kinks where the touching
//!   point changes), the deviation `g` of the surface from the chord is concave and zero at the
//!   ends, so its maximum is at most `2·g(mid)`: within e everywhere. At a kink where the
//!   touching point changes the surface bends down (a maximum of two functions), which only
//!   moves it further below the chord; the quarter points catch a bulge beside such a kink
//!   that the mid-point alone misses.
//!
//! Otherwise the move is split at its mid-point (at the surface's height there) and both halves
//! are tested again, down to [`surface::MIN_STEP`]. A move that short which still fails (the
//! cutter's rim reaching a vertical wall) is replaced by a lift over the bound: up at A, level
//! across at the bound, down at B. Points within 1e-6 mm of the straight move through their
//! neighbours are merged into it.
//!
//! **Allowance** (`allowance_xy`, `allowance_z`). The cutter is grown by `allowance_xy` in every
//! direction (its Minkowski sum with a ball of that radius: a ball stays a ball, a bull-nose
//! keeps its flat and grows its corner, a flat end mill becomes a bull-nose with that corner),
//! and the tip rides `allowance_z` above the grown cutter's lowest point. The grown cutter
//! touching the part is the cutter at distance `allowance_xy` from it, so with equal allowances
//! the tool keeps exactly that distance from the part in every direction (a true offset
//! surface, which raising the drop height alone does not give: it leaves only `a·cos θ` on a
//! slope of θ and nothing on a wall). With different ones the tip moves along the axis by their
//! difference, which changes every distance by at most that much: the tool keeps at least the
//! smaller allowance everywhere, exactly `allowance_z` above a flat floor and exactly
//! `allowance_xy` beside a vertical wall.
//!
//! **Shank and holder** ([`body`]). The tool above its flutes is dropped too: the shank as a
//! flat end mill of `shank_d` whose bottom lies `flute_length` above the tip, each holder section
//! as flat discs from `z0` up (a widening frustum as a staircase outside it), each grown by
//! `allowance_xy` like the cutter. Each piece clears what stands there before the operation as
//! well as the part: the bare stock box when no earlier operation of the setup cut it, else a
//! bound per cell of the in-process material (its bounded heightfield on cells of about a
//! sixteenth of the narrowest piece's radius). It stays [`surface::BODY_CLEARANCE`] above
//! touching either, along the axis: more than the chord tolerance a move may dip between
//! samples. The surface is the highest of the cutter's height and the pieces' heights less
//! their offsets, and the upper bound over a move the highest of their widened drops (also
//! where the widened cutter reaches no part), so the argument above holds for the whole tool
//! (each piece is a flat end mill; the samples also lie close enough for the narrowest piece).
//! A piece that can reach neither the part's nor the material's highest point from the bottom
//! height is left out (the material is not built at all when the stock's top is out of every
//! piece's reach), and grids of the highest point per cell skip the others where what stands
//! within their reach stays below them. Where a
//! piece holds the tip more than [`surface::CHORD_TOL`] above the cutter's own height, the
//! flutes leave the surface uncut: a warning (`shank_lift`, `holder_lift`) gives the first
//! location, the count and the largest lift.
//!
//! **Contact.** Where the cutter has no part within its radius (the boundary reaches beyond the
//! part) there is no surface to ride on: the pass ends at the last point with contact (found by
//! bisection) and starts again at the next, and the strategy reports the stretches it leaves
//! (`off_part`). Below `heights.bottom` (default: the stock bottom) the tip rides on the bottom
//! instead, which an info reports (`held_at_bottom`).
//!
//! **Entries and exits.** Each chain starts on the surface. Its material top is the stock top (a
//! finishing operation cannot know what earlier operations left), so linking's rapid descent
//! stops 1 mm above it and the tool plunges onto the start, a vertical move above a valid tip
//! height. Each chain ends with a feed move straight up to the stock top: a rapid retract from
//! the surface would sweep the cutter's cylinder (as the oracle judges rapids) through the
//! material its own profile leaves around it and through passes not cut yet. Chains carry no
//! waste side and no lead room: a lead or a helix needs room the strategy has not measured on a
//! 3D surface, and linking refuses it, as it refuses a ramp along a chain that rises above its
//! start within the ramp's reach.
//!
//! **Keep-down links** (`retract: keep_down`): between two chains whose ends lie within the
//! keep-down budget the strategy offers a link along this surface, without the slope range
//! ([`links`]): a pass that crosses a band of the other slope range stays down across it. With
//! a slope range, the runs are cut nearest first (`near_first`): each run is followed by the
//! run that starts nearest its end within the keep-down budget, so that the links join runs of
//! neighbouring passes on one side of a band instead of crossing it. A link keeps to the picked
//! faces as the passes do.
//!
//! **Slope range** (`slope`, D53, D160): only the cutter locations whose contact with the part
//! lies on a facet in the range are kept ([`crate::slope`]).
//!
//! **Picked faces** (`select: faces`, M2m.5): only the cutter locations whose contact with the
//! part lies on a picked face are kept, and a picked face no pass reaches is a warning
//! ([`faces`]).
//! The straight way between the two cuts in the plane stays inside the boundary, as a zigzag
//! join's does. Rest finishing offers none.
//!
//! **Rest finishing** (`rest`): only the cutter locations where the earlier operations of the
//! setup left material above the cutter are kept, each run its own chain, entered and left
//! over the in-process heightfield's bound instead of the stock top (`leftover`,
//! [`crate::rest3d`]).

pub mod body;
pub mod faces;
mod leftover;
pub(crate) mod links;
pub mod surface;

#[cfg(test)]
mod tests;

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::contact::ContactMask;
use crate::fixed_axis;
use crate::rest3d::Rest;
use crate::slope::SlopeRange;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::FacingPattern;
use pathcraft_job::Selection;
use pathcraft_job::Slope;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropError;
use pathcraft_mesh::Mesh;
use surface::Surface;
use surface::SurfaceError;
use surface::Traced;

/// A drop-cutter along `axis` for a caller that drops above (x, y) and reads the tip's z: +Z
/// only. The drop-cutter takes any axis (M7.9), so such a caller refuses every other axis
/// here with `unsupported_axis_mode` instead of reading heights along the wrong one (rule 7).
pub(crate) fn drop_along_z<'a>(
    bvh: &'a Bvh,
    cutter: &pathcraft_tool::Cutter,
    axis: pathcraft_geom::UnitVec3,
) -> Result<pathcraft_mesh::DropCutter<'a>, DropError> {
    if axis != pathcraft_geom::UnitVec3::Z {
        return Err(DropError::UnsupportedAxis { axis: axis.get() });
    }
    pathcraft_mesh::DropCutter::new(bvh, cutter, axis)
}

/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_PASSES: usize = 100_000;
/// The most drop-cutter queries one operation may make.
pub const MAX_DROPS: usize = 20_000_000;
/// Points of a region boundary, once its arcs are chords.
const MAX_BOUNDARY_POINTS: usize = 1_000_000;
/// Arcs of a region boundary become chords within this (mm).
const BOUNDARY_TOL: f64 = 0.001;
/// The outermost passes lie this far (mm) inside the boundary's extremes, so that a pass along
/// an edge of the boundary meets its other edges.
const EDGE_NUDGE: f64 = 1e-6;
/// Chords per quarter circle of the default boundary's corners.
const CORNER_CHORDS: usize = 16;
/// A point this close (mm) to the boundary counts as inside it.
pub(crate) const ON_EDGE: f64 = 1e-6;
/// The largest sample spacing (mm) along a pass.
const MAX_SPACING: f64 = 0.5;

/// Where the tool centre may go.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Boundary {
    /// The stock's outline seen along the tool axis, grown by the cutter's radius (and the
    /// radial allowance), with rounded corners.
    #[default]
    Stock,
    /// The union of these regions in the workpiece frame's XY plane.
    Regions(Vec<Region>),
}

/// The parameters of a drop-cutter raster finishing operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Raster {
    /// Distance between passes (mm), above 0 and at most the effective diameter.
    pub stepover: f64,
    /// Pass direction in degrees from +X, counter-clockwise seen from +Z.
    pub angle: f64,
    pub pattern: FacingPattern,
    pub boundary: Boundary,
    /// Cut only where the cutter's contact lies on a facet with its slope in this range (D53,
    /// D160, [`crate::slope`]); `None`: everywhere in the boundary.
    pub slope: Option<Slope>,
    /// Keep only where the earlier operations of the setup left material (`leftover`).
    pub rest: bool,
}

impl Raster {
    /// The parameters of a job's `dropcutter` operation (the boundary is the stock's).
    pub fn of(d: &pathcraft_job::Dropcutter) -> Raster {
        Raster {
            stepover: d.stepover,
            angle: d.angle,
            pattern: d.pattern,
            boundary: Boundary::Stock,
            slope: d.slope,
            rest: d.rest,
        }
    }
}

/// The off-part pointer for messages.
fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

/// Plans raster finishing of `part` (a mesh in the workpiece frame, like `Context::planar`)
/// with the tool of `ctx`: the module note has the rules.
///
/// Heights: `bottom` (default: the stock bottom; not below it, below the stock top), the lowest
/// the tip goes; `allowance_xy` and `allowance_z` (default 0). `top` and `step_down` do not
/// apply to a finishing pass and are errors.
pub fn plan(r: &Raster, ctx: &Context, part: &Mesh) -> Result<Plan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = fixed_axis(&ctx.tool_axis, op)?;
    let err =
        |code, field: &str, msg: String| Err(StrategyError::new(code, format!("{op}{field}"), msg));
    let tool = &ctx.tool;
    let cutter = tool.effective_cutter();
    let d = tool.effective_diameter();
    // The drop-cutter models cones (M5.14), but no package has tested a raster with one: the
    // job refuses them for this kind (`pathcraft_job::cutter_problem`), and so does this plan.
    if cutter.included_angle().is_some() {
        return err(
            code::UNSUPPORTED,
            "/tool",
            format!(
                "raster finishing takes flat, ball and bull-nose end mills; tool T{} ({}) is a \
                 {}, which raster finishing does not take yet",
                tool.number,
                tool.name,
                cutter.kind_name()
            ),
        );
    }

    if !(r.stepover.is_finite() && r.stepover > 0.0 && r.stepover <= d) {
        return err(
            code::INVALID_VALUE,
            "/kind/dropcutter/stepover",
            format!(
                "{} mm is not above 0 and at most the tool diameter {d} mm (wider passes leave \
                 strips the cutter never touches)",
                r.stepover
            ),
        );
    }
    if !r.angle.is_finite() {
        return err(
            code::INVALID_VALUE,
            "/kind/dropcutter/angle",
            format!("{} is not a finite angle", r.angle),
        );
    }
    let h = ctx.heights;
    for (v, field) in [(h.top, "top"), (h.step_down, "step_down")] {
        if v.is_some() {
            return err(
                code::INVALID_VALUE,
                &format!("/heights/{field}"),
                format!(
                    "a finishing pass follows the part in one level; `{field}` does not apply \
                     to it"
                ),
            );
        }
    }
    let allowance = |v: Option<f64>, field: &str| -> Result<f64, StrategyError> {
        let a = v.unwrap_or(0.0);
        if a.is_finite() && (0.0..=MAX_ALLOWANCE).contains(&a) {
            Ok(a)
        } else {
            Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/heights/{field}"),
                format!("{a} is not a finite allowance from 0 to {MAX_ALLOWANCE} mm"),
            ))
        }
    };
    let a_xy = allowance(h.allowance_xy, "allowance_xy")?;
    let a_z = allowance(h.allowance_z, "allowance_z")?;
    let stock = ctx.stock;
    let bottom = h.bottom.unwrap_or(stock.min.z);
    if !(bottom.is_finite() && bottom >= stock.min.z) {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!("{bottom} is below the stock bottom {}", stock.min.z),
        );
    }
    if bottom >= stock.max.z {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!(
                "{bottom} is not below the stock top {}: there is nothing to cut",
                stock.max.z
            ),
        );
    }
    // A `faces` selection keeps the cutter locations whose contact lies on a picked face
    // (M2m.5, `faces`); the other kinds name what a raster does not read.
    let select_at = format!("{op}/geometry/select/faces");
    let picked = match &ctx.select {
        Selection::All => None,
        Selection::Faces(entries) => Some(faces::Picked::new(
            part,
            ctx.faces.as_ref(),
            entries,
            &select_at,
        )?),
        Selection::Edges(_) | Selection::Curves(_) | Selection::Regions(_) => {
            let kind = match &ctx.select {
                Selection::Edges(_) => "edges",
                Selection::Curves(_) => "curves",
                _ => "regions",
            };
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op}/geometry/select/{kind}"),
                "drop-cutter finishing follows the whole part (`all`) or its picked faces \
                 (`faces`); selecting other parts of it is not implemented (a boundary limits \
                 where it cuts)",
            ));
        }
    };
    let rest = if r.rest {
        Some(Rest::prepare(ctx, axis, "/kind/dropcutter/rest")?)
    } else {
        None
    };

    let geo_at = format!("{op}/geometry/part");
    let bvh =
        Bvh::new(part).map_err(|e| StrategyError::new(e.code(), geo_at.clone(), e.to_string()))?;
    let drop_err = |e: SurfaceError| match e {
        SurfaceError::Drop(e @ DropError::BadPoint { .. }) => StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/kind/dropcutter/boundary"),
            e.to_string(),
        ),
        SurfaceError::Drop(e) => StrategyError::new(e.code(), format!("{op}/tool"), e.to_string()),
        SurfaceError::Budget { limit } => StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/kind/dropcutter/stepover"),
            format!(
                "the passes need more than {limit} cutter locations; use a larger stepover or a \
                 smaller boundary"
            ),
        ),
    };
    // A cutter the allowance cannot grow is refused before anything else is prepared.
    surface::grow(cutter, a_xy).ok_or_else(|| {
        drop_err(SurfaceError::Drop(DropError::UnsupportedCutter {
            kind: cutter.kind_name(),
        }))
    })?;
    // A slope range keeps the locations whose contact lies on a facet in it (D160).
    let region = match &r.slope {
        Some(s) => {
            let range = SlopeRange::new(part, s, &format!("{op}/kind/dropcutter/slope"))?;
            Some(ContactMask::new(part, range.labels()))
        }
        None => None,
    };
    ctx.checkpoint()?;
    let pieces = body::pieces(tool)
        .map_err(|msg| StrategyError::new(code::TOO_LARGE, format!("{op}/tool/holder"), msg))?;
    let grid = body::HeightGrid::new(part);
    // The material before the operation, when it could reach a piece from the bottom height.
    let lowest = pieces
        .iter()
        .map(|p| p.offset)
        .fold(f64::INFINITY, f64::min);
    let narrowest = pieces
        .iter()
        .map(|p| p.cutter.diameter() / 2.0)
        .fold(f64::INFINITY, f64::min);
    let material = if stock.max.z + surface::BODY_CLEARANCE > bottom + lowest {
        Some(body::material(ctx, axis, narrowest)?)
    } else {
        None
    };
    let mut surf = Surface::new(&bvh, cutter, a_xy, a_z, bottom, MAX_DROPS)
        .and_then(|s| s.with_body(&pieces, a_xy, &grid, material.as_ref()))
        .map_err(drop_err)?;
    surf.contact = region.as_ref();
    surf.faces = picked.as_ref().map(|p| &p.mask);
    // A contact on the range's border is kept over air alone (D166): the material before the
    // operation, which the pieces' clearance may already have built.
    let border = match (&region, &material) {
        (None, _) => None,
        (Some(_), Some(m)) => Some(m.clone()),
        (Some(_), None) => Some(body::material(ctx, axis, surf.grown().diameter() / 2.0)?),
    };
    surf.border = border.as_ref();
    let spacing = sample_spacing(surf.grown(), surf.smallest_radius());
    let rings = boundary_rings(&r.boundary, ctx, surf.grown().diameter() / 2.0).map_err(|msg| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/kind/dropcutter/boundary"),
            msg,
        )
    })?;
    let (sn, cs) = m::sin_cos_deg(r.angle);
    let u = Vec2::new(cs, sn);
    let v = Vec2::new(-sn, cs);
    let passes = passes(&rings, u, v, r.stepover).map_err(|msg| {
        StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/kind/dropcutter/stepover"),
            msg,
        )
    })?;

    let zigzag = r.pattern == FacingPattern::Zigzag;
    // The intervals to trace, in the order they are cut: (interval within its pass, intervals of
    // the pass, from, to).
    let mut lines: Vec<(usize, usize, Vec2, Vec2)> = Vec::new();
    let mut forward = true;
    for intervals in passes.iter().filter(|p| !p.is_empty()) {
        let mut ordered: Vec<(Vec2, Vec2)> = intervals.clone();
        if !forward {
            ordered.reverse();
            for iv in &mut ordered {
                *iv = (iv.1, iv.0);
            }
        }
        let count = ordered.len();
        for (k, &(p, q)) in ordered.iter().enumerate() {
            lines.push((k, count, p, q));
        }
        if zigzag {
            forward = !forward;
        }
    }
    // Each interval traced on its own (on several cores, `crate::par`), with a budget of its
    // own; the shared budget, the floored count and the joins between passes are then taken in
    // order below, so the result is the sequential one. An interval whose own trace failed, or
    // that would overrun what the intervals before it left of the shared budget, is traced again
    // in order with that budget, which gives exactly the sequential error.
    let traced = crate::par::map_until(
        &lines,
        |&(_, _, p, q)| -> Result<Option<surface::Fork>, StrategyError> {
            ctx.checkpoint()?;
            Ok(surf.fork().trace_alone(p, q, spacing))
        },
        |r| !matches!(r, Ok(Some(_))),
    );

    let mut chains: Vec<Vec<Vec3>> = Vec::new();
    // The chain being built, and whether it may continue with the next pass (it ended at the end
    // of the last interval of its pass).
    let mut open: Option<Vec<Vec3>> = None;
    let mut joinable = false;
    let mut gaps: Vec<(Vec2, Vec2)> = Vec::new();
    for (&(k, count, p, q), done) in lines.iter().zip(traced) {
        let t: Traced = match done {
            Some(Err(e)) => return Err(e),
            Some(Ok(Some(f))) if surf.absorb(p, q, spacing, &f) => f.traced,
            Some(Ok(_)) => surf.trace(p, q, spacing).map_err(drop_err)?,
            None => {
                ctx.checkpoint()?;
                surf.trace(p, q, spacing).map_err(drop_err)?
            }
        };
        gaps.extend(t.gaps.iter().copied());
        let n_runs = t.runs.len();
        for (j, run) in t.runs.into_iter().enumerate() {
            let first_here = k == 0 && j == 0 && t.from_start;
            let mut joined = false;
            if zigzag
                && first_here
                && joinable
                && let Some(chain) = open.as_mut()
                && let (Some(&end), Some(&start)) = (chain.last(), run.first())
                && inside(&rings, end.xy(), start.xy())
            {
                let c = surf
                    .trace(end.xy(), start.xy(), spacing)
                    .map_err(drop_err)?;
                if c.from_start
                    && c.to_end
                    && c.runs.len() == 1
                    && let Some(link) = c.runs.into_iter().next()
                {
                    // The link's ends are the chain's end and the run's start.
                    let inner = link.get(1..link.len().saturating_sub(1)).unwrap_or(&[]);
                    chain.extend_from_slice(inner);
                    chain.extend(run.iter().copied());
                    joined = true;
                }
            }
            if !joined {
                if let Some(done) = open.take() {
                    chains.push(done);
                }
                open = Some(run);
            }
            joinable = k + 1 == count && j + 1 == n_runs && t.to_end;
        }
        if n_runs == 0 {
            joinable = false;
        }
    }
    if let Some(done) = open.take() {
        chains.push(done);
    }

    let mut diagnostics = Vec::new();
    // Stretches at most two bisection steps long are the edge of the contact at a pass's end.
    gaps.retain(|(a, b)| (*b - *a).length() > 2.0 * surface::MIN_STEP);
    if !gaps.is_empty() {
        let total: f64 = gaps.iter().map(|(a, b)| (*b - *a).length()).sum();
        let (a, b) = gaps.first().copied().unwrap_or((Vec2::ZERO, Vec2::ZERO));
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: OFF_PART,
            pointer: format!("{op}/kind/dropcutter/boundary"),
            message: format!(
                "the cutter has no part within its radius along {} stretches of the passes ({} mm \
                 in all), the first from ({}, {}) to ({}, {}): they are not cut",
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
    for (lift, code, what, why) in [
        (
            surf.shank_lift,
            SHANK_LIFT,
            "the shank",
            "is wider than the space beside the cutter or the part is deeper there than the flute \
             length",
        ),
        (
            surf.holder_lift,
            HOLDER_LIFT,
            "the holder",
            "would reach the part: the part rises more than the stickout above the tip there",
        ),
    ] {
        if let Some(l) = lift {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code,
                pointer: format!("{op}/tool"),
                message: format!(
                    "{what} holds the tool up to {} mm above where the cutter would touch the \
                     part ({} cutter locations, the first at ({}, {})): it {why}, and the \
                     flutes leave the part's surface uncut there",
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
            code: HELD_AT_BOTTOM,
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
    // The picked faces no pass reaches, each said with why; none reached is nothing to cut.
    if let Some(p) = &picked {
        let (bmin, bmax) = rings_box(&rings);
        let reach = faces::Reach {
            bottom,
            boundary: (bmin, bmax),
            radius: surf.grown().diameter() / 2.0,
            slope: r.slope.as_ref(),
            at: &select_at,
        };
        if faces::unreached(p, &surf.reached, &reach, &mut diagnostics) || chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry/select/faces",
                "the cutter touches no picked face from inside the boundary".to_owned(),
            );
        }
    }
    if chains.is_empty() {
        return match &r.slope {
            Some(s) => {
                let (lo, hi) = s.range();
                err(
                    code::NOTHING_TO_CUT,
                    "/kind/dropcutter/slope",
                    format!(
                        "the cutter touches the part nowhere inside the boundary where its \
                         slope lies from {lo}° to {hi}°"
                    ),
                )
            }
            None => err(
                code::NOTHING_TO_CUT,
                "/kind/dropcutter/boundary",
                "the cutter touches the part nowhere inside the boundary".to_owned(),
            ),
        };
    }
    if let Some(rest) = &rest {
        let radius = d / 2.0;
        let mut budget = leftover::MAX_SAMPLES;
        let mut runs: Vec<Vec<Vec3>> = Vec::new();
        for c in &chains {
            ctx.checkpoint()?;
            let split = leftover::split(c, rest, tool, &mut budget).ok_or_else(|| {
                StrategyError::new(
                    code::TOO_LARGE,
                    format!("{op}/kind/dropcutter/rest"),
                    format!(
                        "rest finishing would sample the passes at more than {} locations; use \
                         a larger stepover",
                        leftover::MAX_SAMPLES
                    ),
                )
            })?;
            runs.extend(split);
        }
        ctx.checkpoint()?;
        let chains = leftover::chains(runs, rest, radius);
        if chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/kind/dropcutter/rest",
                format!(
                    "the earlier operations left no material more than {} mm above this \
                     cutter's passes",
                    crate::rest3d::HEIGHT_MARGIN
                ),
            );
        }
        return Ok(Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: false,
                links: Vec::new(),
            },
            diagnostics,
        });
    }
    let top = stock.max.z;
    // A slope range cuts the passes into runs on either side of the other range's bands: with
    // keep-down links, each run is followed by the nearest run that starts within the keep-down
    // budget of its end, where there is one (`near_first`), so that the links join neighbouring
    // runs of the next passes instead of crossing the band.
    let chains = if ctx.keep_down && r.slope.is_some() {
        near_first(chains, crate::keep_down_budget(d))
    } else {
        chains
    };
    let chains: Vec<Chain> = chains
        .into_iter()
        .map(|mut points| {
            // Off the surface by a feed move straight up to the stock top: the cutter's own
            // profile leaves material around it above its tip (and the next passes are still
            // uncut), which a rapid retract would sweep through.
            if let Some(&last) = points.last()
                && last.z < top
            {
                points.push(Vec3::new(last.x, last.y, top));
            }
            points
        })
        .enumerate()
        .map(|(group, points)| Chain {
            enters_material: points.first().is_some_and(|p| p.z < top),
            points,
            bends: vec![],
            material_top: top,
            dwell: None,
            group,
            entry_room: 0.0,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        })
        .collect();
    let links = if ctx.keep_down {
        ctx.checkpoint()?;
        // The straight way between two cuts stays inside the boundary, as a zigzag join does.
        let offered = links::offer(
            &chains,
            &mut surf,
            spacing,
            crate::keep_down_budget(d),
            &|a, b| inside(&rings, a, b),
        )
        .map_err(drop_err)?;
        if offered.exhausted {
            diagnostics.push(links::exhausted_note(op));
        }
        diagnostics.extend(links::withheld_note(op, &offered.withheld, &offered.links));
        offered.links
    } else {
        Vec::new()
    };
    Ok(Plan {
        toolpath: Toolpath {
            axis,
            chains,
            reorder: false,
            links,
        },
        diagnostics,
    })
}

/// The sample spacing along a pass for `cutter` (grown by the allowance): at most
/// `2·√(2·R·e − e²)`, so that a part feature the cutter reaches at neither of two neighbouring
/// samples lies at least `R − e` from the move between them (it enters the cutter's side by at
/// most e); for a rounded cutter also at most `√(8·r·e)`, the chord of its corner circle with
/// sag e; at most [`MAX_SPACING`].
pub(crate) fn sample_spacing(cutter: pathcraft_tool::Cutter, smallest_r: f64) -> f64 {
    let e = surface::CHORD_TOL;
    let big_r = (cutter.diameter() / 2.0).min(smallest_r);
    // A cone kind's straight flank needs no finer spacing than its radius's (the raster takes
    // end mills only; a projected engraving may drop a cone, M5.14).
    let r = cutter.corner_radius().unwrap_or(0.0);
    let mut s = 2.0 * (2.0 * big_r * e - e * e).max(0.0).sqrt();
    if r > 0.0 {
        s = s.min((8.0 * r * e).sqrt());
    }
    s.clamp(surface::MIN_STEP, MAX_SPACING)
}

/// The largest allowance (mm); more is a typing error, not a finishing pass.
pub const MAX_ALLOWANCE: f64 = 1000.0;
/// Diagnostic: stretches of the passes where the cutter has no part beneath it (a warning).
pub const OFF_PART: &str = "off_part";
/// Diagnostic: the tip rides on the bottom height where the part lies lower (an info).
pub const HELD_AT_BOTTOM: &str = "held_at_bottom";
/// Diagnostic: the shank holds the tool above where its cutter would touch the part, which
/// leaves the surface there uncut (a warning, with the first location).
pub const SHANK_LIFT: &str = "shank_lift";
/// Diagnostic: the same for the holder (a warning, with the first location).
pub const HOLDER_LIFT: &str = "holder_lift";

/// The boundary as closed rings of points, grouped by region (the stock: one rectangle).
fn boundary_rings(b: &Boundary, ctx: &Context, reach: f64) -> Result<Vec<Vec<Vec<Vec2>>>, String> {
    match b {
        Boundary::Stock => {
            // The outline grown by the reach (rounded corners as chords, inside the arcs): the
            // cutter touches every point of the stock top from some centre in it, whatever the
            // slope there, and still touches a part that fills the outline.
            let (lo, hi) = (ctx.stock.min.xy(), ctx.stock.max.xy());
            let g = (reach - EDGE_NUDGE).max(0.0);
            let mut ring = Vec::with_capacity(4 * (CORNER_CHORDS + 1));
            for (k, c) in [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)]
                .into_iter()
                .enumerate()
            {
                for i in 0..=CORNER_CHORDS {
                    let deg = 180.0 + 90.0 * k as f64 + 90.0 * i as f64 / CORNER_CHORDS as f64;
                    let (sn, cs) = m::sin_cos_deg(deg);
                    ring.push(c + Vec2::new(cs, sn) * g);
                }
            }
            ring.dedup();
            Ok(vec![vec![ring]])
        }
        Boundary::Regions(regions) => {
            if regions.is_empty() {
                return Err("the boundary has no region".to_owned());
            }
            let mut budget = MAX_BOUNDARY_POINTS;
            let mut out = Vec::with_capacity(regions.len());
            for (i, reg) in regions.iter().enumerate() {
                let mut rings = Vec::new();
                for p in std::iter::once(reg.outer()).chain(reg.holes()) {
                    let pts = p
                        .linearize(BOUNDARY_TOL, budget)
                        .map_err(|e| format!("region {i}: {e}"))?;
                    budget = budget.saturating_sub(pts.len());
                    rings.push(pts);
                }
                out.push(rings);
            }
            Ok(out)
        }
    }
}

/// The passes: for each line across the boundary, the intervals of it inside, in the order of
/// `u`, as (start, end) points.
fn passes(
    regions: &[Vec<Vec<Vec2>>],
    u: Vec2,
    v: Vec2,
    stepover: f64,
) -> Result<Vec<Vec<(Vec2, Vec2)>>, String> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in regions.iter().flatten().flatten() {
        lo = lo.min(p.dot(v));
        hi = hi.max(p.dot(v));
    }
    if !(lo.is_finite() && hi.is_finite()) {
        return Err("the boundary has no finite extent".to_owned());
    }
    let width = hi - lo;
    let levels: Vec<f64> = if width <= 2.0 * EDGE_NUDGE {
        vec![(lo + hi) / 2.0]
    } else {
        let n = (width / stepover - 1e-9).ceil().max(1.0);
        if !(n.is_finite() && n < MAX_PASSES as f64) {
            return Err(format!(
                "the boundary is {} mm across: more than {MAX_PASSES} passes at a stepover of \
                 {stepover} mm",
                num(width)
            ));
        }
        let n = n as usize;
        (0..=n)
            .map(|k| {
                let l = lo + width * (k as f64 / n as f64);
                l.clamp(lo + EDGE_NUDGE, hi - EDGE_NUDGE)
            })
            .collect()
    };
    Ok(levels
        .into_iter()
        .map(|l| {
            let mut all: Vec<(f64, f64)> = Vec::new();
            for rings in regions {
                let mut xs: Vec<f64> = Vec::new();
                for ring in rings {
                    let n = ring.len();
                    for (i, &a) in ring.iter().enumerate() {
                        let Some(&b) = ring.get((i + 1) % n) else {
                            continue;
                        };
                        let (av, bv) = (a.dot(v), b.dot(v));
                        if (av > l) != (bv > l) {
                            let t = (l - av) / (bv - av);
                            let (au, bu) = (a.dot(u), b.dot(u));
                            xs.push(au + (bu - au) * t);
                        }
                    }
                }
                xs.sort_by(f64::total_cmp);
                for &[a, b] in xs.as_chunks::<2>().0 {
                    all.push((a, b));
                }
            }
            all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let mut merged: Vec<(f64, f64)> = Vec::new();
            for (a, b) in all {
                match merged.last_mut() {
                    Some(last) if a <= last.1 => last.1 = last.1.max(b),
                    _ => merged.push((a, b)),
                }
            }
            merged
                .into_iter()
                .filter(|(a, b)| b - a > surface::MIN_STEP)
                .map(|(a, b)| (u * a + v * l, u * b + v * l))
                .collect()
        })
        .collect())
}

/// Whether the straight move from `a` to `b` stays inside the boundary (on it counts): it
/// crosses no boundary edge and its mid-point lies inside or on the boundary.
fn inside(regions: &[Vec<Vec<Vec2>>], a: Vec2, b: Vec2) -> bool {
    let mid = (a + b) * 0.5;
    let mut crosses = false;
    let mut contained = false;
    for rings in regions {
        let mut odd = false;
        for ring in rings {
            let n = ring.len();
            for (i, &p) in ring.iter().enumerate() {
                let Some(&q) = ring.get((i + 1) % n) else {
                    continue;
                };
                if seg_dist(mid, p, q) <= ON_EDGE {
                    contained = true;
                }
                if proper_cross(a, b, p, q) {
                    crosses = true;
                }
                if (p.y > mid.y) != (q.y > mid.y) {
                    let x = p.x + (q.x - p.x) * (mid.y - p.y) / (q.y - p.y);
                    if x > mid.x {
                        odd = !odd;
                    }
                }
            }
        }
        contained |= odd;
    }
    contained && !crosses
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

/// Whether the segments cross at a point inside both (not at an end, not along each other).
fn proper_cross(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> bool {
    let side = |o: Vec2, e: Vec2, x: Vec2| {
        let s = (e - o).cross(x - o);
        let scale = (e - o).length() * ON_EDGE;
        if s > scale {
            1
        } else if s < -scale {
            -1
        } else {
            0
        }
    };
    let (s1, s2) = (side(a, b, p), side(a, b, q));
    let (s3, s4) = (side(p, q, a), side(p, q, b));
    s1 * s2 < 0 && s3 * s4 < 0
}

/// The box of the boundary's rings in the plane.
fn rings_box(rings: &[Vec<Vec<Vec2>>]) -> (Vec2, Vec2) {
    let inf = f64::INFINITY;
    let (mut lo, mut hi) = (Vec2::new(inf, inf), Vec2::new(-inf, -inf));
    for p in rings.iter().flatten().flatten() {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    (lo, hi)
}

/// `chains` in cutting order for keep-down links: from the first, each next the one not yet
/// taken whose start lies nearest the end of the one before, within `reach` in the plan (the
/// lowest index on a tie), else the lowest index not yet taken. The starts are held in square
/// buckets of side `reach`, so a step looks only at the buckets around the end.
fn near_first(chains: Vec<Vec<Vec3>>, reach: f64) -> Vec<Vec<Vec3>> {
    if !(reach.is_finite() && reach > 0.0) || chains.len() < 3 {
        return chains;
    }
    let bucket = |p: Vec2| ((p.x / reach).floor() as i64, (p.y / reach).floor() as i64);
    let mut buckets: std::collections::BTreeMap<(i64, i64), std::collections::BTreeSet<usize>> =
        std::collections::BTreeMap::new();
    for (k, c) in chains.iter().enumerate() {
        if let Some(p) = c.first() {
            buckets.entry(bucket(p.xy())).or_default().insert(k);
        }
    }
    let mut left: std::collections::BTreeSet<usize> = (0..chains.len()).collect();
    let mut order: Vec<usize> = Vec::with_capacity(chains.len());
    let take = |k: usize,
                buckets: &mut std::collections::BTreeMap<
        (i64, i64),
        std::collections::BTreeSet<usize>,
    >,
                left: &mut std::collections::BTreeSet<usize>,
                order: &mut Vec<usize>| {
        left.remove(&k);
        if let Some(p) = chains.get(k).and_then(|c| c.first())
            && let Some(b) = buckets.get_mut(&bucket(p.xy()))
        {
            b.remove(&k);
        }
        order.push(k);
    };
    let mut next = 0usize;
    while let Some(k) = Some(next)
        .filter(|k| left.contains(k))
        .or_else(|| left.first().copied())
    {
        take(k, &mut buckets, &mut left, &mut order);
        let Some(end) = chains.get(k).and_then(|c| c.last()).map(|p| p.xy()) else {
            continue;
        };
        let (bx, by) = bucket(end);
        let mut best: Option<(f64, usize)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(set) = buckets.get(&(bx + dx, by + dy)) else {
                    continue;
                };
                for &j in set {
                    let Some(p) = chains.get(j).and_then(|c| c.first()) else {
                        continue;
                    };
                    let dist = (p.xy() - end).length();
                    if dist <= reach
                        && best.is_none_or(|(bd, bj)| dist < bd || (dist == bd && j < bj))
                    {
                        best = Some((dist, j));
                    }
                }
            }
        }
        next = best.map_or(usize::MAX, |(_, j)| j);
    }
    let mut slots: Vec<Option<Vec<Vec3>>> = chains.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|k| slots.get_mut(k).and_then(Option::take))
        .collect()
}
