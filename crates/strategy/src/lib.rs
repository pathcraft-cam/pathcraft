//! Toolpath strategies, one module per operation (architecture §2).
//!
//! A strategy turns one operation into cutting chains in the setup's workpiece frame. Linking
//! (`pathcraft-linking`) adds the entries, rapids and retracts between them. Strategies take the
//! operation's tool-axis policy and match all of it; v1 implements `fixed` +Z and returns
//! `unsupported_axis_mode` for the rest (golden rule 7).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

pub mod adaptive;
pub mod area;
pub mod chamfer;
pub mod contact;
mod context;
pub mod drill;
pub mod dropcutter;
pub mod engagement;
pub mod engrave;
pub mod facing;
pub mod feed;
#[cfg(test)]
mod flute_tests;
#[cfg(test)]
mod kind_tests;
pub mod laser;
pub mod material;
pub mod outline;
pub mod par;
pub mod picked;
pub mod planar;
pub mod pocket;
pub mod pose;
pub mod profile;
pub mod rest;
pub mod rest3d;
pub mod rotary_finish;
pub mod rotary_rough;
pub mod slope;
pub mod thread;
mod track;
pub mod vcarve;
pub mod waterline;
pub mod wrap;
pub mod zlevel;

pub use context::Context;
pub use context::PartEdge;
pub use context::PartEdges;
pub use context::SetupContext;
pub use context::SetupFrame;
pub use context::cancelled;
pub use context::checkpoint;
pub use context::operation_motion;
pub use context::rotary_axis;
pub use context::round_stock;
pub use context::setup_context;
pub use context::setup_context_on;
pub use context::setup_frame;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
pub use pose::PoseBend;
pub use pose::PoseChain;
pub use pose::PosePoint;
pub use pose::PoseToolpath;
use std::fmt;

/// Profiles and pockets keep the tool this much (mm) further from the walls than its radius and
/// the allowance. Posts round coordinates to 0.001 mm, which moves a path by up to 0.0007 mm;
/// with this margin no rounded coordinate cuts into the part, not even below the gouge
/// tolerance. The material left is far below `tol.leftover`.
pub const WALL_MARGIN: f64 = 0.001;

/// A keep-down link's ends lie at most this many tool diameters apart in the plane
/// (`pathcraft_linking`'s module note): a link crosses a band an operation leaves out or joins
/// two waterline levels, and a longer way round goes up, across at `safe_z` and down instead.
pub const KEEP_DOWN_DIAMETERS: f64 = 3.0;

/// The longest keep-down link (mm, between its ends in the plane) for a tool of `diameter`.
pub fn keep_down_budget(diameter: f64) -> f64 {
    KEEP_DOWN_DIAMETERS * diameter
}

/// A keep-down link may dip this far (mm) below the lower of its two ends: the rounding between
/// a chain's own surface and the drop-cutter surface the link follows (a waterline vertex lies a
/// margin outside its contour, under a cutter grown otherwise by the allowances). A link that
/// would go lower (beside a wall, down to the floor) is not offered, and linking refuses one.
pub const KEEP_DOWN_BELOW: f64 = 0.01;

/// Error and diagnostic codes, shared with the job validation codes where they overlap.
pub mod code {
    pub use pathcraft_job::code::*;
    /// The operation leaves nothing to cut.
    pub const NOTHING_TO_CUT: &str = "nothing_to_cut";
    /// Top levels a plain pocket skips because the setup's earlier operations cleared them
    /// within its tool's reach, or why it checks none (an info, with the heights).
    pub const CLEARED_LEVELS: &str = "cleared_levels";
    /// Selected curves a drill operation leaves out (not circles, outside the diameters).
    pub const NOT_DRILLED: &str = "not_drilled";
    /// Selected curves a thread operation leaves out: not full circles, or outside its
    /// diameter range (as `not_drilled`).
    pub const NOT_THREADED: &str = "not_threaded";
    /// A thread operation's ISO 68-1 profile and where its tool runs (an info).
    pub const THREAD_PROFILE: &str = "thread_profile";
    /// A drawn hole is smaller than the tool that drills it.
    pub const HOLE_SMALLER_THAN_TOOL: &str = "hole_smaller_than_tool";
    /// A drawn hole is larger than the tool that drills it: it is cut at the tool's diameter
    /// (D48).
    pub const HOLE_LARGER_THAN_TOOL: &str = "hole_larger_than_tool";
    /// Geometry the tool cannot reach (narrower than the tool), reported with its location.
    pub const UNREACHABLE: &str = "unreachable";
    /// A ball or bull-nose end mill roughs with a flat end mill's clearance and leaves its corner
    /// radius and scallops on the levels (an info).
    pub const ROUNDED_CUTTER: &str = "rounded_cutter";
    /// Part of the part rises above a level over less than a strategy's sampling resolves; the
    /// levels below cut it (an info, with its location).
    pub const SMALL_FEATURE: &str = "small_feature";
    /// A Z-level left out its pass along the stock edge, or cut only the stock's corners with
    /// it, where the passes inside it had cut the rest (an info, with the first level and place).
    pub const EDGE_PASS_REDUCED: &str = "edge_pass_reduced";
    /// A Z-level left out small closed passes whose material the level's other passes cut
    /// (an info, with the count, the first level and place).
    pub const SLIVER_PASSES: &str = "sliver_passes";
    /// Feed modulation's scale reached a bound: moves that would need less than the smallest
    /// scale (a warning: their chip is above the nominal one), or more than the largest (an
    /// info), with the count and the first move.
    pub const FEED_SCALE_BOUND: &str = "feed_scale_bound";
    /// Leftover a rest operation leaves uncut because it is smaller than `rest::MIN_AREA` (an
    /// info, with the largest piece's location).
    pub const SMALL_LEFTOVER: &str = "small_leftover";
    /// Material adaptive clearing leaves although its tool reaches it, because cutting it would
    /// pass the engagement target (a warning, with the location).
    pub const ENGAGEMENT_LIMITED: &str = "engagement_limited";
    /// How wide the line of an engraving is at the top, from the cutter's shape and the depth
    /// (an info).
    pub const CUT_WIDTH: &str = "cut_width";
    /// A region of an outside profile with tabs gets none: regions closer than the tool surround
    /// it, so no path runs along it (a warning, with the region).
    pub const NO_TAB: &str = "no_tab";
    /// At the tab top, parts of a profile with tabs are not joined to the stock around the
    /// cut: their tabs are narrower than the tool, face one another, or have their stock cut
    /// away by another path (a warning that names them).
    pub const TAB_NOT_BRIDGED: &str = "tab_not_bridged";
    /// An operation's own value (a side, a width, a bottom, a chamfer tool's angle) differs from
    /// the one its picked faces give (D132) and only leaves material uncut: a warning naming the
    /// faces' value; the operation runs with its own. One that would cut into the part is an
    /// error instead.
    pub const FACES_DIFFER: &str = "faces_differ";
    /// V-carving follows a centre line at its depth limit (the bit's cutting depth or the
    /// operation's maximum depth) where the walls would ask for more (an info, with the
    /// deepest place; the walls it leaves uncut there are an `unreachable` warning).
    pub const DEPTH_LIMITED: &str = "depth_limited";
    /// The operation cuts walls deeper than the tool's flutes and the shank runs below them:
    /// z-level roughing with a shank as wide as the cut (a warning: it clears sloped walls but
    /// rubs a vertical one above a level) or any strategy with a reduced neck (an info). Both
    /// name the depth, the flute length and the shank; the verifier judges contact
    /// (`shank_contact`).
    pub const DEEPER_THAN_FLUTES: &str = "deeper_than_flutes";
    /// The bevels of two edges facing each other across a wall narrower than twice the bevel
    /// width meet, so the wall's top is cut away (a warning, with the location, the wall's
    /// width and how far the edge drops).
    pub const BEVELS_MEET: &str = "bevels_meet";
    /// A laser fill's raster lines lie further apart than the spot, so strips between them stay
    /// unburnt (a warning, with their width).
    pub const FILL_GAPS: &str = "fill_gaps";
    /// Open curves a laser fill of the whole drawing does not fill: a fill needs closed curves
    /// (a warning, with the count and the first curve).
    pub const NOT_FILLED: &str = "not_filled";
    /// A projected laser line's surface rises or falls faster than the machine's Z axis follows
    /// at the beam feed, so the focus is held above it there (a warning, with the first place,
    /// the count, the most lift and the steepest slope); an info when the Z feed is unknown.
    pub const FOCUS_SLOPE: &str = "focus_slope";
    /// A projected laser line's focus would lie further than its focus tolerance from the
    /// surface under the curve (an error, D159: the oracle blocks it), with the first place, the
    /// count, the most, the cause and the ways out.
    pub const FOCUS_ERROR: &str = "focus_error";
    /// Closed curves of the drawing cross or touch (each other or themselves), so they bound no
    /// regions: an error that lists the places ([`crate::ErrorDetail`]), each with its curves
    /// and its point.
    pub const CROSSING_CURVES: &str = "crossing_curves";
    /// With [`CROSSING_CURVES`], when the operation selects regions whose outer curves are
    /// clear of the crossings: the curves to select in place of the regions, which leaves out
    /// everything inside them (an info; never applied by itself).
    pub const SELECT_OUTER_CURVES: &str = "select_outer_curves";
}

/// Cutting chains along a fixed tool axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Toolpath {
    pub axis: UnitVec3,
    pub chains: Vec<Chain>,
    /// Whether linking may change the order of the groups (to shorten the rapids); the chains
    /// of one group always stay together and in order.
    pub reorder: bool,
    /// Keep-down links the strategy offers between consecutive chains, at most one after each
    /// chain and in chain order; empty when it offers none (it offers them only when the
    /// operation asks, [`Context::keep_down`]).
    pub links: Vec<Link>,
}

/// A keep-down link a strategy offers from one chain to the next (architecture §3,
/// `retract: keep_down`): feed moves along the surface the strategy cuts, so that linking can
/// stay down instead of retracting to `safe_z`. Linking takes it only under `keep_down`, only
/// when its two chains stay next to each other (the chains keep their order, or both belong to
/// one group, which linking moves whole), and only within its budget and the tool's ramp limit;
/// otherwise the chain keeps its exit and the tool retracts as usual.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// The chain it leaves (an index into [`Toolpath::chains`]); it leads onto the next one.
    pub after: usize,
    /// How many of that chain's last points are its exit (the feed off the surface, up along
    /// the axis), which the link replaces.
    pub exit: usize,
    /// The link's points after the chain's last kept point; the last one is the next chain's
    /// first point.
    pub points: Vec<Vec3>,
}

/// The shape of one move of a chain: straight, or an arc in the plane normal to the toolpath's
/// axis (a helix when its ends differ along the axis). An arc's sweep is below a full turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bend {
    Straight,
    Arc {
        /// A point on the arc's axis (parallel to the toolpath's axis through the centre);
        /// only its projection onto the arc's plane matters.
        center: Vec3,
        /// Counter-clockwise seen from the tip of the toolpath's axis (looking down it).
        ccw: bool,
    },
}

/// One continuous cut: the tool enters at `points[0]` and feeds through every point.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub points: Vec<Vec3>,
    /// The shape of each move: `bends[k]` runs from `points[k]` to `points[k + 1]`, so there
    /// are `points.len() - 1` of them; empty when every move is straight. An arc's ends lie on
    /// its circle (within 1e-6 mm, architecture §4).
    pub bends: Vec<Bend>,
    /// The highest remaining material under the tool at the entry, along the axis; rapids
    /// must stop 1 mm above it (architecture §3, rapid policy).
    pub material_top: f64,
    /// Whether the entry lowers the tool into material (it then needs a centre-cutting tool or
    /// a ramp).
    pub enters_material: bool,
    /// Seconds to wait at the last point before leaving it (a drill dwell). Default: none.
    pub dwell: Option<f64>,
    /// Consecutive chains with the same group belong together (the pecks of one hole).
    pub group: usize,
    /// How far (mm) the tool centre may move from the entry point, at the chain's depth, without
    /// leaving the area it is allowed in; 0 when unknown. A helix entry needs it.
    pub entry_room: f64,
    /// The side of the travel where the waste is (where a lead may go); `None` when there is
    /// no such side (on a curve, inside a pocket).
    pub waste: Option<pathcraft_geom::Side>,
    /// The largest radius (mm) of a lead arc on the waste side, tangent to the first and to the
    /// last move, that keeps the tool off the part.
    pub lead_room: [f64; 2],
    /// The longest straight lead (mm) along the first move, before it, and along the last move,
    /// after it, that keeps the tool off the part.
    pub line_room: [f64; 2],
    /// The factor on the operation's cut feed of each move: `feed_scale[k]` for the move from
    /// `points[k]` to `points[k + 1]`, so there are `points.len() - 1` of them; empty when every
    /// move runs at the cut feed (1.0). Each is finite and positive. Linking writes each move at
    /// the cut feed times its factor, within the machine's limits (`linking::limit_feeds`);
    /// entries, leads and links keep the operation's feeds. Set by feed modulation
    /// ([`feed`]).
    pub feed_scale: Vec<f64>,
    /// A laser's beam power on each move: `power[k]` for the move from `points[k]` to
    /// `points[k + 1]`, so there are `points.len() - 1` of them, each a fraction of the
    /// machine's full power from 0 (the beam off, as on a raster line's overscan) to 1
    /// (`pathcraft_tool::Laser`, module docs). Empty for a cutter's chain, whose moves have no
    /// beam. A laser chain's points are the beam's focus, and linking never burns on the moves
    /// it adds around it.
    pub power: Vec<f64>,
}

impl Bend {
    /// The direction of travel of the move from `from` to `to` in the plane normal to `axis`,
    /// at its start (`at_end` false) or at its end; not normalised (an arc's has the length of
    /// its radius), zero for a move along the axis.
    pub fn direction(self, from: Vec3, to: Vec3, axis: UnitVec3, at_end: bool) -> Vec3 {
        let a = axis.get();
        let flat = |v: Vec3| v - a * v.dot(a);
        match self {
            Bend::Straight => flat(to - from),
            Bend::Arc { center, ccw } => {
                let r = flat(if at_end { to } else { from } - center);
                let t = a.cross(r);
                if ccw { t } else { t * -1.0 }
            }
        }
    }
}

impl Chain {
    /// The shape of the move from `points[k]` to `points[k + 1]`.
    pub fn bend(&self, k: usize) -> Bend {
        self.bends.get(k).copied().unwrap_or(Bend::Straight)
    }

    /// Whether `bends` fits `points`: empty, or one per move.
    pub fn bends_fit(&self) -> bool {
        self.bends.is_empty() || self.bends.len() + 1 == self.points.len()
    }

    /// The factor on the cut feed of the move from `points[k]` to `points[k + 1]` (1.0 when
    /// `feed_scale` is empty).
    pub fn feed_scale(&self, k: usize) -> f64 {
        self.feed_scale.get(k).copied().unwrap_or(1.0)
    }

    /// Whether `feed_scale` fits `points` (empty, or one per move) and every factor is finite
    /// and positive.
    pub fn feed_scale_fits(&self) -> bool {
        (self.feed_scale.is_empty() || self.feed_scale.len() + 1 == self.points.len())
            && self.feed_scale.iter().all(|&s| s.is_finite() && s > 0.0)
    }

    /// Whether the chain is a laser's: it gives a beam power for its moves.
    pub fn is_laser(&self) -> bool {
        !self.power.is_empty()
    }

    /// Whether `power` fits `points` (empty, or one per move) and every power is a fraction
    /// from 0 to 1.
    pub fn power_fits(&self) -> bool {
        (self.power.is_empty() || self.power.len() + 1 == self.points.len())
            && self.power.iter().all(|p| (0.0..=1.0).contains(p))
    }

    /// The direction of travel (across `axis`) at the start of the first move, `None` without
    /// a move.
    pub fn start_direction(&self, axis: UnitVec3) -> Option<Vec3> {
        let (&a, &b) = (self.points.first()?, self.points.get(1)?);
        Some(self.bend(0).direction(a, b, axis, false))
    }

    /// The direction of travel (across `axis`) at the end of the last move, `None` without a
    /// move.
    pub fn end_direction(&self, axis: UnitVec3) -> Option<Vec3> {
        let n = self.points.len();
        let k = n.checked_sub(2)?;
        let (&a, &b) = (self.points.get(k)?, self.points.get(k + 1)?);
        Some(self.bend(k).direction(a, b, axis, true))
    }
}

/// Ends a cone cutter's chain with its way out of the cut: a straight move from the last of
/// `points` up along the axis (+Z) to `material_top`, the highest material around the cut,
/// with its entry in `bends` when the chain has bends; nothing when the chain ends at or above
/// that height. Linking feeds such a move like a plunge.
///
/// A rapid is judged as the cylinder of the cutter's body radius from its tip (oracle.md §2,
/// "Rapids"), and a V-bit, chamfer mill or engraver in its own cut has stock within that
/// radius, so linking's retract from the cut's depth would be a `rapid_contact`. Every
/// operation that cuts with a cone ends its chains with this move (`chamfer`, `vcarve`, `engrave`,
/// which also ends a ball's or bull nose's); a lead-out has no place before it, so such an
/// operation refuses one in the job's validation.
pub(crate) fn feed_out(points: &mut Vec<Vec3>, bends: &mut Vec<Bend>, material_top: f64) {
    let Some(&last) = points.last() else {
        return;
    };
    if last.z.is_nan() || material_top.is_nan() || last.z >= material_top {
        return;
    }
    if bends.len() + 1 == points.len() {
        bends.push(Bend::Straight);
    }
    points.push(Vec3::new(last.x, last.y, material_top));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Info,
}

/// Curve `index` of a drawing (as `geometry.select.curves` and every data field count them,
/// from 0) as a message names it for a person: a contour, numbered from 1 as the desktop app
/// numbers them. Messages say "contour 3" for the job's `curves: [2]`. The two words keep the
/// two numberings apart: a "curve" index is data and counts from 0, a "contour" number is in a
/// message or in the app and counts from 1.
pub fn contour_number(index: usize) -> usize {
    index.saturating_add(1)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    /// JSON pointer into the job.
    pub pointer: String,
    pub message: String,
    /// The place the diagnostic is about, where it has one: a point in the workpiece frame
    /// (mm), such as a piece of `unreachable` material or a drilled hole's centre. The message
    /// still names it in words; this is the place a front end can show.
    pub at: Option<Vec3>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StrategyError {
    pub code: &'static str,
    /// JSON pointer into the job.
    pub pointer: String,
    pub message: String,
    /// The particulars as data, where a caller can show them: the curves and the places of
    /// `crossing_curves`. Empty for most errors.
    pub details: Vec<ErrorDetail>,
}

/// One particular of a [`StrategyError`]: curves of the operation's drawing, by their indices
/// over every curve of it (as `geometry.select.curves` counts them, from 0; the message names
/// them as contours from 1, [`contour_number`]), and a place.
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorDetail {
    pub code: &'static str,
    pub message: String,
    pub curves: Vec<usize>,
    /// A point in the drawing's plane, in the workpiece frame's XY.
    pub at: Option<Vec2>,
}

impl StrategyError {
    pub fn new(code: &'static str, pointer: impl Into<String>, message: impl Into<String>) -> Self {
        StrategyError {
            code,
            pointer: pointer.into(),
            message: message.into(),
            details: Vec::new(),
        }
    }
}

impl fmt::Display for StrategyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}: {}", self.code, self.pointer, self.message)
    }
}

impl std::error::Error for StrategyError {}

/// What a strategy returns: the chains and any warnings.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub toolpath: Toolpath,
    pub diagnostics: Vec<Diagnostic>,
}

pub trait Strategy {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError>;
}

/// Whether the strategy of `kind` cuts by a `faces` selection (architecture §3 "Face
/// selections"): the waterline, the raster (by its cutter's contact, M2m.5, `crate::contact`),
/// the pocket (M2j.4, `pocket::faces`), the profile (its picked walls, M2j.5, `profile::walls`),
/// the chamfer (its picked slopes, M2j.6, `chamfer::faces`) and the thread on the cylinder its
/// faces lie on (D139, M5.54, `Context::thread_faces`): every kind that takes faces
/// (`pathcraft_job::OpKind::reads_faces`).
pub fn cuts_faces(kind: &OpKind) -> bool {
    matches!(
        kind,
        OpKind::Waterline(_)
            | OpKind::Dropcutter(_)
            | OpKind::Pocket(_)
            | OpKind::Profile(_)
            | OpKind::Chamfer(_)
            | OpKind::Thread(_)
    )
}

/// Whether the strategy of `kind` cuts by an `edges` selection (D137): the chamfer, which
/// bevels the loops of picked edges of a STEP part (M2j.16, `chamfer::edges`).
pub fn cuts_edges(kind: &OpKind) -> bool {
    matches!(kind, OpKind::Chamfer(_))
}

/// The error for a face or edge selection `select` that the strategy of `kind` does not cut
/// ([`cuts_faces`], [`cuts_edges`]): `unsupported` at the operation's `geometry/select`, naming
/// the kind; `None` for any other selection or kind. A caller checks it before it prepares the
/// part's solid, so that this refusal comes first.
pub fn faces_refused(kind: &OpKind, select: &Selection, op_pointer: &str) -> Option<StrategyError> {
    let what = match select {
        Selection::Faces(_) if !cuts_faces(kind) => "faces of a 3D part",
        Selection::Edges(_) if !cuts_edges(kind) => "edges of a STEP part",
        _ => return None,
    };
    Some(StrategyError::new(
        code::UNSUPPORTED,
        format!("{op_pointer}/geometry/select"),
        format!(
            "{} does not cut picked {what} yet; select its whole part or a drawing's curves",
            kind.name()
        ),
    ))
}

/// Plans one operation. A cutter its kind does not take is `unsupported` at the operation's
/// `tool` before any strategy sees it (`pathcraft_job::cutter_problem`), and a face selection
/// [`cuts_faces`] does not cover is `unsupported` at `geometry/select`.
pub fn plan(kind: &OpKind, ctx: &Context) -> Result<Plan, StrategyError> {
    // A laser kind is planned by `laser::plan` with a laser's context; a cutter's context
    // never stands in for it.
    if kind.head() == pathcraft_job::Head::Laser {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/kind", ctx.op_pointer),
            format!(
                "{} is a laser operation; it is planned with a laser's context",
                kind.name()
            ),
        ));
    }
    if let Some(message) = pathcraft_job::cutter_problem(
        kind,
        &ctx.tool.cutter,
        kind.name(),
        &format!("tool T{} ({})", ctx.tool.number, ctx.tool.name),
    ) {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/tool", ctx.op_pointer),
            message,
        ));
    }
    if let Some(e) = faces_refused(kind, &ctx.select, &ctx.op_pointer) {
        return Err(e);
    }
    match kind {
        OpKind::Facing(f) => f.plan(ctx),
        OpKind::Profile(p) => p.plan(ctx),
        OpKind::Pocket(p) => p.plan(ctx),
        OpKind::Drill(d) => d.plan(ctx),
        OpKind::Dropcutter(d) => dropcutter::plan(&dropcutter::Raster::of(d), ctx, solid(ctx)?),
        OpKind::Waterline(w) => waterline::plan(&waterline::Waterline::of(w), ctx, solid(ctx)?),
        OpKind::Zlevel(z) => zlevel::plan(&zlevel::ZLevel::of(z), ctx, solid(ctx)?),
        OpKind::Adaptive(a) => adaptive::plan(&adaptive_params(a, ctx), ctx),
        OpKind::Engrave(e) => e.plan(ctx),
        OpKind::Vcarve(v) => v.plan(ctx),
        OpKind::Chamfer(c) => c.plan(ctx),
        OpKind::Thread(t) => t.plan(ctx),
        OpKind::LaserLine(_) | OpKind::LaserFill(_) => Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/kind", ctx.op_pointer),
            format!("{} is planned by `laser::plan`", kind.name()),
        )),
        // They cut with a simultaneous tool axis only (`Job::validate`), whose chains carry a
        // pose per point: `rotary_finish::plan` and `rotary_rough::plan` plan them on the
        // machine's chain, never this fixed-axis entry; the engine calls rotary finishing's,
        // and does not run rotary roughing yet.
        OpKind::RotaryRough(_) | OpKind::RotaryFinish(_) => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{}/tool_axis", ctx.op_pointer),
            format!(
                "{} turns the part under a radial tool and is not planned with a fixed tool axis",
                kind.name()
            ),
        )),
    }
}

/// Adaptive clearing's parameters from the job's: the radii the job leaves unset are the
/// format's defaults for the operation's tool (`pathcraft_job::Adaptive::radii`). Every value is
/// checked by `adaptive::plan` before it is used.
pub fn adaptive_params(a: &pathcraft_job::Adaptive, ctx: &Context) -> adaptive::Adaptive {
    let (smoothing_radius, corner_radius, loop_radius) = a.radii(ctx.tool.effective_diameter());
    adaptive::Adaptive {
        target_engagement_deg: a.target_engagement_deg,
        stepover: a.stepover,
        smoothing_radius,
        corner_radius,
        loop_radius,
        direction: a.direction,
        feed_modulation: a.feed_modulation,
    }
}

/// Whether planning `kind` reads the in-process material (`Context::material`): every pocket
/// (the top levels the earlier operations cleared, which it skips, its rest machining and its
/// feed modulation), rest machining (`dropcutter`, `zlevel` with `rest`), the shank and holder of
/// `dropcutter` and of an `engrave` projected onto a part, every chamfer (the material above
/// picked faces below the stock top), and adaptive
/// clearing (the `adaptive` kind and `zlevel` with `adaptive`), whose loops and entries follow
/// the material it meets. The rotary kinds have no planner yet (M7.14, M7.15 decide). Every other
/// plan is the same with or without it; the engine gives the material only to these, so a
/// cached plan of the others needs no key of the earlier operations (architecture §9 "Reuse").
pub fn reads_material(kind: &OpKind) -> bool {
    match kind {
        OpKind::Facing(_)
        | OpKind::Profile(_)
        | OpKind::Drill(_)
        | OpKind::Waterline(_)
        | OpKind::Thread(_)
        | OpKind::LaserLine(_)
        | OpKind::LaserFill(_)
        | OpKind::RotaryRough(_)
        | OpKind::RotaryFinish(_) => false,
        // A chamfer on picked faces below the stock top checks what stands above them
        // (`chamfer::faces`, D136); the kind alone does not say whether faces are picked.
        OpKind::Chamfer(_) => true,
        // A flat-bottom carving reports what the earlier operations left on its floor.
        OpKind::Vcarve(v) => v.flat_bottom,
        // A plain pocket skips the top levels the earlier operations cleared.
        OpKind::Pocket(_) => true,
        // The shank and the holder clear what the earlier operations left (`dropcutter::body`).
        OpKind::Dropcutter(_) => true,
        // Projected onto a part, the same (`engrave::projected`).
        OpKind::Engrave(e) => e.onto.is_some(),
        OpKind::Zlevel(z) => z.rest || z.adaptive.is_some(),
        OpKind::Adaptive(_) => true,
    }
}

/// A point of the drawing's plane for a message: `(x, y)` in mm to 0.001 mm, as the app shows
/// lengths (`engrave::mm`), never a float's last digits (M2l.12).
pub(crate) fn place(p: Vec2) -> String {
    format!("({}, {})", engrave::mm(p.x), engrave::mm(p.y))
}

/// Whether an operation of `kind` plans with `Context::feed_cap`: Z-level roughing with adaptive
/// passes, whose gate between a level's plans counts each move at the feed the machine runs it
/// (`adaptive::cost`). Every other plan is the same whatever the machine's cutting limit and the
/// cut feed; the engine sets the cap only for these, so an edit of the feeds plans no other
/// operation again (architecture §9 "Reuse").
pub fn reads_feed_cap(kind: &OpKind) -> bool {
    match kind {
        OpKind::Zlevel(z) => z.adaptive.is_some(),
        OpKind::Facing(_)
        | OpKind::Profile(_)
        | OpKind::Drill(_)
        | OpKind::Waterline(_)
        | OpKind::Chamfer(_)
        | OpKind::LaserLine(_)
        | OpKind::LaserFill(_)
        | OpKind::Vcarve(_)
        | OpKind::Pocket(_)
        | OpKind::Dropcutter(_)
        | OpKind::Engrave(_)
        | OpKind::Thread(_)
        | OpKind::Adaptive(_)
        | OpKind::RotaryRough(_)
        | OpKind::RotaryFinish(_) => false,
    }
}

/// The operation's 3D part, or an error at its `geometry/part` for a 3D operation without one
/// (a drawing, or no part).
fn solid(ctx: &Context) -> Result<&pathcraft_mesh::Mesh, StrategyError> {
    ctx.solid.as_deref().ok_or_else(|| {
        StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/geometry/part", ctx.op_pointer),
            "this operation machines a 3D part (STL, STEP or 3MF); the operation has none",
        )
    })
}

/// Whether an operation of `kind` plans with a tool of cutter `c`: the cutters its kind takes
/// (`OpKind::takes_cutter`), narrowed to the flat end mill where the strategy plans with one
/// only ([`flat_end_mill`]). What a tool chooser offers; planning refuses every other cutter at
/// the operation's `tool`.
pub fn takes_tool(kind: &OpKind, c: &pathcraft_tool::Cutter) -> bool {
    let flat_only = match kind {
        OpKind::Facing(_) | OpKind::Pocket(_) | OpKind::Drill(_) | OpKind::Adaptive(_) => true,
        OpKind::Profile(p) => p.isolation.is_none(),
        OpKind::Dropcutter(_)
        | OpKind::Waterline(_)
        | OpKind::Zlevel(_)
        | OpKind::Engrave(_)
        | OpKind::Vcarve(_)
        | OpKind::Chamfer(_)
        | OpKind::Thread(_)
        | OpKind::LaserLine(_)
        | OpKind::LaserFill(_)
        | OpKind::RotaryRough(_)
        | OpKind::RotaryFinish(_) => false,
    };
    kind.takes_cutter(c) && (!flat_only || matches!(c, pathcraft_tool::Cutter::Flat { .. }))
}

/// The cutting diameter (the measured one when set) of an operation that cuts with a flat end
/// mill only, or `unsupported` at the operation's `tool`, naming the cutter and the operation.
///
/// Facing, profile, pocket and drill plan a flat floor at the tip's height and a vertical wall
/// at the tool's radius, which only a flat end mill cuts. A ball or bull-nose end mill would
/// leave its rounded tip's profile in the floor and the foot of every wall: scallops between
/// facing passes, a fillet along profiles and pocket walls, a rounded hole bottom whose
/// full-diameter depth is short of the drill depth. The operation would report that material
/// as cut, so it refuses such a tool (golden rule 2); the 3D operations of M3 take them.
pub fn flat_end_mill(ctx: &Context, operation: &str) -> Result<f64, StrategyError> {
    let tool = &ctx.tool;
    match tool.cutter {
        pathcraft_tool::Cutter::Flat { .. } => Ok(tool.effective_diameter()),
        pathcraft_tool::Cutter::Ball { .. } | pathcraft_tool::Cutter::Bull { .. } => {
            Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{}/tool", ctx.op_pointer),
                format!(
                    "{operation} cuts with a flat end mill only: tool T{} ({}) is a {}, whose \
                     rounded tip would leave material where {operation} plans a flat floor and a \
                     vertical wall",
                    tool.number,
                    tool.name,
                    tool.cutter.kind_name()
                ),
            ))
        }
        pathcraft_tool::Cutter::Vbit { .. }
        | pathcraft_tool::Cutter::Chamfer { .. }
        | pathcraft_tool::Cutter::Engraver { .. } => Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/tool", ctx.op_pointer),
            format!(
                "{operation} cuts with a flat end mill only: tool T{} ({}) is of cutter kind `{}` \
                 ({}), whose cone would leave material where {operation} plans a flat floor and \
                 a vertical wall",
                tool.number,
                tool.name,
                tool.cutter.kind(),
                tool.cutter.kind_name()
            ),
        )),
        pathcraft_tool::Cutter::ThreadMill { .. } => Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/tool", ctx.op_pointer),
            format!(
                "{operation} cuts with a flat end mill only: tool T{} ({}) is a thread mill \
                 (cutter kind `thread_mill`), whose teeth cut a thread's form, not a flat floor \
                 and a vertical wall",
                tool.number, tool.name
            ),
        )),
        pathcraft_tool::Cutter::Drill { .. } => Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/tool", ctx.op_pointer),
            format!(
                "{operation} cuts with a flat end mill only: tool T{} ({}) is a drill (cutter \
                 kind `drill`), which no operation takes yet",
                tool.number, tool.name
            ),
        )),
    }
}

/// The walls an operation leaves above its lowest cut, for [`flute_depth`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Walls {
    /// A 2D operation's walls (pocket, profile, adaptive): vertical by construction, so a shank as
    /// wide as the cut rubs them below the flutes.
    Vertical,
    /// Z-level roughing's levels: above a level the part's walls slope away or step back, and the
    /// levels above cleared at least the cut's width, so a shank as wide as the cut usually
    /// clears them; where a wall stands vertical above a level it rubs.
    Levels,
}

/// The deepest wall an operation cuts, `depth` mm (from the top of the material it enters to its
/// lowest cut), against its tool's flute length (#556), so the user learns at planning time what
/// the verifier would find (`shank_contact`). Deeper than the flutes:
///
/// * a shank wider than the cut rubs every wall below the flutes, and so does a shank as wide as
///   the cut along vertical walls (`Walls::Vertical`): refused with `invalid_value` at
///   `heights/bottom`, naming the depth, the flute length and the shank;
/// * a shank as wide as the cut under z-level's levels (`Walls::Levels`) clears sloped walls but
///   rubs a vertical one above a level: a warning (`deeper_than_flutes`), and the verifier judges;
/// * a reduced neck (a shank narrower than the cut) may pass where the flutes cut: an info
///   (`deeper_than_flutes`), and the verifier judges.
///
/// `what` names the cut in the message ("the pocket"). Every tool has a flute length
/// (`Tool::flute_length` is required data), so the check always applies.
pub fn flute_depth(
    ctx: &Context,
    what: &str,
    depth: f64,
    walls: Walls,
) -> Result<Option<Diagnostic>, StrategyError> {
    let tool = &ctx.tool;
    if depth.is_nan() || depth <= tool.flute_length {
        return Ok(None);
    }
    let d = tool.effective_diameter();
    let depth_s = format!("{}", (depth * 1000.0).round() / 1000.0);
    let deep = format!(
        "{what} is {depth_s} mm deep, more than the flute length {} mm of tool T{} ({})",
        tool.flute_length, tool.number, tool.name
    );
    let pointer = format!("{}/heights/bottom", ctx.op_pointer);
    let note = |severity: Severity, message: String| {
        Ok(Some(Diagnostic {
            severity,
            code: code::DEEPER_THAN_FLUTES,
            pointer: pointer.clone(),
            message,
            at: None,
        }))
    };
    if tool.shank_d < d {
        return note(
            Severity::Info,
            format!(
                "{deep}; its neck ({} mm) is narrower than the cut ({d} mm), so the verifier \
                 judges whether the shank clears the walls",
                tool.shank_d
            ),
        );
    }
    if walls == Walls::Levels && tool.shank_d <= d {
        return note(
            Severity::Warning,
            format!(
                "{deep}, and its shank ({} mm) runs below the flutes: it clears sloped walls, \
                 but a vertical wall above a level rubs it; the verifier judges contact",
                tool.shank_d
            ),
        );
    }
    let wide = if tool.shank_d > d {
        "wider than"
    } else {
        "as wide as"
    };
    Err(StrategyError::new(
        code::INVALID_VALUE,
        pointer,
        format!(
            "{deep}, and its shank ({} mm) is {wide} the cut ({d} mm): the shank would rub the \
             walls; use a tool with longer flutes or a reduced neck, or cut less deep",
            tool.shank_d
        ),
    ))
}

/// The tool axis a strategy plans with, in its context's frame: +Z for the fixed +Z axis, and
/// +Z for an indexed one, whose context is resolved in the operation frame where the tool axis
/// is +Z (`Context::from_job_on`, architecture §12.1); `unsupported_axis_mode` for everything
/// else: a fixed axis other than +Z, and the axes that turn while they cut (wrapped,
/// simultaneous), which no fixed-axis strategy plans with.
pub fn fixed_axis(policy: &ToolAxis, op_pointer: &str) -> Result<UnitVec3, StrategyError> {
    let at = format!("{op_pointer}/tool_axis");
    match policy {
        ToolAxis::Fixed([0.0, 0.0, 1.0]) => Ok(UnitVec3::Z),
        ToolAxis::Fixed(_) => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/fixed"),
            "this build machines with the tool axis +Z only",
        )),
        ToolAxis::Indexed { .. } => Ok(UnitVec3::Z),
        ToolAxis::Wrapped { .. } => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/wrapped"),
            "a wrapped operation has no fixed tool axis: it is planned on its unrolled plane \
             (`wrap::plan_wrapped`)",
        )),
        ToolAxis::Simultaneous { .. } => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/simultaneous"),
            "a simultaneous tool axis is no fixed one: its operations plan pose chains",
        )),
    }
}

/// Checks that `kind` plans with its flat end mill in `c` and refuses a ball and a bull-nose
/// end mill of the same diameter with `unsupported` at the operation's tool, naming both; and
/// the cone kinds, which `plan` refuses before the strategy sees them (and `flat_end_mill`
/// would too).
#[cfg(test)]
pub(crate) fn assert_refuses_round_cutters(c: &Context, kind: &OpKind, operation: &str) {
    use pathcraft_tool::Cutter;
    assert!(
        plan(kind, c).is_ok(),
        "{operation} plans with its flat end mill"
    );
    // A tool chooser offers what planning takes, and nothing it refuses.
    assert!(takes_tool(kind, &c.tool.cutter), "{operation}");
    let d = c.tool.cutter.diameter();
    for (cutter, name) in [
        (Cutter::Ball { d }, "ball end mill"),
        (Cutter::Bull { d, r: d / 4.0 }, "bull-nose end mill"),
    ] {
        let mut c = c.clone();
        c.tool.cutter = cutter;
        assert!(!takes_tool(kind, &cutter), "{operation}, {name}");
        // A measured diameter changes nothing: the shape is what is refused.
        for measured in [None, Some(d - 0.01)] {
            c.tool.measured_d = measured;
            let e = plan(kind, &c).unwrap_err();
            assert_eq!(e.code, code::UNSUPPORTED, "{operation}, {name}: {e:?}");
            assert_eq!(e.pointer, format!("{}/tool", c.op_pointer));
            assert!(
                e.message.starts_with(&format!(
                    "{operation} cuts with a flat end mill only: tool T{} ({}) is a {name}",
                    c.tool.number, c.tool.name
                )),
                "{}",
                e.message
            );
        }
    }
    for cutter in [
        Cutter::Vbit {
            d,
            angle: 90.0,
            tip_d: 0.0,
        },
        Cutter::Chamfer {
            d,
            angle: 90.0,
            tip_d: d / 4.0,
        },
        Cutter::Engraver {
            d,
            angle: 30.0,
            tip_flat: 0.2,
        },
    ] {
        let mut c = c.clone();
        c.tool.cutter = cutter;
        assert!(!takes_tool(kind, &cutter), "{operation}, {cutter:?}");
        let e = plan(kind, &c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{operation}, {cutter:?}: {e:?}");
        assert_eq!(e.pointer, format!("{}/tool", c.op_pointer));
        assert_eq!(
            e.message,
            format!(
                "{} does not cut with {}s, and tool T{} ({}) is one (cutter kind `{}`); {} cuts \
                 with flat end mills",
                kind.name(),
                cutter.kind_name(),
                c.tool.number,
                c.tool.name,
                cutter.kind(),
                kind.name()
            )
        );
        let e = flat_end_mill(&c, operation).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED);
        assert_eq!(e.pointer, format!("{}/tool", c.op_pointer));
        assert!(
            e.message.starts_with(&format!(
                "{operation} cuts with a flat end mill only: tool T{} ({}) is of cutter kind `{}`",
                c.tool.number,
                c.tool.name,
                cutter.kind()
            )),
            "{}",
            e.message
        );
    }
}

/// The chain's path as points, its arcs as chords within 1e-5 mm (for tests that measure the
/// path as straight edges).
#[cfg(test)]
pub(crate) fn dense(chain: &Chain) -> Vec<Vec3> {
    use pathcraft_geom::m;
    let mut out: Vec<Vec3> = chain.points.first().copied().into_iter().collect();
    for (k, w) in chain.points.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        match chain.bend(k) {
            Bend::Straight => out.push(b),
            Bend::Arc { center, ccw } => {
                let (r0, r1) = (a.xy() - center.xy(), b.xy() - center.xy());
                let (a0, a1) = (m::atan2(r0.y, r0.x), m::atan2(r1.y, r1.x));
                let turn = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(2.0 * m::PI);
                let r = r0.length();
                let step = 2.0 * m::acos(1.0 - (1e-5 / r).min(1.0));
                let n = (turn / step).ceil().max(1.0) as usize;
                let sign = if ccw { 1.0 } else { -1.0 };
                for i in 1..n {
                    let t = i as f64 / n as f64;
                    let ang = a0 + sign * turn * t;
                    out.push(Vec3::new(
                        center.x + r * m::cos(ang),
                        center.y + r * m::sin(ang),
                        a.z + (b.z - a.z) * t,
                    ));
                }
                out.push(b);
            }
        }
    }
    out
}
