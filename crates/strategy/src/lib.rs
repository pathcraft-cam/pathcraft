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

mod context;
pub mod drill;
pub mod facing;
pub mod planar;
pub mod pocket;
pub mod profile;
pub mod rest;

pub use context::Context;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_job::OpKind;
use pathcraft_job::ToolAxis;
use std::fmt;

/// Profiles and pockets keep the tool this much (mm) further from the walls than its radius and
/// the allowance. Posts round coordinates to 0.001 mm, which moves a path by up to 0.0007 mm;
/// with this margin no rounded coordinate cuts into the part, not even below the gouge
/// tolerance. The material left is far below `tol.leftover`.
pub const WALL_MARGIN: f64 = 0.001;

/// Error and diagnostic codes, shared with the job validation codes where they overlap.
pub mod code {
    pub use pathcraft_job::code::*;
    /// The operation leaves nothing to cut.
    pub const NOTHING_TO_CUT: &str = "nothing_to_cut";
    /// Selected curves a drill operation leaves out (not circles, outside the diameters).
    pub const NOT_DRILLED: &str = "not_drilled";
    /// A drawn hole is smaller than the tool that drills it.
    pub const HOLE_SMALLER_THAN_TOOL: &str = "hole_smaller_than_tool";
    /// A drawn hole is larger than the tool that drills it: it is cut at the tool's diameter
    /// (D48).
    pub const HOLE_LARGER_THAN_TOOL: &str = "hole_larger_than_tool";
    /// Geometry the tool cannot reach (narrower than the tool), reported with its location.
    pub const UNREACHABLE: &str = "unreachable";
}

/// Cutting chains along a fixed tool axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Toolpath {
    pub axis: UnitVec3,
    pub chains: Vec<Chain>,
    /// Whether linking may change the order of the groups (to shorten the rapids); the chains
    /// of one group always stay together and in order.
    pub reorder: bool,
}

/// One continuous cut: the tool enters at `points[0]` and feeds through every point.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub points: Vec<Vec3>,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    /// JSON pointer into the job.
    pub pointer: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StrategyError {
    pub code: &'static str,
    /// JSON pointer into the job.
    pub pointer: String,
    pub message: String,
}

impl StrategyError {
    pub fn new(code: &'static str, pointer: impl Into<String>, message: impl Into<String>) -> Self {
        StrategyError {
            code,
            pointer: pointer.into(),
            message: message.into(),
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

/// Plans one operation.
pub fn plan(kind: &OpKind, ctx: &Context) -> Result<Plan, StrategyError> {
    match kind {
        OpKind::Facing(f) => f.plan(ctx),
        OpKind::Profile(p) => p.plan(ctx),
        OpKind::Pocket(p) => p.plan(ctx),
        OpKind::Drill(d) => d.plan(ctx),
    }
}

/// The fixed tool axis of a policy, or `unsupported_axis_mode` for everything v1 cannot machine.
pub fn fixed_axis(policy: &ToolAxis, op_pointer: &str) -> Result<UnitVec3, StrategyError> {
    let at = format!("{op_pointer}/tool_axis");
    match policy {
        ToolAxis::Fixed([0.0, 0.0, 1.0]) => Ok(UnitVec3::Z),
        ToolAxis::Fixed(_) => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/fixed"),
            "this build machines with the tool axis +Z only",
        )),
        ToolAxis::Indexed { .. } => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/indexed"),
            "indexed tool axes are not implemented yet",
        )),
        ToolAxis::Wrapped { .. } => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/wrapped"),
            "wrapped operations are not implemented yet",
        )),
        ToolAxis::Simultaneous { .. } => Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{at}/simultaneous"),
            "simultaneous tool axes are not implemented yet",
        )),
    }
}
