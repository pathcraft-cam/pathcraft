//! Source: the map is D145's (architecture §12.1); the research behind wrapping a drawing onto
//! a cylinder and its footprint error is M7.1's (the research repository, gcode.md). A turn
//! about a unit axis by Rodrigues' formula: R. M. Murray, Z. Li, S. S. Sastry, "A Mathematical
//! Introduction to Robotic Manipulation" (CRC Press, 1994), §2.2. The chord bound: R. L.
//! Burden, J. D. Faires, "Numerical Analysis", 9th ed. (2011), §3.1, Theorem 3.3 for n = 1, as
//! in `pathcraft_kin::joint_move`.
//!
//! Wrapping (M7.13; architecture §12.1, "Wrapped 2.5D", D69, D144, D145): a 2D operation's
//! drawing laid on the cylinder of the wrap radius `r_w` about the setup's rotary joint, planned
//! on the unrolled plane by the 2D strategies and mapped to poses whose tool axis passes through
//! and stands perpendicular to the rotary axis.
//!
//! **The unrolled plane.** The drawing's first coordinate `x` runs along the joint's axis, the
//! second `σ` is arc length at `r_w`, and heights `h` are radial distances from that cylinder
//! (negative below its surface). [`unrolled_context`] resolves the operation as a fixed-axis
//! one on this plane: the tool axis +Z, the stock the box of `x` along the stock, `σ` over the
//! whole turn and the drawing, and `h` from the axis (`−r_w`) to the stock's reach. The 2D
//! strategies (profile, pocket, drill, engrave) then plan there unchanged ([`plan_wrapped`]).
//!
//! **The map (D145).** The plane's point `(x, σ, h)` lies at `O + x·u + (r_w + h)·R_u(−σ/r_w)·Ẑ`
//! (`O` the WCS origin, on the axis, D63; `u` the joint's direction with its sign; `R_u` the turn
//! about it), with the tool axis `R_u(−σ/r_w)·Ẑ`: the point is under the tool when the joint
//! stands at `σ/r_w`, which every mapped point carries as its hint (unwrapped, so a path that
//! winds round the part keeps its turn count). Seen from outside, the drawing is not mirrored.
//! The map is periodic in `σ`, so a region that crosses the seam (`σ = ±π·r_w`) needs nothing
//! of its own; a pocket's region that runs all the way round has two edges that are one place on
//! the cylinder, and its region is carried on across them by the tool's diameter so that the
//! seam is cleared too (a band, a rectangle along the axes; any other such region is
//! `unsupported`).
//!
//! **Moves.** A straight move at one height maps to a helix about the joint's line, the tool
//! axis turning with the tip: a pose chain's arc about that line (split so that no piece turns
//! half a turn or more). A straight move at one `σ` stays straight, with the tool axis fixed.
//! The other moves have no exact pose-chain move and are chorded within the caller's
//! `chord_tol` (the dialect's `linearize_tol`, as D147 takes for the leads on this plane):
//! an arc of the plane is cut into chords on the plane, each of which then maps exactly or is
//! itself chorded; a straight move that changes `h` and `σ` together is cut into straight
//! pieces in space. Where both apply each gets half the tolerance. The chord bounds:
//!
//! * a chord of an arc of radius `ρ_a` over the angle `φ` stays within its sagitta
//!   `ρ_a·(1 − cos(φ/2))` on the plane; the map stretches `σ` by `(r_w + h)/r_w` and keeps
//!   `x`, so it stays within that times `max(1, (r_w + h_max)/r_w)` on the cylinder;
//! * the curve `p(t) = O + x(t)·u + ρ(t)·e(θ(t))` of a straight move of the plane (`x`, `ρ` and
//!   `θ` linear in `t`, `e` the unit vector at the angle `θ` across `u`) has
//!   `p″ = 2ρ′θ′·e′ + ρθ′²·e″`, so it stays within `(Δθ²·ρ_max + 2·|Δθ|·|Δh|)/8` of its chord
//!   (the bound of linear interpolation, `kin::joint_move`'s source); a piece `1/n` of the
//!   move stays within that over `n²`.
//!
//! **The footprint (§12.1).** Across the axis the flat end of a radial tool of radius `R` covers
//! `ρ·asin(R/ρ)` of arc length at the radius `ρ` it cuts at, not `R`, so a strategy that plans
//! with the circle leaves the difference `ρ·asin(R/ρ) − R` (about `R³/(6ρ²)`). It grows as `ρ`
//! shrinks, so it is measured at the smallest radius a chain reaches; above
//! [`FOOTPRINT_TOL`] the plan is an error naming the largest tool that fits there. A drill's
//! holes move only along the tool axis, so no move carries the footprint across the axis and
//! a drill is not held to it (a cross hole may reach the axis itself).
//!
//! The room a chain reports maps with it: `material_above` is the plane's material top less the
//! entry's height (both radial), the waste side is the same seen down the tool axis (the map
//! does not mirror), and the lead room stays on the plane, where linking lays the leads out.
//! **Lasers** (M7.18). A laser operation (`laser_line`, `laser_fill`) is resolved on the same
//! plane by [`unrolled_laser_context`] and planned there by the laser's own strategy
//! ([`plan_wrapped_laser`]); its chains map as a cutter's do, each piece of a move keeping that
//! move's beam power, so the overscan and the steps between rows stay dark. Its points are the
//! beam's focus, at the radial `heights.top` (default 0, the wrap cylinder itself: the focus on
//! the surface of a cylinder of that radius), and `focus_step` lowers it radially. A fill's
//! raster runs on the plane at its `angle`, so rows along `σ` map to helices and rows along `x`
//! to straight lines at one angle. A laser has no cutter, so the footprint below does not apply.
//! A drawing whose curves, with the spot's width, span more than a turn in `σ` (a line past a
//! whole turn, a region all the way round, two curves a turn apart) would burn where it
//! reaches round onto itself twice, and a line projected onto a part (`onto`): `unsupported`.
//!
//! A drill's dwell and keep-down links are not wrapped: `unsupported`;
//! so is a setup's workpiece-frame fixture, which turns with the part and cannot be seen on the
//! plane (refused by name). The strategies' diagnostics are passed on with their places mapped
//! onto the cylinder and their messages saying that the places they name are the plane's; an
//! error's places, which have no point on a cylinder, are cleared and named in words. The
//! points of a wrapped toolpath are capped at `adaptive::MAX_POINTS`, counted as the chains
//! are mapped, so that no piece count past the cap is ever allocated.

use crate::Bend;
use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::StrategyError;
use crate::code;
use crate::laser::LaserContext;
use crate::pose::PoseBend;
use crate::pose::PoseChain;
use crate::pose::PosePoint;
use crate::pose::PoseToolpath;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::JointHint;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_job::OpKind;
use pathcraft_job::StockShape;
use pathcraft_job::ToolAxis;
use pathcraft_job::Workholding;
use pathcraft_kin::JointKind;

/// The largest difference (mm) between a radial tool's footprint on the cylinder and the circle
/// the strategies plan with, across the axis (architecture §12.1).
pub const FOOTPRINT_TOL: f64 = 0.005;

/// A joint's direction with a Z component above this cannot hold the tool radial (the
/// tolerance `kin::ik` reaches a pose's axis with, architecture §12.1).
const PERPENDICULAR_TOL: f64 = 1e-9;

const TURN: f64 = 2.0 * m::PI;

/// The cylinder an operation is wrapped onto, in the workpiece frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Wrap {
    /// The rotary joint's name, for the hints.
    pub joint: String,
    /// A point of the joint's line: the WCS origin (D63), the workpiece frame's zero.
    pub origin: Vec3,
    /// The joint's direction with its sign, perpendicular to Z.
    pub axis: UnitVec3,
    /// The wrap radius `r_w` (mm).
    pub radius: f64,
}

impl Wrap {
    /// The tool axis over the plane's `σ`: `R_u(−σ/r_w)·Ẑ`.
    pub fn tool_axis(&self, sigma: f64) -> Vec3 {
        let phi = -sigma / self.radius;
        let (s, c) = (m::sin(phi), m::cos(phi));
        // Ẑ is perpendicular to u: R(φ)·Ẑ = Ẑ·cos φ + (u × Ẑ)·sin φ.
        Vec3::new(0.0, 0.0, 1.0) * c + self.axis.get().cross(Vec3::new(0.0, 0.0, 1.0)) * s
    }

    /// The pose of the plane's point `q = (x, σ, h)`, with the joint's angle there as its hint.
    pub fn pose_at(&self, q: Vec3) -> Result<PosePoint, String> {
        let e = self.tool_axis(q.y);
        let axis = UnitVec3::new(e).ok_or_else(|| format!("no tool axis at σ = {}", q.y))?;
        let p = self.origin + self.axis.get() * q.x + e * (self.radius + q.z);
        if !p.is_finite() {
            return Err(format!(
                "the point {q} of the plane maps to no finite point"
            ));
        }
        Ok(PosePoint {
            pose: Pose::new(p, axis),
            hint: vec![JointHint {
                joint: self.joint.clone(),
                deg: q.y / self.radius * 180.0 / m::PI,
            }],
        })
    }
}

/// The cylinder operation `op` of setup `setup` is wrapped onto, on `machine`; `None` for an
/// operation whose tool axis is not `wrapped`. The joint is the setup's rotary workholding
/// joint, perpendicular to Z, and the radius the operation's or the cylinder stock's.
pub fn wrap_of(
    job: &Job,
    machine: &Machine,
    setup: usize,
    op: usize,
) -> Option<Result<Wrap, StrategyError>> {
    let s = job.setups.get(setup)?;
    let o = s.operations.get(op)?;
    let ToolAxis::Wrapped { joint, radius } = &o.tool_axis else {
        return None;
    };
    let at = format!("/setups/{setup}/operations/{op}/tool_axis/wrapped");
    let unsupported = |m: String| StrategyError::new(code::UNSUPPORTED_AXIS_MODE, at.clone(), m);
    Some((|| {
        let Workholding::Rotary { joint: own, .. } = &s.workholding else {
            return Err(unsupported(
                "a wrapped drawing lies on a cylinder about the setup's rotary axis: it needs \
                 rotary workholding"
                    .to_owned(),
            ));
        };
        if own != joint {
            return Err(unsupported(format!(
                "the drawing is wrapped about `{joint}`, the setup turns `{own}`"
            )));
        }
        let chain = machine
            .setup_chain(&s.workholding, None)
            .map_err(|e| unsupported(format!("the setup's kinematic chain: {}", e.message)))?;
        let r = chain
            .single_part_rotary()
            .filter(|&i| chain.joints().get(i).is_some_and(|j| &j.name == joint))
            .ok_or_else(|| {
                unsupported(format!(
                    "the machine's chain has no single part-side rotary joint `{joint}`"
                ))
            })?;
        let Some(j) = chain.joints().get(r) else {
            return Err(unsupported(format!("no joint `{joint}`")));
        };
        if !matches!(j.kind, JointKind::Rotary { .. }) {
            return Err(unsupported(format!("`{joint}` is not a rotary joint")));
        }
        if j.dir.get().z.abs() > PERPENDICULAR_TOL {
            return Err(unsupported(format!(
                "joint `{joint}` turns about {}, which is not perpendicular to Z: the tool \
                 cannot stand radial to it",
                j.dir.get()
            )));
        }
        let r_w = match (radius, &s.stock.shape) {
            (Some(r), _) => *r,
            (None, StockShape::Cylinder { radius, .. }) => *radius,
            (None, _) => {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    format!("{at}/radius"),
                    "a wrapped drawing without a radius lies on the cylinder stock, and this \
                     setup's stock is no cylinder",
                ));
            }
        };
        if !(r_w.is_finite() && r_w > 0.0) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{at}/radius"),
                format!("the wrap radius {r_w} mm must be finite and above 0"),
            ));
        }
        Ok(Wrap {
            joint: joint.clone(),
            origin: Vec3::ZERO,
            axis: j.dir,
            radius: r_w,
        })
    })())
}

/// Operation `op` of setup `setup` resolved on the unrolled plane (module note), with the
/// cylinder it is wrapped onto. The caller sets the drawing (`planar`) as for any 2D
/// operation; `part_bbox` is [`Context::from_job_on`]'s.
pub fn unrolled_context(
    job: &Job,
    machine: &Machine,
    setup: usize,
    op: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<(Context, Wrap), StrategyError> {
    let at = format!("/setups/{setup}/operations/{op}/tool_axis");
    let wrap = wrap_of(job, machine, setup, op).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            at.clone(),
            "the operation is not wrapped onto a cylinder",
        )
    })??;
    // The operation as a fixed-axis one resolves the tool, heights, selection and linking
    // wishes, the stock in the workpiece frame and the clearance cylinder's tangent height.
    let mut fixed = job.clone();
    if let Some(o) = fixed
        .setups
        .get_mut(setup)
        .and_then(|s| s.operations.get_mut(op))
    {
        o.tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
    }
    let mut ctx = Context::from_job_on(&fixed, Some(machine), setup, op, part_bbox)?;
    ctx.tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
    ctx.stock = plane_stock(job, setup, &wrap, ctx.stock);
    ctx.part_top = None;
    // The clearance cylinder's tangent height, radial from the wrap cylinder.
    ctx.safe_z -= wrap.radius;
    refuse_workpiece_fixtures(job, setup)?;
    ctx.fixtures.clear();
    ctx.keep_down = false;
    Ok((ctx, wrap))
}

/// The box of the unrolled plane that the stock `stock` (workpiece frame) occupies: along the
/// axis its extent, `σ` over the whole turn, and `h` from the axis (`−r_w`) to its reach.
fn plane_stock(job: &Job, setup: usize, wrap: &Wrap, stock: Aabb3) -> Aabb3 {
    let u = wrap.axis.get();
    let corners = (0..8).map(|i| {
        Vec3::new(
            if i & 1 == 0 { stock.min.x } else { stock.max.x },
            if i & 2 == 0 { stock.min.y } else { stock.max.y },
            if i & 4 == 0 { stock.min.z } else { stock.max.z },
        ) - wrap.origin
    });
    let (mut x0, mut x1, mut reach) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
    for c in corners {
        let x = c.dot(u);
        x0 = x0.min(x);
        x1 = x1.max(x);
        reach = reach.max((c - u * x).length());
    }
    // A cylinder's box reaches its corners; the cylinder itself only its radius.
    if let Some(r) = stock_radius(job, setup) {
        reach = reach.min(r);
    }
    let half = m::PI * wrap.radius;
    Aabb3 {
        min: Vec3::new(x0, -half, -wrap.radius),
        max: Vec3::new(x1, half, reach - wrap.radius),
    }
}

/// A workpiece-frame fixture turns with the part, and the plane's strategies cannot see it
/// there: refused by name, never planned past. Machine-frame keep-outs are linking's and the
/// oracle's, as on any rotary setup.
fn refuse_workpiece_fixtures(job: &Job, setup: usize) -> Result<(), StrategyError> {
    if let Some(s) = job.setups.get(setup)
        && let Some((i, f)) = s
            .fixtures
            .iter()
            .enumerate()
            .find(|(_, f)| f.frame == pathcraft_job::FixtureFrame::Workpiece)
    {
        let name = if f.name.is_empty() {
            format!("fixture {i}")
        } else {
            format!("fixture `{}`", f.name)
        };
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("/setups/{setup}/fixtures/{i}"),
            format!(
                "{name} turns with the part, and a wrapped operation is planned on the unrolled \
                 plane, where it cannot be seen; a wrapped setup takes no workpiece-frame \
                 fixtures"
            ),
        ));
    }
    Ok(())
}

/// Laser operation `op` of setup `setup` resolved on the unrolled plane (module note,
/// "Lasers"), with the cylinder it is wrapped onto. The caller sets the drawing (`planar`) as
/// for any laser operation; `part_bbox` is [`LaserContext::from_job_on`]'s.
pub fn unrolled_laser_context(
    job: &Job,
    machine: &Machine,
    setup: usize,
    op: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<(LaserContext, Wrap), StrategyError> {
    let op_at = format!("/setups/{setup}/operations/{op}");
    let wrap = wrap_of(job, machine, setup, op).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op_at}/tool_axis"),
            "the operation is not wrapped onto a cylinder",
        )
    })??;
    // The operation as a fixed-axis one resolves the laser, the drawing's selection, the feed,
    // the stock in the workpiece frame and the clearance cylinder's tangent height. Its
    // `heights.top` is radial here, so it is read below, not as a height of that frame.
    let mut fixed = job.clone();
    let mut top = None;
    if let Some(o) = fixed
        .setups
        .get_mut(setup)
        .and_then(|s| s.operations.get_mut(op))
    {
        o.tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
        top = o.heights.top.take();
    }
    let mut ctx = LaserContext::from_job_on(&fixed, Some(machine), setup, op, part_bbox)?;
    ctx.tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
    ctx.stock = plane_stock(job, setup, &wrap, ctx.stock);
    ctx.safe_z -= wrap.radius;
    // The focus on the wrap cylinder unless `heights.top` moves it, radially.
    let focus = top.unwrap_or(0.0);
    let top_at = format!("{op_at}/heights/top");
    if !(focus.is_finite() && focus < ctx.safe_z) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            top_at,
            format!(
                "the focus height {focus} mm (radial, from the wrap cylinder of radius {} mm) \
                 must lie below the clearance cylinder, {:.3} mm above it",
                wrap.radius, ctx.safe_z
            ),
        ));
    }
    if focus < ctx.stock.min.z {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            top_at,
            format!(
                "the focus height {focus} mm (radial) lies below the rotary axis, {} mm under \
                 the wrap cylinder",
                wrap.radius
            ),
        ));
    }
    ctx.focus_z = focus;
    refuse_workpiece_fixtures(job, setup)?;
    ctx.fixtures.clear();
    Ok((ctx, wrap))
}

/// The radius of the setup's cylinder stock, if it is one.
fn stock_radius(job: &Job, setup: usize) -> Option<f64> {
    match job.setups.get(setup)?.stock.shape {
        StockShape::Cylinder { radius, .. } => Some(radius),
        _ => None,
    }
}

/// A wrapped operation's plan: its pose chains and the strategy's diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct WrappedPlan {
    pub toolpath: PoseToolpath,
    pub diagnostics: Vec<Diagnostic>,
}

/// Plans `kind` on the unrolled plane `ctx` ([`unrolled_context`], its drawing set) and maps
/// the result onto `wrap`'s cylinder, chording within `chord_tol` (mm; module note).
pub fn plan_wrapped(
    kind: &OpKind,
    ctx: &Context,
    wrap: &Wrap,
    chord_tol: f64,
) -> Result<WrappedPlan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let at = format!("{op}/tool_axis/wrapped");
    match kind {
        OpKind::Profile(_) | OpKind::Pocket(_) | OpKind::Drill(_) | OpKind::Engrave(_) => {}
        _ => {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                at,
                format!(
                    "`{}` is not wrapped onto a cylinder; profile, pocket, drill and engrave are",
                    kind.name()
                ),
            ));
        }
    }
    if !(chord_tol.is_finite() && chord_tol > 0.0) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            op,
            format!("the chord tolerance {chord_tol} mm must be finite and above 0"),
        ));
    }
    let mut ctx = ctx.clone();
    // The stock covers the drawing in σ, and a turn more on either side.
    if let Some(curves) = &ctx.planar {
        for c in curves {
            let b = c.bbox();
            ctx.stock.min.y = ctx.stock.min.y.min(b.min.y);
            ctx.stock.max.y = ctx.stock.max.y.max(b.max.y);
        }
        let d = ctx.tool.effective_diameter();
        ctx.planar = Some(around(
            curves,
            wrap,
            d,
            matches!(kind, OpKind::Pocket(_)),
            &at,
        )?);
    }
    let d = ctx.tool.effective_diameter();
    ctx.stock.min.y -= d;
    ctx.stock.max.y += d;
    let plan = crate::plan(kind, &ctx).map_err(on_the_plane)?;
    if !plan.toolpath.links.is_empty() {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/linking/retract"),
            "keep-down links are not wrapped onto a cylinder",
        ));
    }
    if plan.toolpath.chains.iter().any(|c| c.dwell.is_some()) {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/kind/drill/cycle/dwell"),
            "a dwell at a wrapped hole's bottom is not wrapped: a chain whose tool axis turns has \
             no dwell; drill without one",
        ));
    }
    if plan.toolpath.chains.iter().any(Chain::is_laser) {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/kind"),
            "a laser's chains burn at a power on each move, which a cutter's wrapping does \
             not carry onto the cylinder; a laser operation is planned with its own context",
        ));
    }
    // A drilled hole moves only along its tool axis: no move carries the footprint across the
    // axis, so its excess does not apply.
    if !matches!(kind, OpKind::Drill(_)) {
        footprint(&plan.toolpath.chains, wrap, d / 2.0, op)?;
    }
    let mut chains = Vec::with_capacity(plan.toolpath.chains.len());
    let mut points = 0usize;
    for (i, c) in plan.toolpath.chains.iter().enumerate() {
        let mapped = map_chain(c, wrap, chord_tol, &mut points)
            .map_err(|e| StrategyError::new(code::INVALID_VALUE, op, format!("chain {i}: {e}")))?;
        chains.push(mapped);
    }
    Ok(WrappedPlan {
        toolpath: PoseToolpath {
            chains,
            reorder: plan.toolpath.reorder,
        },
        diagnostics: plan
            .diagnostics
            .into_iter()
            .map(|d| diagnostic_on_cylinder(d, wrap))
            .collect(),
    })
}

/// Plans laser operation `kind` on the unrolled plane `ctx` ([`unrolled_laser_context`], its
/// drawing set) and maps the result onto `wrap`'s cylinder, each move keeping its beam power,
/// chording within `chord_tol` (mm; module note, "Lasers").
pub fn plan_wrapped_laser(
    kind: &OpKind,
    ctx: &LaserContext,
    wrap: &Wrap,
    chord_tol: f64,
) -> Result<WrappedPlan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let at = format!("{op}/tool_axis/wrapped");
    let margin = match kind {
        OpKind::LaserLine(l) => {
            if l.onto.is_some() {
                return Err(StrategyError::new(
                    code::UNSUPPORTED,
                    format!("{op}/kind/laser_line/onto"),
                    "a wrapped laser line is burnt on the wrap cylinder; projecting it onto a \
                     part (`onto`) is not implemented for a wrapped operation",
                ));
            }
            0.0
        }
        OpKind::LaserFill(f) => f.overscan,
        _ => {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                at,
                format!(
                    "`{}` is not a laser operation; it is wrapped by `plan_wrapped`",
                    kind.name()
                ),
            ));
        }
    };
    if !(chord_tol.is_finite() && chord_tol > 0.0) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            op,
            format!("the chord tolerance {chord_tol} mm must be finite and above 0"),
        ));
    }
    let mut ctx = ctx.clone();
    let spot = ctx.laser.spot_d;
    // The stock covers the drawing in σ and the beam's reach beyond it (spot and overscan).
    if let Some(curves) = &ctx.planar {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in curves {
            let b = c.bbox();
            lo = lo.min(b.min.y);
            hi = hi.max(b.max.y);
        }
        // A drawing that reaches round onto itself, the spot's width included, would burn
        // where it overlaps twice, as any curve or region beyond a whole turn, or two curves a
        // turn apart, would: refused by name, never burnt twice in silence. (A cutter's pocket
        // band is carried across its seam instead, `around`; a second burn darkens a line.)
        let turn = TURN * wrap.radius;
        let span = hi - lo;
        if hi >= lo && span + spot > turn {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "the drawing spans {span:.3} mm around the cylinder, and with the beam's \
                     {spot} mm spot it reaches {:.3} mm, more than the {turn:.3} mm \
                     circumference: the beam would burn where it reaches round onto itself \
                     twice; a wrapped laser drawing fits within one turn",
                    span + spot
                ),
            ));
        }
        ctx.stock.min.y = ctx.stock.min.y.min(lo);
        ctx.stock.max.y = ctx.stock.max.y.max(hi);
    }
    ctx.stock.min.y -= spot + margin;
    ctx.stock.max.y += spot + margin;
    let plan = crate::laser::plan(kind, &ctx).map_err(on_the_plane)?;
    if !plan.toolpath.links.is_empty() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            op,
            "a laser plan has no keep-down links",
        ));
    }
    let mut chains = Vec::with_capacity(plan.toolpath.chains.len());
    let mut points = 0usize;
    for (i, c) in plan.toolpath.chains.iter().enumerate() {
        let mapped = map_chain(c, wrap, chord_tol, &mut points)
            .map_err(|e| StrategyError::new(code::INVALID_VALUE, op, format!("chain {i}: {e}")))?;
        chains.push(mapped);
    }
    Ok(WrappedPlan {
        toolpath: PoseToolpath {
            chains,
            reorder: plan.toolpath.reorder,
        },
        diagnostics: plan
            .diagnostics
            .into_iter()
            .map(|d| diagnostic_on_cylinder(d, wrap))
            .collect(),
    })
}

/// What the plane's strategies say about places, in the frames callers read: an error's places
/// (`ErrorDetail::at`, a point of the workpiece frame's XY) have no such point on a cylinder,
/// so each is cleared and named in its message as a place on the unrolled plane.
fn on_the_plane(mut e: StrategyError) -> StrategyError {
    for d in &mut e.details {
        if let Some(p) = d.at.take() {
            d.message.push_str(&format!(
                " (at x {:.3}, σ {:.3} mm on the unrolled plane: x along the axis, σ around it)",
                p.x, p.y
            ));
        }
    }
    e
}

/// A diagnostic of the plane's strategy with its place (`Diagnostic::at`, a point of the
/// workpiece frame) mapped onto the cylinder. The places its message names in words are the
/// plane's, which every such message then says.
fn diagnostic_on_cylinder(mut d: Diagnostic, wrap: &Wrap) -> Diagnostic {
    d.at = d.at.and_then(|p| wrap.pose_at(p).ok().map(|q| q.pose.p));
    d.message.push_str(
        " (planned on the unrolled plane: places named here are x along the axis and σ around \
         it at the wrap radius)",
    );
    d
}

/// `ρ·asin(R/ρ) − R`: how much wider than the circle a radial tool of radius `R` cuts across the
/// axis at radius `ρ`; infinite where the tool is as wide as the cylinder.
fn footprint_excess(r: f64, rho: f64) -> f64 {
    if r >= rho || r.is_nan() || rho.is_nan() {
        return f64::INFINITY;
    }
    let s = r / rho;
    rho * m::atan2(s, (1.0 - s * s).sqrt()) - r
}

/// The footprint check (module note): the smallest radius the chains reach, and the largest
/// tool that fits there named in the error.
fn footprint(chains: &[Chain], wrap: &Wrap, r: f64, op: &str) -> Result<(), StrategyError> {
    let low = chains
        .iter()
        .flat_map(|c| c.points.iter())
        .map(|p| p.z)
        .fold(f64::INFINITY, f64::min);
    if !low.is_finite() {
        return Ok(());
    }
    let rho = wrap.radius + low;
    let excess = footprint_excess(r, rho);
    if excess <= FOOTPRINT_TOL {
        return Ok(());
    }
    // The excess grows with R: halve the bracket a fixed number of times (a bounded search on
    // a monotone function; the result only names the tool in the message).
    let (mut lo, mut hi) = (0.0f64, r.min(rho.max(0.0)));
    for _ in 0..64 {
        let mid = 0.5 * (lo + hi);
        if footprint_excess(mid, rho) <= FOOTPRINT_TOL {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let largest = (2.0 * lo * 100.0).floor() / 100.0;
    Err(StrategyError::new(
        code::INVALID_VALUE,
        format!("{op}/tool"),
        format!(
            "the tool (Ø{:.3} mm) cuts {excess:.4} mm wider across the axis than planned at the \
             radius {rho:.3} mm, more than {FOOTPRINT_TOL} mm; the largest tool that fits there \
             is Ø{largest:.2} mm",
            2.0 * r
        ),
    ))
}

/// The drawing's curves, a pocket's regions that run all the way round carried on across their
/// seam edges by `d` (module note). Such a region must be a band: a rectangle along the axes,
/// its `σ` extent the whole turn. Any other closed curve that spans it, and any such curve of
/// another kind (whose cut along the outline would cross the band at the seam), is
/// `unsupported`.
fn around(
    curves: &[pathcraft_geom::Polyline],
    wrap: &Wrap,
    d: f64,
    pocket: bool,
    at: &str,
) -> Result<Vec<pathcraft_geom::Polyline>, StrategyError> {
    let turn = TURN * wrap.radius;
    let tol = pathcraft_ir::ARC_RADIUS_TOL;
    let mut out = Vec::with_capacity(curves.len());
    for (i, c) in curves.iter().enumerate() {
        let b = c.bbox();
        let span = b.max.y - b.min.y;
        if !c.is_closed() || span < turn - tol {
            out.push(c.clone());
            continue;
        }
        let refuse = |why: &str| {
            StrategyError::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "contour {} runs {span:.3} mm around a cylinder of {turn:.3} mm                      circumference: {why}",
                    i + 1
                ),
            )
        };
        if span > turn + tol {
            return Err(refuse("more than all the way round"));
        }
        if !pocket {
            return Err(refuse(
                "only a pocket clears a region that runs all the way round; a cut along its \
                 outline would cross it at the seam",
            ));
        }
        let vs = c.vertices();
        let corner = |v: &pathcraft_geom::Vertex| {
            v.bulge == 0.0
                && ((v.p.x - b.min.x).abs() <= tol || (v.p.x - b.max.x).abs() <= tol)
                && ((v.p.y - b.min.y).abs() <= tol || (v.p.y - b.max.y).abs() <= tol)
        };
        if vs.len() != 4 || !vs.iter().all(corner) {
            return Err(refuse(
                "a region that runs all the way round is wrapped as a band, a rectangle along                  the axes",
            ));
        }
        let (lo, hi) = (b.min.y - d, b.max.y + d);
        let band = [(b.min.x, lo), (b.max.x, lo), (b.max.x, hi), (b.min.x, hi)]
            .map(|(x, y)| pathcraft_geom::Vertex::line(pathcraft_geom::Vec2::new(x, y)));
        // Keep the drawing's sense of the contour.
        let mut band = band.to_vec();
        if c.signed_area().is_some_and(|a| a < 0.0) {
            band.reverse();
        }
        out.push(pathcraft_geom::Polyline::new(band, true).map_err(|e| {
            StrategyError::new(code::INVALID_VALUE, at, format!("contour {}: {e}", i + 1))
        })?);
    }
    Ok(out)
}

/// One straight move of the plane from `a` to `b`, as pose-chain moves after `a`: the points
/// it ends at and their bends.
fn straight(
    a: Vec3,
    b: Vec3,
    wrap: &Wrap,
    tol: f64,
    cap: usize,
) -> Result<Vec<(Vec3, PoseBend)>, String> {
    let r_w = wrap.radius;
    let (ds, dh) = (b.y - a.y, b.z - a.z);
    let turn = ds / r_w;
    // No piece turns half a turn or more, so its ends differ and its way round is plain. A
    // turn within round-off below a whole number of half turns (σ a whole turn of `r_w`, as
    // a product and a quotient give it) counts as that number.
    let halves = (turn.abs() / m::PI * (1.0 + 1e-9)).floor() + 1.0;
    let n = if dh == 0.0 || ds == 0.0 {
        halves
    } else {
        let rho = r_w + a.z.max(b.z);
        let bound = (turn * turn * rho + 2.0 * turn.abs() * dh.abs()) / 8.0;
        halves.max((bound / tol).sqrt().ceil())
    };
    if !(n.is_finite() && n >= 1.0 && n <= cap as f64) {
        return Err(format!(
            "a move from {a} to {b} on the unrolled plane needs {n} pieces on the cylinder, more \
             than the {cap} points left of the toolpath's {} (adaptive::MAX_POINTS)",
            crate::adaptive::MAX_POINTS
        ));
    }
    // A whole number within the points' cap, so the conversion is exact.
    let n = n as usize;
    // A piece whose turn is so small that its arc's ends would coincide across the axis (σ
    // differing by the round-off of an offset, where the drawing's move runs along the axis)
    // is the straight move between them: it leaves the helix by the chord's sagitta, `c²/(8ρ)`
    // for a chord `c` of at most twice `ARC_RADIUS_TOL`, far below any tolerance. The chord is
    // one piece's, each under half a turn: the whole move's closes after a whole turn.
    let rho = r_w + a.z;
    let across = 2.0 * rho.abs() * m::sin(turn.abs() / n as f64 / 2.0).abs();
    let bend = if dh == 0.0 && ds != 0.0 && across > 2.0 * pathcraft_ir::ARC_RADIUS_TOL {
        PoseBend::Arc {
            center: wrap.origin,
            normal: wrap.axis,
            // A positive σ turns the point clockwise about u (R_u(−σ/r_w)).
            ccw: ds < 0.0,
        }
    } else {
        PoseBend::Straight
    };
    Ok((1..=n)
        .map(|k| {
            let t = k as f64 / n as f64;
            let q = if k == n { b } else { a + (b - a) * t };
            (q, bend)
        })
        .collect())
}

/// An arc of the plane from `a` to `b` about `center` (its sense `ccw`, seen from +h), as chords
/// of the plane whose sagitta keeps within `tol` on the cylinder.
fn arc_chords(
    a: Vec3,
    b: Vec3,
    center: Vec3,
    ccw: bool,
    wrap: &Wrap,
    tol: f64,
    cap: usize,
) -> Result<Vec<Vec3>, String> {
    let (u0x, u0y) = (a.x - center.x, a.y - center.y);
    let (u1x, u1y) = (b.x - center.x, b.y - center.y);
    let rho = (u0x * u0x + u0y * u0y).sqrt();
    let a0 = m::atan2(u0y, u0x);
    let a1 = m::atan2(u1y, u1x);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let full = (dx * dx + dy * dy).sqrt() <= pathcraft_ir::ARC_RADIUS_TOL;
    let sweep = if full {
        TURN
    } else if ccw {
        (a1 - a0).rem_euclid(TURN)
    } else {
        (a0 - a1).rem_euclid(TURN)
    };
    // The map stretches σ by (r_w + h)/r_w: the chords keep within tol after it.
    let h = a.z.max(b.z);
    let stretch = ((wrap.radius + h) / wrap.radius).max(1.0);
    let t = tol / stretch;
    let n = if rho <= t {
        1.0
    } else {
        let step = 2.0 * m::acos(1.0 - t / rho);
        (sweep / step).ceil().max(1.0)
    };
    if !(n.is_finite() && n <= cap as f64) {
        return Err(format!(
            "an arc of radius {rho} mm on the unrolled plane needs {n} chords, more than the \
             {cap} points left of the toolpath's {} (adaptive::MAX_POINTS)",
            crate::adaptive::MAX_POINTS
        ));
    }
    let n = n as usize;
    let sign = if ccw { 1.0 } else { -1.0 };
    Ok((1..=n)
        .map(|k| {
            if k == n {
                return b;
            }
            let f = k as f64 / n as f64;
            let ang = a0 + sign * sweep * f;
            Vec3::new(
                center.x + rho * m::cos(ang),
                center.y + rho * m::sin(ang),
                a.z + (b.z - a.z) * f,
            )
        })
        .collect())
}

/// A chain of the plane mapped onto the cylinder (module note).
/// The points of a wrapped toolpath are capped at [`crate::adaptive::MAX_POINTS`] in all:
/// `used` counts them over the chains, and a piece count past what is left is an error before
/// anything is allocated for it.
fn map_chain(c: &Chain, wrap: &Wrap, tol: f64, used: &mut usize) -> Result<PoseChain, String> {
    if c.dwell.is_some() {
        return Err("a dwell at a wrapped hole's bottom is not wrapped".into());
    }
    if !c.bends_fit() || !c.feed_scale_fits() || !c.power_fits() {
        return Err("its bends, feed scales or beam powers do not fit its moves".into());
    }
    let Some(&first) = c.points.first() else {
        return Err("it has no points".into());
    };
    let cap = crate::adaptive::MAX_POINTS;
    let left = |used: usize| cap.saturating_sub(used);
    *used = used.saturating_add(1);
    if *used > cap {
        return Err(format!("the wrapped toolpath needs more than {cap} points"));
    }
    let mut points = vec![wrap.pose_at(first)?];
    let mut bends = Vec::new();
    let mut scales = Vec::new();
    let mut powers = Vec::new();
    for (k, pair) in c.points.windows(2).enumerate() {
        let [a, b] = pair else { continue };
        let (a, b) = (*a, *b);
        let scale = c.feed_scale(k);
        let pieces = match c.bend(k) {
            Bend::Straight => straight(a, b, wrap, tol, left(*used))?,
            Bend::Arc { center, ccw } => {
                // Chords on the plane, then each chord onto the cylinder; each gets half where
                // both chord.
                let both = b.z != a.z;
                let t = if both { tol / 2.0 } else { tol };
                let chords = arc_chords(a, b, center, ccw, wrap, t, left(*used))?;
                let mut out = Vec::new();
                let mut from = a;
                for q in chords {
                    out.extend(straight(
                        from,
                        q,
                        wrap,
                        t,
                        left(used.saturating_add(out.len())),
                    )?);
                    from = q;
                }
                out
            }
        };
        *used = used.saturating_add(pieces.len());
        if *used > cap {
            return Err(format!("the wrapped toolpath needs more than {cap} points"));
        }
        for (q, bend) in pieces {
            points.push(wrap.pose_at(q)?);
            bends.push(bend);
            if !c.feed_scale.is_empty() {
                scales.push(scale);
            }
            // Every piece of a laser's move burns at the move's power.
            if let Some(&p) = c.power.get(k) {
                powers.push(p);
            }
        }
    }
    Ok(PoseChain {
        points,
        bends,
        feed_scale: scales,
        group: c.group,
        material_above: Some(c.material_top - first.z),
        waste: c.waste,
        lead_room: c.lead_room,
        line_room: c.line_room,
        power: powers,
    })
}

#[cfg(test)]
mod tests;
