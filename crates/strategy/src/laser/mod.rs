//! Laser operations at a fixed focus height (M5.13): `laser_line` follows the selected curves of
//! a drawing on centre, in one pass or several; `laser_fill` fills the selected closed regions
//! with raster lines.
//!
//! Source: the line follows the drawing itself, as `engrave` does (no published algorithm:
//! `track`, arcs as arcs). The fill is scan-line polygon filling (Foley, van Dam, Feiner and
//! Hughes, *Computer Graphics: Principles and Practice*, 2nd ed., §3.6 "Filling polygons"): the
//! even-odd crossings of each scan line with the region boundaries, sorted and paired into spans,
//! here exact on arcs (`geom::Polyline::row_crossings`). The overscan beyond the spans is the
//! lead-in and lead-out the GRBL v1.1 Laser Mode wiki page recommends around a burnt line; with
//! dynamic power (M4) the beam is dark at rest and scaled with the speed, and the overscan at
//! power 0 lets the head reach its speed before it burns.
//!
//! A laser removes nothing the strategies model, so a laser plan reads no in-process material
//! and leaves none. Its chains' points are the beam's focus (architecture §3, "Lasers"), at the
//! focus height: `heights.top`, or the stock top. Every move of a chain has a beam power
//! (`Chain::power`): the operation's power where it burns, 0 on the overscan, on the step from
//! one raster line to the next, across the gaps of a line, and on a focus step between passes.
//!
//! **Lines.** Each selected curve is burnt `passes` times, the focus lowered by `focus_step`
//! after each pass. A closed curve's passes form one chain, joined by a focus step at its start
//! with the beam off; an open curve's passes are chains of one group, so linking goes up and
//! back between them. Open curves run in the direction they are drawn, closed ones from their
//! first vertex. The lowest focus stays above the stock's bottom.
//!
//! **Fills.** The regions are turned by `-angle` so the lines run along X, crossed by rows
//! `spacing` apart and centred on the regions' height (the outermost rows lie at most half a
//! spacing from the regions' extremes), and
//! turned back. A point of a region lies within half a spacing of the row below or above it
//! where both rows reach past it, and within a whole spacing of one of them where the boundary
//! runs nearly along the rows and the nearer row ends short of it; so the default spacing, half
//! the spot, leaves no point further than half the spot from a burnt line. The rows run back
//! and forth in one chain: each from `overscan` before its first span to `overscan` past its
//! last, burning on the spans, at power 0 across the gaps between them, and stepping to the
//! next row at power 0 beyond the overscan. A spacing wider than the spot leaves strips
//! unburnt between the rows (`fill_gaps`, a warning); open curves among the whole drawing's
//! are not filled (`not_filled`, a warning), never left out without a word.

pub mod projected;
#[cfg(test)]
mod tests;

use crate::Bend;
use crate::Chain;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::fixed_axis;
use crate::planar;
use crate::planar::Drawing;
use crate::profile;
use crate::track::Traced;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_job::Head;
use pathcraft_job::Job;
use pathcraft_job::LaserFill;
use pathcraft_job::LaserLine;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Laser;
use std::sync::Arc;

/// Lengths and heights closer than this are equal (mm).
const EPS: f64 = 1e-9;

/// The most raster rows a fill may have.
pub const MAX_ROWS: usize = 500_000;

/// One laser operation's inputs. Every coordinate is in the setup's workpiece frame (mm).
#[derive(Debug, Clone, PartialEq)]
pub struct LaserContext {
    /// JSON pointer of the operation, the base of every diagnostic location.
    pub op_pointer: String,
    /// JSON pointer of the setup.
    pub setup_pointer: String,
    /// The id of the operation's laser in the job's `lasers`.
    pub laser_id: String,
    /// The laser head's data.
    pub laser: Laser,
    pub tool_axis: ToolAxis,
    pub stock: Aabb3,
    /// The WCS origin in the job frame.
    pub wcs_origin: Vec3,
    /// Where the beam is focused: `heights.top`, or the stock top.
    pub focus_z: f64,
    /// XY rapids happen at or above this height (architecture §3, rapid policy).
    pub safe_z: f64,
    /// The curves of the operation's drawing in the workpiece frame's XY plane; set by the
    /// caller after `from_job`, which reads no files (as `Context::planar`).
    pub planar: Option<Vec<Polyline>>,
    pub select: Selection,
    /// The command's cancellation token, as `Context::cancel`.
    pub cancel: Cancel,
    /// The setup's fixtures as boxes in the workpiece frame.
    pub fixtures: Vec<Aabb3>,
    /// The beam's feed (mm/min): the operation's cut feed.
    pub feed: f64,
    /// The 3D part a projected line follows (`laser_line.onto`, M5.15) in the workpiece frame;
    /// set by the caller after `from_job`, as `planar`.
    pub solid: Option<Arc<Mesh>>,
    /// The fastest feed (mm/min) the machine moves along the tool axis (its Z axis's
    /// `max_feed`); set by the caller after `from_job`. `None`: no limit is known, and a
    /// projected line's focus follows the surface at any slope (an info says so).
    pub z_feed: Option<f64>,
}

impl Drawing for LaserContext {
    fn planar(&self) -> Option<&[Polyline]> {
        self.planar.as_deref()
    }
    fn op_pointer(&self) -> &str {
        &self.op_pointer
    }
}

impl LaserContext {
    /// Resolves laser operation `op` of setup `setup`, as `Context::from_job` resolves a
    /// cutter's: `part_bbox` gives each part's bounding box in the job frame. A spindle
    /// operation, or a laser operation whose tool is no laser, is an error here.
    pub fn from_job(
        job: &Job,
        setup: usize,
        op: usize,
        part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
    ) -> Result<LaserContext, StrategyError> {
        Self::from_job_on(job, None, setup, op, part_bbox)
    }

    /// [`Self::from_job`] on `machine` (the job's), which resolves a clearance cylinder about
    /// the setup's rotary joint (`crate::setup_context_on`; a wrapped laser operation, M7.18).
    pub fn from_job_on(
        job: &Job,
        machine: Option<&pathcraft_job::Machine>,
        setup: usize,
        op: usize,
        part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
    ) -> Result<LaserContext, StrategyError> {
        let setup_pointer = format!("/setups/{setup}");
        let s = job.setups.get(setup).ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                "/setups",
                format!("the job has no setup {setup}"),
            )
        })?;
        let op_pointer = format!("{setup_pointer}/operations/{op}");
        let o = s.operations.get(op).ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                format!("{setup_pointer}/operations"),
                format!("setup {} has no operation {op}", s.id),
            )
        })?;
        if o.kind.head() != Head::Laser {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op_pointer}/kind"),
                format!(
                    "operation `{}` ({}) is a spindle operation; it is planned with a cutter's \
                     context",
                    o.id,
                    o.kind.name()
                ),
            ));
        }
        if let Some(message) = job.operation_head_problem(o) {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op_pointer}/tool"),
                message,
            ));
        }
        let entry = job.laser(&o.tool).ok_or_else(|| {
            StrategyError::new(
                code::UNKNOWN_REFERENCE,
                format!("{op_pointer}/tool"),
                format!("no laser `{}`", o.tool),
            )
        })?;
        let frame = crate::context::setup_context_on(job, machine, setup, part_bbox)?;
        let (fixtures, safe_z) = (frame.fixtures, frame.safe_z);
        let focus_z = o.heights.top.unwrap_or(frame.stock.max.z);
        let top_at = format!("{op_pointer}/heights/top");
        if !(focus_z.is_finite() && focus_z < safe_z) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                top_at,
                format!("the focus height {focus_z} must lie below the clearance height {safe_z}"),
            ));
        }
        if focus_z < frame.stock.min.z - EPS {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                top_at,
                format!(
                    "the focus height {focus_z} lies below the stock's bottom {}",
                    frame.stock.min.z
                ),
            ));
        }
        Ok(LaserContext {
            op_pointer,
            setup_pointer,
            laser_id: entry.id.clone(),
            laser: entry.laser.clone(),
            tool_axis: o.tool_axis.clone(),
            stock: frame.stock,
            wcs_origin: frame.wcs_origin,
            focus_z,
            safe_z,
            planar: None,
            select: o.geometry.select.clone(),
            cancel: Cancel::never(),
            fixtures,
            feed: o.feeds.cut,
            solid: None,
            z_feed: None,
        })
    }

    fn checkpoint(&self) -> Result<(), StrategyError> {
        crate::checkpoint(&self.cancel, &self.op_pointer)
    }
}

/// Plans one laser operation. A spindle kind is an error here (it is planned by
/// [`crate::plan`]).
pub fn plan(kind: &OpKind, ctx: &LaserContext) -> Result<Plan, StrategyError> {
    match kind {
        OpKind::LaserLine(l) => plan_line(l, ctx),
        OpKind::LaserFill(f) => plan_fill(f, ctx),
        OpKind::Facing(_)
        | OpKind::Profile(_)
        | OpKind::Pocket(_)
        | OpKind::Drill(_)
        | OpKind::Dropcutter(_)
        | OpKind::Waterline(_)
        | OpKind::Zlevel(_)
        | OpKind::Adaptive(_)
        | OpKind::Engrave(_)
        | OpKind::Vcarve(_)
        | OpKind::Chamfer(_)
        | OpKind::Thread(_)
        | OpKind::RotaryRough(_)
        | OpKind::RotaryFinish(_) => Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/kind", ctx.op_pointer),
            format!("{} is not a laser operation", kind.name()),
        )),
    }
}

/// The power checked again against the laser's range (`Job::validate` checks it with the
/// machine's), so a bad call never burns.
fn checked_power(ctx: &LaserContext, power: f64, field: &str) -> Result<f64, StrategyError> {
    if !(power.is_finite() && power > 0.0 && power <= 1.0) || ctx.laser.check_power(power).is_err()
    {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/kind/{field}/power", ctx.op_pointer),
            format!(
                "the power {power} must be above 0 and within laser `{}`'s range {} to {}",
                ctx.laser_id, ctx.laser.power_min, ctx.laser.power_max
            ),
        ));
    }
    Ok(power)
}

/// A chain of the beam's focus with the power of each move.
fn chain(points: Vec<Vec3>, bends: Vec<Bend>, power: Vec<f64>, group: usize, top: f64) -> Chain {
    Chain {
        points,
        bends,
        material_top: top,
        enters_material: false,
        dwell: None,
        group,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0, 0.0],
        line_room: [0.0, 0.0],
        feed_scale: Vec::new(),
        power,
    }
}

/// The laser's beam axis: +Z, as [`fixed_axis`] gives it, but an indexed laser operation is
/// `unsupported_axis_mode`: a laser's context is never resolved in an operation frame (rule 7;
/// a rotary laser setup is refused before this, at its clearance cylinder).
pub(crate) fn laser_axis(ctx: &LaserContext) -> Result<pathcraft_geom::UnitVec3, StrategyError> {
    if let ToolAxis::Indexed { .. } = ctx.tool_axis {
        return Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{}/tool_axis/indexed", ctx.op_pointer),
            "indexed laser work is not implemented: a laser operation burns along +Z of a table \
             setup",
        ));
    }
    fixed_axis(&ctx.tool_axis, &ctx.op_pointer)
}

fn plan_line(l: &LaserLine, ctx: &LaserContext) -> Result<Plan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = laser_axis(ctx)?;
    let power = checked_power(ctx, l.power, "laser_line")?;
    let kind_at = format!("{op}/kind/laser_line");
    if l.passes == 0 {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{kind_at}/passes"),
            "at least 1",
        ));
    }
    if !(l.focus_step.is_finite() && l.focus_step >= 0.0) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{kind_at}/focus_step"),
            format!("must be at least 0, is {}", l.focus_step),
        ));
    }
    if let Some(onto) = &l.onto {
        return projected::plan(l, onto, power, ctx);
    }
    let levels: Vec<f64> = (0..l.passes)
        .map(|k| ctx.focus_z - f64::from(k) * l.focus_step)
        .collect();
    if let Some(&low) = levels.last()
        && low < ctx.stock.min.z - EPS
    {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{kind_at}/focus_step"),
            format!(
                "the last of {} passes would focus at {low}, below the stock's bottom {}",
                l.passes, ctx.stock.min.z
            ),
        ));
    }
    let mut diagnostics = Vec::new();
    let mut budget = profile::MAX_POINTS;
    let mut output = profile::MAX_POINTS;
    let too_large = || {
        StrategyError::new(
            code::TOO_LARGE,
            format!("{kind_at}/passes"),
            format!(
                "the passes hold more than {} points; select fewer curves or burn fewer passes",
                profile::MAX_POINTS
            ),
        )
    };
    let mut chains = Vec::new();
    for (group, (ci, c)) in planar::selected_curves(ctx, &ctx.select)?
        .into_iter()
        .enumerate()
    {
        ctx.checkpoint()?;
        let path = Traced::new(c, None, false, &mut budget)
            .map_err(|m| StrategyError::new(code::TOO_LARGE, format!("{op}/geometry"), m))?;
        let whole = path.whole();
        let n = whole.pts.len();
        if n < 2 {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::UNREACHABLE,
                pointer: format!("{op}/geometry"),
                message: format!(
                    "contour {no} has no length; it is not burnt",
                    no = crate::contour_number(ci)
                ),
                at: None,
            });
            continue;
        }
        output = output
            .checked_sub(n.saturating_add(1).saturating_mul(levels.len()))
            .ok_or_else(too_large)?;
        let closed = match (whole.pts.first(), whole.pts.last()) {
            (Some(a), Some(b)) => (*a - *b).length() <= EPS,
            _ => false,
        };
        let pass = |z: f64| {
            let (points, mut bends) = whole.lift(z);
            if bends.len() + 1 != points.len() {
                bends = vec![Bend::Straight; points.len().saturating_sub(1)];
            }
            (points, bends)
        };
        if closed {
            // One chain: the loop, a focus step at its start with the beam off, the loop again.
            let mut points: Vec<Vec3> = Vec::new();
            let mut bends: Vec<Bend> = Vec::new();
            let mut powers: Vec<f64> = Vec::new();
            for &z in &levels {
                let (p, b) = pass(z);
                if let Some(first) = p.first() {
                    if points.is_empty() {
                        points.push(*first);
                    } else {
                        points.push(*first);
                        bends.push(Bend::Straight);
                        powers.push(0.0);
                    }
                }
                points.extend(p.iter().skip(1));
                powers.extend(std::iter::repeat_n(power, b.len()));
                bends.extend(b);
            }
            chains.push(chain(points, bends, powers, group, ctx.focus_z));
        } else {
            for &z in &levels {
                let (points, bends) = pass(z);
                let powers = vec![power; bends.len()];
                chains.push(chain(points, bends, powers, group, ctx.focus_z));
            }
        }
    }
    if chains.is_empty() {
        return Err(StrategyError::new(
            code::NOTHING_TO_CUT,
            format!("{op}/geometry"),
            "no curves to burn among the selection",
        ));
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

/// A point turned by the angle whose sine and cosine are `(s, c)`.
fn turn(p: Vec2, (s, c): (f64, f64)) -> Vec2 {
    Vec2::new(p.x * c - p.y * s, p.x * s + p.y * c)
}

/// A closed curve turned about the origin (bulges keep their sign under a rotation).
fn turned(pl: &Polyline, sc: (f64, f64)) -> Result<Polyline, String> {
    let vertices = pl
        .vertices()
        .iter()
        .map(|v| Vertex::arc(turn(v.p, sc), v.bulge))
        .collect();
    Polyline::new(vertices, pl.is_closed()).map_err(|e| e.to_string())
}

fn plan_fill(f: &LaserFill, ctx: &LaserContext) -> Result<Plan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = laser_axis(ctx)?;
    let power = checked_power(ctx, f.power, "laser_fill")?;
    let kind_at = format!("{op}/kind/laser_fill");
    let spot = ctx.laser.spot_d;
    let spacing = f.spacing.unwrap_or(spot / 2.0);
    if !(spacing.is_finite() && spacing > 0.0) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{kind_at}/spacing"),
            format!("must be above 0 mm, is {spacing}"),
        ));
    }
    if !(f.overscan.is_finite() && f.overscan >= 0.0) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{kind_at}/overscan"),
            format!("must be at least 0 mm, is {}", f.overscan),
        ));
    }
    if !f.angle.is_finite() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{kind_at}/angle"),
            "must be finite",
        ));
    }
    let mut diagnostics = Vec::new();
    if spacing > spot + EPS {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::FILL_GAPS,
            pointer: format!("{kind_at}/spacing"),
            message: format!(
                "raster lines {} mm apart under a {} mm spot leave strips up to {} mm wide \
                 unburnt between them; a spacing up to half the spot (the default) burns the \
                 whole region",
                mm(spacing),
                mm(spot),
                mm(spacing - spot)
            ),
            at: None,
        });
    }
    if ctx.select == Selection::All {
        let open: Vec<usize> = planar::curves(ctx)?
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_closed())
            .map(|(i, _)| i)
            .collect();
        if let Some(first) = open.first() {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::NOT_FILLED,
                pointer: format!("{op}/geometry"),
                message: format!(
                    "{} open curve(s) of the drawing are not filled (contour {no} first): a \
                     fill needs closed curves; burn open curves with `laser_line`",
                    open.len(),
                    no = crate::contour_number(*first)
                ),
                at: None,
            });
        }
    }
    let regions = planar::selected_regions(ctx, &ctx.select)?;
    if regions.is_empty() {
        return Err(StrategyError::new(
            code::NOTHING_TO_CUT,
            format!("{op}/geometry"),
            "no closed regions to fill among the selection",
        ));
    }
    // The boundaries turned so the raster lines run along X.
    let back = m::sin_cos_deg(f.angle);
    let to_rows = (-back.0, back.1);
    let geometry_at = format!("{op}/geometry");
    let mut rings = Vec::new();
    for r in &regions {
        for pl in std::iter::once(r.outer()).chain(r.holes()) {
            rings.push(
                turned(pl, to_rows)
                    .map_err(|e| StrategyError::new(code::INVALID_VALUE, &geometry_at, e))?,
            );
        }
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for pl in &rings {
        let b = pl.bbox();
        lo = lo.min(b.min.y);
        hi = hi.max(b.max.y);
    }
    let rows = ((hi - lo) / spacing - EPS).ceil().max(1.0);
    if !(rows.is_finite() && rows <= MAX_ROWS as f64) {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            format!("{kind_at}/spacing"),
            format!("the fill needs more than {MAX_ROWS} raster lines; use a wider spacing"),
        ));
    }
    let rows = rows as usize;
    let first_y = (lo + hi) / 2.0 - (rows as f64 - 1.0) * spacing / 2.0;
    let z = ctx.focus_z;
    let mut points: Vec<Vec2> = Vec::new();
    let mut powers: Vec<f64> = Vec::new();
    let mut budget = profile::MAX_POINTS;
    let push = |points: &mut Vec<Vec2>,
                powers: &mut Vec<f64>,
                budget: &mut usize,
                p: Vec2,
                beam: f64|
     -> Result<(), StrategyError> {
        if let Some(last) = points.last() {
            if (*last - p).length() <= EPS {
                return Ok(());
            }
            powers.push(beam);
        }
        points.push(p);
        *budget = budget.checked_sub(1).ok_or_else(|| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/kind/laser_fill/spacing"),
                format!(
                    "the fill holds more than {} points; use a wider spacing or fill fewer \
                     regions",
                    profile::MAX_POINTS
                ),
            )
        })?;
        Ok(())
    };
    let mut forward = true;
    let mut xs = Vec::new();
    for k in 0..rows {
        if k % 1024 == 0 {
            ctx.checkpoint()?;
        }
        let y = first_y + k as f64 * spacing;
        xs.clear();
        for pl in &rings {
            pl.row_crossings(y, &mut xs);
        }
        xs.sort_by(f64::total_cmp);
        if xs.len() % 2 == 1 {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                &geometry_at,
                format!(
                    "the regions' boundaries cross the raster line at {} an odd number of times",
                    mm(y)
                ),
            ));
        }
        let mut spans: Vec<(f64, f64)> = xs
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|[a, b]| b - a > EPS)
            .map(|&[a, b]| (a, b))
            .collect();
        if spans.is_empty() {
            continue;
        }
        let dir = if forward { 1.0 } else { -1.0 };
        if !forward {
            spans.reverse();
            for s in &mut spans {
                *s = (s.1, s.0);
            }
        }
        let (Some(&(first, _)), Some(&(_, last))) = (spans.first(), spans.last()) else {
            continue;
        };
        // Into the row beyond its first span: the step from the row before, or the start.
        push(
            &mut points,
            &mut powers,
            &mut budget,
            Vec2::new(first - dir * f.overscan, y),
            0.0,
        )?;
        for &(a, b) in &spans {
            push(&mut points, &mut powers, &mut budget, Vec2::new(a, y), 0.0)?;
            push(
                &mut points,
                &mut powers,
                &mut budget,
                Vec2::new(b, y),
                power,
            )?;
        }
        push(
            &mut points,
            &mut powers,
            &mut budget,
            Vec2::new(last + dir * f.overscan, y),
            0.0,
        )?;
        forward = !forward;
    }
    if powers.is_empty() {
        return Err(StrategyError::new(
            code::NOTHING_TO_CUT,
            &geometry_at,
            "no raster line crosses the selected regions",
        ));
    }
    let points: Vec<Vec3> = points
        .into_iter()
        .map(|p| {
            let q = turn(p, back);
            Vec3::new(q.x, q.y, z)
        })
        .collect();
    let bends = vec![Bend::Straight; powers.len()];
    Ok(Plan {
        toolpath: Toolpath {
            axis,
            chains: vec![chain(points, bends, powers, 0, z)],
            reorder: false,
            links: Vec::new(),
        },
        diagnostics,
    })
}

/// A length to 0.001 mm, without trailing zeros.
fn mm(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}
