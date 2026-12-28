//! Thread milling (`thread`): an ISO metric thread cut with a thread mill at every selected full
//! circle of a 2D drawing, inside a drilled hole or around a boss.
//!
//! Source: ISO 68-1 (ISO general purpose screw threads, basic profile), in our own words, and
//! the geometry of the circular helix. The basic profile is built on a fundamental triangle of
//! height H = (√3/2)·P for the pitch P, with flanks at 30° to the plane normal to the axis; the
//! major diameter D cuts the triangle's outer tip off H/8 short of it (a flat of P/8), the minor
//! diameter D₁ = D − 2·(5/8)·H its inner tip H/4 short (a flat of P/4), and the pitch diameter
//! D₂ = D − 2·(3/8)·H lies where the flanks are half a pitch apart. A nut's root lies on D, its
//! crest on D₁; a bolt's crest on D, its root on D₁. Every value here comes from these formulas,
//! none from a table.
//!
//! **The tooth on the profile.** A thread mill's tooth (`pathcraft_tool::ThreadForm`) has the
//! profile's 60° flanks, so its flanks lie on the thread's when the tooth's virtual sharp tip,
//! e/t beyond its crest (e the flank's axial distance from the tooth's centre plane at the
//! crest radius, t = tan 30°), lies on the fundamental triangle's tip: H/8 outside D/2 for a
//! nut, H/4 inside D₁/2 for a bolt. The tool's centre then runs on a circle of radius
//! c = D/2 + H/8 − e/t − R around the hole's axis (R the tooth's crest radius), or
//! c = D₁/2 − H/4 + e/t + R around the boss's. A crest whose flat or rounding is too wide for
//! the pitch would stop short of the nut's root (e/t > H/8) or the bolt's (e/t > H/4) and leave
//! material the mating part's crest needs: an error. One narrower than the root's flat (P/8 on
//! a nut, P/4 on a bolt; e/t < H/8 or H/4) reaches past the basic root, which is allowed down
//! to the deepest root (D116 (c), [`deepest_root_d`]): a nut's root up to the fundamental
//! triangle's tip H/8 past D (ISO 965-1 sets no maximum for D), so any crest; a bolt's down to
//! d₃ = D₁ − H/6, the root of ISO 965-1's rounded design profile, so e/t ≥ H/6 (a flat crest
//! of at least P/6). Past it the crest is an error at the tool. The neck, and a multi-form
//! tool's roots between its teeth, must stay clear of the thread's crests on D₁ (nut) or D
//! (bolt) and of a hole or boss drawn within the size fit beyond them; a multi-form tool's
//! teeth must stand one pitch apart.
//!
//! **The helix.** Each radial pass is one helical cut on its circle c, one turn per pitch:
//! right-handed when it turns counter-clockwise (seen from +Z) while rising. With the spindle
//! turning clockwise, climb milling runs counter-clockwise inside a hole and clockwise around a
//! boss; so a pass turns counter-clockwise exactly when (inside) equals (climb), and rises
//! exactly when (counter-clockwise) equals (right-handed). The tooth's centre planes sweep from
//! the lowest tooth's to the thread's top (`heights.top`, default the stock top), at least one
//! full turn (a multi-form tool covers the length of its teeth in that turn, its shorter
//! climb). The thread's profile is whole up to its top at every angle, so the grooves centred
//! above the top reach below it: the top tooth's centre plane runs on to half a pitch above the
//! top, cutting them at full depth, and the last cut is in air. The top must therefore have air
//! above it (`heights.top` at or above the stock top); a top below the stock top is
//! `unsupported` (roadmap, Open): there the helix would have to stop with its groove below the
//! top and leave radially, as at the bottom. The passes split the radial depth evenly, from the tool's crest on the hole or boss
//! to the full depth.
//!
//! **Leads.** A pass's helix runs at full depth from the bottom, where the tip passes
//! `heights.bottom` on the +X half-plane (the phase anchor), so it cuts the thread's lowest
//! turn from there. At that end the pass enters (or leaves) straight and level along +X: inside
//! a hole from (back to) the hole's axis, around a boss from (back to) a point beyond it. A
//! lead tangent to the helix there would have to start a fraction of a turn back along the
//! helix, below `heights.bottom`. At the top the pass leaves (or enters) on a half circle
//! tangent to the helix, rising or falling at the helix's own slope P/(2πc), so the tooth meets
//! the flanks on the helix and its steepest descent is the helix's lead angle: inside a hole of
//! radius c/2 to (from) the axis in the helix's turning sense, around a boss to (from) a point
//! outside it, against it. Each chain then leaves straight up along the axis to the stock top
//! at feed (`feed_out`), inside the hole or beside the boss.
//!
//! **What the operation assumes.** The hole is drilled (or the boss stands free) down to the
//! lowest point of the tool, `heights.bottom`, which the operations before it must leave: the
//! chains enter without plunging into material, and the verifier checks the tool against the
//! stock it meets. The tool's spindle turns clockwise.

use crate::Bend;
use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::Strategy;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::feed_out;
use crate::fixed_axis;
use crate::planar;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::CutDirection;
use pathcraft_job::Thread;
use pathcraft_job::ThreadHand;
use pathcraft_job::ThreadSide;
use pathcraft_tool::ThreadForm;

/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_HOLES: usize = 100_000;
/// The most helix turns of one pass.
pub const MAX_TURNS: f64 = 10_000.0;
/// The most points of the whole operation.
pub const MAX_POINTS: usize = 2_000_000;
/// How far (mm) a drawn hole may be narrower than the minor diameter, or a boss wider than the
/// major diameter, and still be taken for it: a drawing's rounding, not a different size.
pub const SIZE_FIT: f64 = 0.01;
/// How far (mm) below the stock top the thread's top may lie and still count as having air
/// above it.
const TOP_AIR: f64 = 1e-9;

/// How far a nut's root may lie past the major diameter D, on the radius, as a fraction of H
/// (D116 (c)): ISO 965-1 sets no maximum for a nut's major diameter, and the flanks, run on,
/// meet at the fundamental triangle's tip H/8 past D; a cut past that tip would take the flanks
/// themselves.
pub const NUT_ROOT_PAST_D: f64 = 1.0 / 8.0;

/// How far a bolt's root may lie below the minor diameter D₁, on the radius, as a fraction of H
/// (D116 (c)): down to d₃ = D₁ − H/6, the root of ISO 965-1's design profile of a bolt with its
/// root rounded, so H/12 on the radius.
pub const BOLT_ROOT_BELOW_D1: f64 = 1.0 / 12.0;

/// The deepest root a thread of `profile` may have on `side` (D116 (c)), as a diameter: past D
/// by [`NUT_ROOT_PAST_D`]·H on the radius in a nut, below D₁ by [`BOLT_ROOT_BELOW_D1`]·H on a
/// bolt.
pub fn deepest_root_d(profile: &IsoProfile, side: ThreadSide) -> f64 {
    match side {
        ThreadSide::Internal => profile.major_d + 2.0 * NUT_ROOT_PAST_D * profile.h,
        ThreadSide::External => profile.minor_d - 2.0 * BOLT_ROOT_BELOW_D1 * profile.h,
    }
}

/// The room (mm) between the boss and the tool's crest where an outside lead starts.
pub const LEAD_CLEARANCE: f64 = 0.5;
/// The form angle (degrees) of an ISO metric thread, and how far a tool's may differ from it.
pub const ISO_FORM_ANGLE: f64 = 60.0;
const ANGLE_TOL: f64 = 1e-6;
/// How far (mm) a multi-form tool's pitch may differ from the thread's.
pub const PITCH_TOL: f64 = 1e-6;

/// The ISO 68-1 basic profile of a thread of major diameter `major_d` and pitch `pitch`
/// (module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IsoProfile {
    /// D.
    pub major_d: f64,
    /// P.
    pub pitch: f64,
    /// H = (√3/2)·P, the fundamental triangle's height.
    pub h: f64,
    /// D₂ = D − (3/4)·H.
    pub pitch_d: f64,
    /// D₁ = D − (5/4)·H.
    pub minor_d: f64,
}

impl IsoProfile {
    pub fn new(major_d: f64, pitch: f64) -> IsoProfile {
        let h = 3f64.sqrt() / 2.0 * pitch;
        IsoProfile {
            major_d,
            pitch,
            h,
            pitch_d: major_d - 0.75 * h,
            minor_d: major_d - 1.25 * h,
        }
    }

    /// The radius (mm, from the thread's axis) of the fundamental triangle's tip the tooth's
    /// virtual sharp tip is put on: H/8 outside D/2 for a nut, H/4 inside D₁/2 for a bolt.
    pub fn apex_radius(&self, side: ThreadSide) -> f64 {
        match side {
            ThreadSide::Internal => self.major_d / 2.0 + self.h / 8.0,
            ThreadSide::External => self.minor_d / 2.0 - self.h / 4.0,
        }
    }
}

/// The circle the tool's centre runs on at the thread's full depth (module docs): `c` from the
/// thread's axis, for a tooth whose virtual tip lies `tip_beyond` = e/t beyond its crest radius
/// `crest_r`.
pub fn full_depth_radius(
    profile: &IsoProfile,
    side: ThreadSide,
    crest_r: f64,
    tip_beyond: f64,
) -> f64 {
    match side {
        ThreadSide::Internal => profile.apex_radius(side) - tip_beyond - crest_r,
        ThreadSide::External => profile.apex_radius(side) + tip_beyond + crest_r,
    }
}

/// Whether a pass turns counter-clockwise seen from +Z, and whether it rises (module docs).
pub fn sense(side: ThreadSide, hand: ThreadHand, direction: CutDirection) -> (bool, bool) {
    let ccw = (side == ThreadSide::Internal) == (direction == CutDirection::Climb);
    let rises = ccw == (hand == ThreadHand::Right);
    (ccw, rises)
}

/// A thread's target on a 3D part's faces (D139, architecture §3 "A thread's faces"), in the
/// workpiece frame: the cylinder the selected faces lie on (`pathcraft_mesh::cylinder::fit`),
/// and the heights the thread runs between, the job's or the faces' extent along the axis. The
/// engine builds it after checking it (`engine::faces::thread_target`: one cylinder, about +Z,
/// on the operation's side, the heights within the faces); the strategy reads it as it reads a
/// drawing's circle, the cylinder's diameter as the drawn one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadOnFaces {
    pub cylinder: pathcraft_mesh::cylinder::Cylinder,
    /// `heights.bottom`, or the faces' lowest point along the axis.
    pub bottom: f64,
    /// `heights.top`, or the faces' highest point along the axis.
    pub top: f64,
}

/// The thread's bottom (if any) and top: the faces' on a 3D part (D139), else `heights.bottom`
/// and `heights.top` (default the stock top).
fn bottom_top(ctx: &Context) -> (Option<f64>, f64) {
    match &ctx.thread_faces {
        Some(f) => (Some(f.bottom), f.top),
        None => (
            ctx.heights.bottom,
            ctx.heights.top.unwrap_or(ctx.stock.max.z),
        ),
    }
}

/// One hole or boss: its curve index, how messages name it, its centre and drawn diameter.
struct Circle {
    index: usize,
    name: String,
    x: f64,
    y: f64,
    d: f64,
}

/// The selected full circles, filtered by `diameters`, with diagnostics for the rest.
fn circles(t: &Thread, ctx: &Context) -> Result<(Vec<Circle>, Vec<Diagnostic>), StrategyError> {
    let op = ctx.op_pointer.as_str();
    // On a 3D part's faces (D139): the one cylinder they lie on, as a circle at its axis (curve
    // index 0: the selection's one target), which must be +Z (rule 7; the engine refuses any
    // other first). A `diameters` range that excludes it is an error.
    if let Some(f) = &ctx.thread_faces {
        let c = f.cylinder;
        let axis = c.axis.get();
        if axis.z < m::cos(pathcraft_mesh::cylinder::ANGLE_TOL) {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{op}/geometry/select/faces"),
                format!(
                    "the faces lie on a cylinder about ({:.6}, {:.6}, {:.6}); threads are cut \
                     about +Z only",
                    axis.x, axis.y, axis.z
                ),
            ));
        }
        let d = c.diameter;
        // The faces name one cylinder: a range that excludes it contradicts the selection, so
        // it is an error, not an empty plan.
        if let Some([lo, hi]) = t.diameters
            && (d < lo - 1e-9 || d > hi + 1e-9)
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/kind/thread/diameters"),
                format!(
                    "the selected faces' cylinder has diameter {d:.4} mm, outside `diameters` \
                     [{lo}, {hi}] mm; widen the range or remove it"
                ),
            ));
        }
        return Ok((
            vec![Circle {
                index: 0,
                name: "the selected faces' cylinder".to_owned(),
                x: c.base.x,
                y: c.base.y,
                d,
            }],
            Vec::new(),
        ));
    }
    let select = &ctx.select;
    let curves = planar::selected_curves(ctx, select)?;
    let explicit = !matches!(select, pathcraft_job::Selection::All);
    let mut found = Vec::new();
    let mut not_circles = Vec::new();
    let mut filtered = Vec::new();
    for (i, c) in curves {
        match planar::circle(c) {
            None => not_circles.push(i),
            Some((p, d)) => match t.diameters {
                Some([lo, hi]) if d < lo - 1e-9 || d > hi + 1e-9 => filtered.push(i),
                _ => found.push(Circle {
                    index: i,
                    name: format!("curve {i}"),
                    x: p.x,
                    y: p.y,
                    d,
                }),
            },
        }
    }
    let list = |v: &[usize]| {
        v.iter()
            .take(10)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ")
            + if v.len() > 10 { ", …" } else { "" }
    };
    let mut diags = Vec::new();
    if !not_circles.is_empty() {
        diags.push(Diagnostic {
            severity: if explicit {
                Severity::Warning
            } else {
                Severity::Info
            },
            code: code::NOT_THREADED,
            pointer: format!("{op}/geometry/select"),
            message: format!(
                "{} curves are not full circles and are not threaded: {}",
                not_circles.len(),
                list(&not_circles)
            ),
            at: None,
        });
    }
    if !filtered.is_empty() {
        diags.push(Diagnostic {
            severity: Severity::Info,
            code: code::NOT_THREADED,
            pointer: format!("{op}/kind/thread/diameters"),
            message: format!(
                "{} circles are outside the diameter range and are not threaded: {}",
                filtered.len(),
                list(&filtered)
            ),
            at: None,
        });
    }
    if found.len() > MAX_HOLES {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/geometry/select"),
            format!("more than {MAX_HOLES} holes or bosses"),
        ));
    }
    Ok((found, diags))
}

/// What one plan needs of the tool: its form and the radii it is checked with.
struct Mill {
    form: ThreadForm,
    /// R.
    crest_r: f64,
    /// e/t: the virtual tip's distance beyond the crest.
    tip_beyond: f64,
    /// The radius between the tool's teeth (its core's for a single-form tool).
    root_r: f64,
    shank_r: f64,
}

impl Mill {
    fn of(ctx: &Context, profile: &IsoProfile) -> Result<Mill, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let at = format!("{op}/tool");
        let tool = &ctx.tool;
        let pathcraft_tool::Cutter::ThreadMill {
            form_angle, pitch, ..
        } = tool.cutter
        else {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "thread milling cuts with a thread mill: tool T{} ({}) is a {}",
                    tool.number,
                    tool.name,
                    tool.cutter.kind_name()
                ),
            ));
        };
        let Some(form) = tool.cutter.thread_form() else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "tool T{} ({}) is no thread mill's shape (see the tool's validation)",
                    tool.number, tool.name
                ),
            ));
        };
        if (form_angle - ISO_FORM_ANGLE).abs() > ANGLE_TOL {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "an ISO metric thread has {ISO_FORM_ANGLE}° flanks; the teeth of tool T{} \
                     ({}) have {form_angle}°",
                    tool.number, tool.name
                ),
            ));
        }
        if let Some(p) = pitch
            && (p - profile.pitch).abs() > PITCH_TOL
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "the teeth of tool T{} ({}) stand {p} mm apart, and the thread's pitch is \
                     {} mm: a multi-form thread mill cuts its own pitch only",
                    tool.number, tool.name, profile.pitch
                ),
            ));
        }
        let crest_r = form.crest_radius();
        let t = form.tan_half_angle();
        // e: the lowest crest's centre plane less the lower flank's rise to the crest.
        let e = form.crest_height(0) - (crest_r - form.neck_radius()) * t;
        let tip_beyond = e / t;
        let root_r = if form.teeth() > 1 {
            let mid = (form.crest_height(0) + form.crest_height(1)) / 2.0;
            form.section_radius(mid).unwrap_or(crest_r)
        } else {
            form.neck_radius()
        };
        Ok(Mill {
            form,
            crest_r,
            tip_beyond,
            root_r,
            shank_r: tool.shank_d / 2.0,
        })
    }
}

/// A chain under construction: points, their bends and their feed factors.
#[derive(Default)]
struct Path {
    points: Vec<Vec3>,
    bends: Vec<Bend>,
    feed_scale: Vec<f64>,
}

impl Path {
    fn arc(&mut self, to: Vec3, cx: f64, cy: f64, ccw: bool, scale: f64) {
        self.points.push(to);
        self.bends.push(Bend::Arc {
            center: Vec3::new(cx, cy, to.z),
            ccw,
        });
        self.feed_scale.push(scale);
    }
}

/// One thread an operation cuts, by the strategy's own reading of the contract of
/// architecture §3 `thread` (the verifier is given the reference's, which an engine test holds
/// equal to this one; oracle.md §2c item 4): the
/// ISO 68-1 thread of the job's `major_d`, `pitch`, `hand` and `side` about the axis through
/// `point` along `axis`, from `z_lo` to `z_hi` (heights along the axis), in the workpiece frame.
/// The axis is the tool axis, +Z, the only one the operation plans (any other is
/// `unsupported_axis_mode`), so `point` is where the axis meets the plane z = 0. `phase_z` is the
/// height at which the middle of the minor-diameter flat lies on the +X half-plane: the
/// operation's phase anchor (every pass's tip passes `heights.bottom`, modulo P, at angle 0)
/// carried to the tooth's centre plane, the groove's centre: half a pitch away from the flat
/// in a nut, on it in a bolt. `z_lo` lies half a pitch below the lowest tooth's centre plane
/// with the tip at `heights.bottom` (the thread's runout below its last full groove), `z_hi`
/// at `heights.top`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadTarget {
    /// The curve the thread is cut at.
    pub curve: usize,
    pub point: Vec3,
    pub axis: Vec3,
    pub major_d: f64,
    pub pitch: f64,
    /// The crest's diameter (mm): the drawn circle's, within the basic profile's (D116):
    /// `min(D, drawn)` around a boss, `max(D₁, drawn)` in a hole. The roots are the basic
    /// profile's; a blank made to its tolerance class ends the crest early, and the toolpath
    /// is the same (the passes already start at the drawn wall).
    pub crest_d: f64,
    /// The deepest root's diameter (mm), [`deepest_root_d`] (D116 (c)).
    pub root_d: f64,
    pub hand: ThreadHand,
    pub side: ThreadSide,
    pub z_lo: f64,
    pub z_hi: f64,
    pub phase_z: f64,
}

/// The threads the operation `t` cuts ([`ThreadTarget`]), one per circle it threads, after
/// every check of [`Strategy::plan`] (an operation that does not plan has none).
pub fn targets(t: &Thread, ctx: &Context) -> Result<Vec<ThreadTarget>, StrategyError> {
    t.targets_of(ctx)
}

trait Targets {
    fn targets_of(&self, ctx: &Context) -> Result<Vec<ThreadTarget>, StrategyError>;
}

impl Targets for Thread {
    fn targets_of(&self, ctx: &Context) -> Result<Vec<ThreadTarget>, StrategyError> {
        self.plan(ctx)?;
        let profile = IsoProfile::new(self.major_d, self.pitch);
        let mill = Mill::of(ctx, &profile)?;
        let p = self.pitch;
        let (bottom, top) = bottom_top(ctx);
        let Some(bottom) = bottom else {
            return Ok(Vec::new());
        };
        let c0 = mill.form.crest_height(0);
        let phase_z = match self.side {
            ThreadSide::Internal => bottom + c0 + p / 2.0,
            ThreadSide::External => bottom + c0,
        };
        let (found, _) = circles(self, ctx)?;
        Ok(found
            .iter()
            .map(|c| ThreadTarget {
                curve: c.index,
                point: Vec3::new(c.x, c.y, 0.0),
                axis: Vec3::new(0.0, 0.0, 1.0),
                major_d: self.major_d,
                pitch: p,
                crest_d: match self.side {
                    ThreadSide::Internal => c.d.max(profile.minor_d),
                    ThreadSide::External => c.d.min(profile.major_d),
                },
                root_d: deepest_root_d(&profile, self.side),
                hand: self.hand,
                side: self.side,
                z_lo: bottom + c0 - p / 2.0,
                z_hi: top,
                phase_z,
            })
            .collect())
    }
}

/// A thread's ring seen along the axis: its centre's x and y and its inner and outer radius (mm).
pub(crate) type Ring = (f64, f64, f64, f64);

/// The ring each thread of `t` occupies seen along the axis (`area::cut_area`, M5.45): its
/// centre and its inner and outer radius, one per circle it threads, and the plan's
/// diagnostics (the curves it leaves). An internal thread is cut from the drilled hole's wall
/// out to the major diameter, an external one from the boss's wall in to the minor diameter.
/// A circle within the size fit of the other limit (so that ring would be empty) shows the
/// basic profile's whole ring, minor to major diameter. Every error is [`Strategy::plan`]'s,
/// so the area is shown only for a thread that plans.
pub(crate) fn rings(
    t: &Thread,
    ctx: &Context,
) -> Result<(Vec<Ring>, Vec<Diagnostic>), StrategyError> {
    let plan = t.plan(ctx)?;
    let profile = IsoProfile::new(t.major_d, t.pitch);
    let (found, _) = circles(t, ctx)?;
    let (minor, major) = (profile.minor_d / 2.0, profile.major_d / 2.0);
    let rings = found
        .iter()
        .map(|c| {
            let (lo, hi) = match t.side {
                ThreadSide::Internal => (c.d / 2.0, major),
                ThreadSide::External => (minor, c.d / 2.0),
            };
            let (lo, hi) = if hi > lo { (lo, hi) } else { (minor, major) };
            (c.x, c.y, lo, hi)
        })
        .collect();
    Ok((rings, plan.diagnostics))
}

/// The angle (radians from +X) where a pass starts whose tip starts `above` mm above the phase
/// anchor and moves along the axis by `sense` × P per counter-clockwise turn (+1 for a
/// right-handed helix): the tip passes the anchor's height, modulo P, at angle 0.
pub fn start_angle(above: f64, pitch: f64, sense: f64) -> f64 {
    let frac = (above / pitch).rem_euclid(1.0);
    sense * 2.0 * std::f64::consts::PI * frac
}

/// The point at angle `phi` (radians from +X) on the circle of radius `r` about (`cx`, `cy`),
/// at height `z`.
fn on_circle(cx: f64, cy: f64, r: f64, phi: f64, z: f64) -> Vec3 {
    Vec3::new(cx + r * m::cos(phi), cy + r * m::sin(phi), z)
}

/// A half-circle lead tangent to the helix at angle `phi` and height `z` (the helix's start
/// when `entering`, its end otherwise), at the helix's slope: inside a hole from or back to the
/// axis in the helix's sense, around a boss from or back to a point beyond it, against the
/// helix's sense. It lies above the helix's end (`dir` is +1 for a rising helix), so it is only
/// used at the thread's top.
#[allow(clippy::too_many_arguments)]
fn lead_arc(
    path: &mut Path,
    side: ThreadSide,
    ox: f64,
    oy: f64,
    c: f64,
    lead_r: f64,
    phi: f64,
    z: f64,
    dz_lead: f64,
    dir: f64,
    turn: f64,
    ccw: bool,
    scale: f64,
    entering: bool,
) {
    let (ux, uy) = (m::cos(phi), m::sin(phi));
    // The far end's height: before the start of a descending helix, after the end of a rising
    // one, so above the helix either way.
    let (z_far, z_mid) = if entering {
        (z - dir * dz_lead, z - dir * dz_lead / 2.0)
    } else {
        (z + dir * dz_lead, z + dir * dz_lead / 2.0)
    };
    // The middle of the half circle lies a quarter turn back from the helix's start (in the
    // helix's sense) or on from its end.
    let back = if entering { -turn } else { turn };
    match side {
        ThreadSide::Internal => {
            let (mx, my) = (ox + lead_r * ux, oy + lead_r * uy);
            let mid = on_circle(
                mx,
                my,
                lead_r,
                phi + back * std::f64::consts::FRAC_PI_2,
                z_mid,
            );
            let axis = Vec3::new(ox, oy, z_far);
            if entering {
                path.points.push(axis);
                path.arc(mid, mx, my, ccw, scale);
                path.arc(on_circle(ox, oy, c, phi, z), mx, my, ccw, scale);
            } else {
                path.arc(mid, mx, my, ccw, scale);
                path.arc(axis, mx, my, ccw, scale);
            }
        }
        ThreadSide::External => {
            let (mx, my) = (ox + (c + lead_r) * ux, oy + (c + lead_r) * uy);
            let mid_phi = if entering {
                phi + back * std::f64::consts::FRAC_PI_2
            } else {
                phi + std::f64::consts::PI - turn * std::f64::consts::FRAC_PI_2
            };
            let mid = on_circle(mx, my, lead_r, mid_phi, z_mid);
            let far = Vec3::new(
                ox + (c + 2.0 * lead_r) * ux,
                oy + (c + 2.0 * lead_r) * uy,
                z_far,
            );
            if entering {
                path.points.push(far);
                path.arc(mid, mx, my, !ccw, scale);
                path.arc(on_circle(ox, oy, c, phi, z), mx, my, !ccw, scale);
            } else {
                path.arc(mid, mx, my, !ccw, scale);
                path.arc(far, mx, my, !ccw, scale);
            }
        }
    }
}

impl Strategy for Thread {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let ka = "/kind/thread";
        if !(self.major_d.is_finite() && self.major_d > 0.0) {
            return err(
                code::INVALID_VALUE,
                &format!("{ka}/major_d"),
                format!("must be a finite number above 0, is {}", self.major_d),
            );
        }
        if !(self.pitch.is_finite() && self.pitch > 0.0 && self.pitch < self.major_d) {
            return err(
                code::INVALID_VALUE,
                &format!("{ka}/pitch"),
                format!(
                    "must be a finite number above 0 and below the major diameter, is {}",
                    self.pitch
                ),
            );
        }
        if !(1..=pathcraft_job::MAX_THREAD_PASSES).contains(&self.passes) {
            return err(
                code::INVALID_VALUE,
                &format!("{ka}/passes"),
                format!(
                    "must be 1 to {}, is {}",
                    pathcraft_job::MAX_THREAD_PASSES,
                    self.passes
                ),
            );
        }
        let profile = IsoProfile::new(self.major_d, self.pitch);
        let mill = Mill::of(ctx, &profile)?;
        let side = self.side;
        let r = mill.crest_r;
        let p = profile.pitch;
        let c_full = full_depth_radius(&profile, side, r, mill.tip_beyond);
        let tool_desc = || format!("tool T{} ({})", ctx.tool.number, ctx.tool.name);
        // The crest must reach the mating part's crest: the nut's root, the bolt's root.
        let (reach, root_name) = match side {
            ThreadSide::Internal => (profile.h / 8.0, "the major diameter (the nut's root)"),
            ThreadSide::External => (profile.h / 4.0, "the minor diameter (the bolt's root)"),
        };
        if mill.tip_beyond > reach + 1e-9 {
            return err(
                code::INVALID_VALUE,
                "/tool",
                format!(
                    "the teeth of {} are too wide at the crest for a pitch of {p} mm: with their \
                     flanks on the thread's, the crest stops {:.4} mm short of {root_name}",
                    tool_desc(),
                    mill.tip_beyond - reach
                ),
            );
        }
        // Nor may it reach past the deepest root (D116 (c)): with its flanks on the thread's, a
        // crest narrower than the mating root's flat (P/8 for a nut, P/4 for a bolt) or rounded
        // tighter reaches past the basic root, which is allowed down to `deepest_root_d`.
        let limit = match side {
            ThreadSide::Internal => NUT_ROOT_PAST_D * profile.h,
            ThreadSide::External => BOLT_ROOT_BELOW_D1 * profile.h,
        };
        let past = reach - mill.tip_beyond;
        if past > limit + 1e-9 {
            // The narrowest flat crest that stays within the limit: e/t ≥ reach − limit.
            let narrowest = 2.0 * m::tan(std::f64::consts::PI / 6.0) * (reach - limit);
            return err(
                code::INVALID_VALUE,
                "/tool",
                format!(
                    "the teeth of {} are too narrow at the crest for a pitch of {p} mm: with \
                     their flanks on the thread's, the crest reaches {past:.4} mm past \
                     {root_name}, more than the {limit:.4} mm the root may lie deeper (ISO \
                     965-1, D116); a flat crest must be at least {narrowest:.4} mm wide",
                    tool_desc(),
                ),
            );
        }
        // The neck and the roots between the teeth stay clear of the thread's crests.
        let clear_of_crests = match side {
            ThreadSide::Internal => c_full + mill.root_r <= profile.minor_d / 2.0 + 1e-9,
            ThreadSide::External => c_full - mill.root_r >= profile.major_d / 2.0 - 1e-9,
        };
        if !clear_of_crests {
            let (what, crest) = match side {
                ThreadSide::Internal => ("minor diameter", profile.minor_d),
                ThreadSide::External => ("major diameter", profile.major_d),
            };
            let part = if mill.form.teeth() > 1 {
                "roots between its teeth"
            } else {
                "neck"
            };
            return err(
                code::INVALID_VALUE,
                "/tool",
                format!(
                    "the teeth of {} are too short for this thread: at its full depth the {part} \
                     (radius {:.4} mm) would cut the thread's crests on the {what} {crest} mm",
                    tool_desc(),
                    mill.root_r
                ),
            );
        }
        if side == ThreadSide::Internal && c_full <= 1e-3 {
            return err(
                code::INVALID_VALUE,
                "/tool",
                format!(
                    "{} (crest diameter {} mm) is too large for an M{} × {p} thread: its centre \
                     would have no circle to run on",
                    tool_desc(),
                    2.0 * r,
                    self.major_d
                ),
            );
        }
        let (bottom, top) = bottom_top(ctx);
        let Some(bottom) = bottom else {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                "required: the lowest point of the tool's tip; a 2D drawing has no depth of its \
                 own"
                .to_owned(),
            );
        };
        if !(top.is_finite() && bottom.is_finite()) || bottom >= top {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!("{bottom} is not below the top {top}"),
            );
        }
        // A top below the stock top has material above the thread: the helix would have to
        // stop with its groove below the top and leave radially, which is not built (roadmap,
        // Open); the half-circle exit and the one-turn floor would cut past the top.
        if top < ctx.stock.max.z - TOP_AIR {
            let how = if ctx.thread_faces.is_some() {
                "the faces' top is the thread's top: a part whose hole or boss ends below the \
                 stock top needs the stock above it removed first and its top set there"
            } else {
                "leave heights.top unset, at the stock top"
            };
            return err(
                code::UNSUPPORTED,
                "/heights/top",
                format!(
                    "a thread top {top} below the stock top {} (material above the thread) is \
                     not supported yet: {how}",
                    ctx.stock.max.z
                ),
            );
        }
        let material_top = ctx.stock.max.z.max(top);
        if material_top + 1.0 > ctx.safe_z {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/clearance/plane/safe_z", ctx.setup_pointer),
                format!(
                    "the stock top {material_top} must lie at least 1 mm below safe_z {}",
                    ctx.safe_z
                ),
            ));
        }
        // The holder stays above the material: the tool reaches from the stock top to the bottom.
        if material_top - bottom > ctx.tool.stickout {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!(
                    "the thread reaches {} mm below the stock top, more than the stickout {} mm \
                     of {}: the holder would reach the stock",
                    material_top - bottom,
                    ctx.tool.stickout,
                    tool_desc()
                ),
            );
        }
        let (ccw, rises) = sense(side, self.hand, self.direction);

        let (found, mut diagnostics) = circles(self, ctx)?;
        if found.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry/select",
                "no full circles to thread among the selected curves".to_owned(),
            );
        }
        // Every pass is a handful of points beyond its helix: bound the passes before anything
        // is sized by them.
        if found
            .len()
            .saturating_mul(self.passes as usize)
            .saturating_mul(9)
            > MAX_POINTS
        {
            return err(
                code::TOO_LARGE,
                "/geometry/select",
                format!("the passes would need more than {MAX_POINTS} points"),
            );
        }
        // The radius of every pass, from the first cut to the full depth, for each circle.
        let mut plans = Vec::with_capacity(found.len());
        for circle in &found {
            let half = circle.d / 2.0;
            let at = (circle.x, circle.y);
            let start = match side {
                ThreadSide::Internal => {
                    if circle.d < profile.minor_d - SIZE_FIT {
                        return err(
                            code::INVALID_VALUE,
                            "/geometry/select",
                            format!(
                                "{} is a hole of diameter {} mm at ({:.3}, {:.3}), narrower \
                                 than the thread's minor diameter {:.4} mm: drill it to at least \
                                 that first",
                                circle.name, circle.d, at.0, at.1, profile.minor_d
                            ),
                        );
                    }
                    if circle.d >= self.major_d {
                        return err(
                            code::INVALID_VALUE,
                            "/geometry/select",
                            format!(
                                "{} is a hole of diameter {} mm at ({:.3}, {:.3}), not \
                                 below the thread's major diameter {}: no thread to cut",
                                circle.name, circle.d, at.0, at.1, self.major_d
                            ),
                        );
                    }
                    if 2.0 * r >= circle.d {
                        return err(
                            code::INVALID_VALUE,
                            "/geometry/select",
                            format!(
                                "{} is a hole of diameter {} mm at ({:.3}, {:.3}), too \
                                 small for {}, whose teeth are {} mm across",
                                circle.name,
                                circle.d,
                                at.0,
                                at.1,
                                tool_desc(),
                                2.0 * r
                            ),
                        );
                    }
                    half - r
                }
                ThreadSide::External => {
                    if circle.d > self.major_d + SIZE_FIT {
                        return err(
                            code::INVALID_VALUE,
                            "/geometry/select",
                            format!(
                                "{} is a boss of diameter {} mm at ({:.3}, {:.3}), wider \
                                 than the thread's major diameter {}: turn it down to that first",
                                circle.name, circle.d, at.0, at.1, self.major_d
                            ),
                        );
                    }
                    if circle.d <= profile.minor_d {
                        return err(
                            code::INVALID_VALUE,
                            "/geometry/select",
                            format!(
                                "{} is a boss of diameter {} mm at ({:.3}, {:.3}), not \
                                 above the thread's minor diameter {:.4} mm: no thread to cut",
                                circle.name, circle.d, at.0, at.1, profile.minor_d
                            ),
                        );
                    }
                    half + r
                }
            };
            // A hole drawn below D₁ (or a boss above D, within the size fit) stands nearer the
            // neck than the crests do: the neck must clear the drawn wall too.
            let wall_clear = match side {
                ThreadSide::Internal => c_full + mill.root_r <= half + 1e-9,
                ThreadSide::External => c_full - mill.root_r >= half - 1e-9,
            };
            if !wall_clear {
                return err(
                    code::INVALID_VALUE,
                    "/geometry/select",
                    format!(
                        "{} is a {} of diameter {} mm at ({:.3}, {:.3}): at the thread's \
                         full depth the neck of {} (radius {:.4} mm) would meet its wall; make it \
                         {} {:.4} mm",
                        circle.name,
                        match side {
                            ThreadSide::Internal => "hole",
                            ThreadSide::External => "boss",
                        },
                        circle.d,
                        at.0,
                        at.1,
                        tool_desc(),
                        mill.root_r,
                        match side {
                            ThreadSide::Internal => "at least",
                            ThreadSide::External => "at most",
                        },
                        match side {
                            ThreadSide::Internal => 2.0 * (c_full + mill.root_r),
                            ThreadSide::External => 2.0 * (c_full - mill.root_r),
                        }
                    ),
                );
            }
            // Deeper than the neck reaches, the shank passes the hole's wall or the boss.
            if material_top - bottom > mill.form.neck_top() {
                let shank_clear = match side {
                    ThreadSide::Internal => c_full + mill.shank_r < half,
                    ThreadSide::External => c_full - mill.shank_r > half,
                };
                if !shank_clear {
                    return err(
                        code::INVALID_VALUE,
                        "/heights/bottom",
                        format!(
                            "the thread is {} mm deep, and the neck of {} ends {:.4} mm above its \
                             tip: its shank (diameter {} mm) would meet the {} of {}",
                            material_top - bottom,
                            tool_desc(),
                            mill.form.neck_top(),
                            ctx.tool.shank_d,
                            match side {
                                ThreadSide::Internal => "hole's wall",
                                ThreadSide::External => "boss",
                            },
                            circle.name
                        ),
                    );
                }
            }
            let radii: Vec<f64> = (1..=self.passes)
                .map(|k| start + (c_full - start) * f64::from(k) / f64::from(self.passes))
                .collect();
            plans.push(radii);
        }
        // The steepest descent is the helix's (and the leads') lead angle on the smallest
        // circle; the tool must ramp at least that steeply.
        let c_min = plans
            .iter()
            .flatten()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let lead_deg = m::atan(p / (2.0 * std::f64::consts::PI * c_min)).to_degrees();
        if ctx.tool.ramp_limit() < lead_deg {
            return err(
                code::INVALID_VALUE,
                "/tool",
                format!(
                    "the helix descends at its lead angle of {lead_deg:.3}° (a pitch of {p} mm on \
                     a circle of radius {c_min:.4} mm), steeper than the ramp limit of {} \
                     ({}°); set its max_ramp_angle to at least the lead angle",
                    tool_desc(),
                    ctx.tool.ramp_limit()
                ),
            );
        }

        let top_crest = mill.form.crest_height(mill.form.teeth().saturating_sub(1));
        let mut chains = Vec::new();
        let mut total = 0usize;
        for (circle, radii) in found.iter().zip(&plans) {
            let (ox, oy) = (circle.x, circle.y);
            for &c in radii {
                let slope = p / (2.0 * std::f64::consts::PI * c);
                // The lead's half circle: radius c/2 inside, outside from beyond the boss.
                let lead_r = match side {
                    ThreadSide::Internal => c / 2.0,
                    ThreadSide::External => {
                        ((circle.d / 2.0 + r + LEAD_CLEARANCE - c) / 2.0).max(LEAD_CLEARANCE / 2.0)
                    }
                };
                let dz_lead = slope * std::f64::consts::PI * lead_r;
                // The helix, at least one turn, from the tip at `bottom` until the top tooth's
                // centre plane is half a pitch above the thread's top, which has air above it (a
                // covered top is refused above): the grooves centred above the top are cut at
                // full depth down to it, and the last cut and the exit lead are in air.
                let rise = (top + p / 2.0 - top_crest - bottom).max(p);
                let turns = rise / p;
                if !(turns.is_finite() && turns <= MAX_TURNS) {
                    return err(
                        code::TOO_LARGE,
                        "/heights/bottom",
                        format!("a pass would need more than {MAX_TURNS} helix turns"),
                    );
                }
                let (z_lo, z_hi) = (bottom, bottom + rise);
                let (z_start, z_end) = if rises { (z_lo, z_hi) } else { (z_hi, z_lo) };
                let dir = if rises { 1.0 } else { -1.0 };
                let turn = if ccw { 1.0 } else { -1.0 };
                // The phase anchor: the tip passes `bottom` (mod P) on the +X half-plane, so
                // every pass and every circle cuts the same thread ([`targets`]).
                let phi0 = start_angle(z_start - bottom, p, dir * turn);
                let phi_end = phi0 + turn * 2.0 * std::f64::consts::PI * turns;
                let (u0x, u0y) = (m::cos(phi0), m::sin(phi0));
                let scale = match side {
                    ThreadSide::Internal => c / (c + r),
                    ThreadSide::External => c / (c - r),
                };
                let mut path = Path::default();
                let s = on_circle(ox, oy, c, phi0, z_start);
                let e = on_circle(ox, oy, c, phi_end, z_end);
                let (u1x, u1y) = (m::cos(phi_end), m::sin(phi_end));
                // Where the pass enters and leaves the material away from the helix: the axis
                // inside a hole, beyond the boss outside one.
                let away = |ux: f64, uy: f64, z: f64| match side {
                    ThreadSide::Internal => Vec3::new(ox, oy, z),
                    ThreadSide::External => Vec3::new(
                        ox + (c + 2.0 * lead_r) * ux,
                        oy + (c + 2.0 * lead_r) * uy,
                        z,
                    ),
                };
                if rises {
                    // At the bottom, straight in along +X at `bottom`: the helix starts at full
                    // depth where the tip passes the anchor, so it cuts the lowest turn from
                    // there, and no lead dips below `bottom`.
                    path.points.push(away(u0x, u0y, z_start));
                    path.points.push(s);
                    path.bends.push(Bend::Straight);
                    path.feed_scale.push(1.0);
                } else {
                    lead_arc(
                        &mut path, side, ox, oy, c, lead_r, phi0, z_start, dz_lead, dir, turn, ccw,
                        scale, true,
                    );
                }
                // The helix in quarter turns.
                let pieces = (4.0 * turns).ceil().max(1.0);
                let n = pieces as usize;
                total = total.saturating_add(n + 8);
                if total > MAX_POINTS {
                    return err(
                        code::TOO_LARGE,
                        "/geometry/select",
                        format!("the passes would need more than {MAX_POINTS} points"),
                    );
                }
                for k in 1..=n {
                    let f = k as f64 / pieces;
                    let q = if k == n {
                        e
                    } else {
                        on_circle(
                            ox,
                            oy,
                            c,
                            phi0 + (phi_end - phi0) * f,
                            z_start + (z_end - z_start) * f,
                        )
                    };
                    path.arc(q, ox, oy, ccw, scale);
                }
                if rises {
                    // Out on the mirrored half circle above the thread.
                    lead_arc(
                        &mut path, side, ox, oy, c, lead_r, phi_end, z_end, dz_lead, dir, turn,
                        ccw, scale, false,
                    );
                } else {
                    // At the bottom, straight out along +X at `bottom`.
                    path.points.push(away(u1x, u1y, z_end));
                    path.bends.push(Bend::Straight);
                    path.feed_scale.push(1.0);
                }
                let before = path.points.len();
                feed_out(&mut path.points, &mut path.bends, material_top);
                if path.points.len() > before {
                    path.feed_scale.push(1.0);
                }
                chains.push(Chain {
                    points: path.points,
                    bends: path.bends,
                    material_top,
                    enters_material: false,
                    dwell: None,
                    group: circle.index,
                    entry_room: 0.0,
                    waste: None,
                    lead_room: [0.0, 0.0],
                    line_room: [0.0, 0.0],
                    feed_scale: path.feed_scale,
                    power: Vec::new(),
                });
            }
        }
        diagnostics.push(Diagnostic {
            severity: Severity::Info,
            code: code::THREAD_PROFILE,
            pointer: format!("{op}/kind/thread"),
            message: format!(
                "ISO 68-1 basic profile of M{} × {p}: minor diameter {:.4} mm, pitch diameter \
                 {:.4} mm; the tool's centre runs {:.4} mm from the axis at full depth, the \
                 helix's lead angle is {lead_deg:.3}°",
                self.major_d, profile.minor_d, profile.pitch_d, c_full
            ),
            at: None,
        });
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
