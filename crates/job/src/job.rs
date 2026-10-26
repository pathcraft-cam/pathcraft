//! Jobs, `pathcraft.job/1` (architecture §3).
//!
//! Multi-axis fields (`tool_axis`, `workholding`, `clearance`, fixture `frame`, cylinder stock)
//! are part of schema 1 with their 3-axis defaults; validation rejects the values v1 cannot
//! machine with `unsupported_axis_mode` (architecture §12).

use crate::Machine;
use crate::WcsRegister;
use crate::error::DataError;
use crate::error::check_schema;
use crate::error::check_size;
use pathcraft_tool::Tool;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;

pub const JOB_SCHEMA: &str = "pathcraft.job/1";

/// A job: machine, tools, parts and setups with their operations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// Optional JSON Schema reference for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<String>,
    /// Always `pathcraft.job/1`.
    pub schema: String,
    #[serde(default)]
    pub meta: Meta,
    pub machine: MachineSel,
    /// The job's tool library (copied from the user's library).
    pub tools: Vec<ToolEntry>,
    pub parts: Vec<Part>,
    pub setups: Vec<Setup>,
}

/// No timestamps or user names, so saving is deterministic (architecture §10).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Meta {
    /// Default: empty.
    #[serde(default)]
    pub name: String,
    /// Default: empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

/// The machine, by id from the machine library or as an inline copy (for portability).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MachineSel {
    Ref { id: String },
    Inline(Box<Machine>),
}

/// A tool library entry: the physical tool plus the job-level data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolEntry {
    pub id: String,
    pub tool: Tool,
    /// Feeds and speeds per material. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<FeedPreset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedPreset {
    pub material: Material,
    pub rpm: f64,
    /// mm/min.
    pub cut: f64,
    /// mm/min.
    pub plunge: f64,
    /// mm.
    pub step_down: f64,
    /// mm.
    pub step_over: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Material {
    Aluminium,
    Plastic { kind: String },
    Wood { kind: String },
    Pcb,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub id: String,
    pub source: PartSource,
    /// Row-major 3×4 affine transform from file coordinates (after unit conversion) to the
    /// job frame. Default: identity.
    #[serde(default = "identity", skip_serializing_if = "is_identity")]
    pub transform: [[f64; 4]; 3],
    /// Units of the coordinates in the file; STL has none of its own. Default: `mm`.
    #[serde(default)]
    pub units_in_file: Units,
}

pub const IDENTITY: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn identity() -> [[f64; 4]; 3] {
    IDENTITY
}

fn is_identity(t: &[[f64; 4]; 3]) -> bool {
    *t == IDENTITY
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartSource {
    /// Relative to the job file.
    pub path: String,
    /// Lower-case hex SHA-256 of the file.
    pub sha256: String,
    pub format: PartFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartFormat {
    Stl,
    Step,
    #[serde(rename = "3mf")]
    ThreeMf,
    Dxf,
    Svg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    #[default]
    Mm,
    Inch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    pub id: String,
    /// Default: empty.
    #[serde(default)]
    pub name: String,
    pub stock: Stock,
    pub wcs: Wcs,
    /// Default: `table`.
    #[serde(default)]
    pub workholding: Workholding,
    /// Clamps, vise jaws, chuck, tailstock. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<Fixture>,
    /// Default: `plane` with derived heights.
    #[serde(default)]
    pub clearance: Clearance,
    /// A 3D part (`parts[].id`, STL) of the finished shape that the oracle verifies this
    /// setup's programs against (D30). Default: the operations' part, or for 2D drawings a part
    /// derived from the drawing and the operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_part: Option<String>,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stock {
    pub shape: StockShape,
    pub material: Material,
}

/// Coordinates are in the job frame, mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StockShape {
    Box {
        min: [f64; 3],
        max: [f64; 3],
    },
    /// Round stock about `axis` (rotary work, roadmap M6).
    Cylinder {
        axis: [f64; 3],
        center: [f64; 3],
        radius: f64,
        length: f64,
    },
    /// The part's bounding box grown by `offset` on every side.
    FromPart {
        part: String,
        offset: f64,
    },
    /// A stock mesh file (roadmap M4, rest machining).
    FromMesh {
        source: PartSource,
    },
}

/// The workpiece frame (all rotary joints at 0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Wcs {
    pub register: WcsRegister,
    pub origin: WcsOrigin,
    /// Row-major rotation from the job frame to the workpiece frame. Default: identity.
    #[serde(default = "rot_identity", skip_serializing_if = "is_rot_identity")]
    pub orientation: [[f64; 3]; 3],
}

pub const ROT_IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn rot_identity() -> [[f64; 3]; 3] {
    ROT_IDENTITY
}

fn is_rot_identity(r: &[[f64; 3]; 3]) -> bool {
    *r == ROT_IDENTITY
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WcsOrigin {
    StockCorner {
        x: Side,
        y: Side,
        z: Face,
    },
    StockTopCenter,
    /// A point given in the job frame, belonging to `part`.
    PartPoint {
        part: String,
        point: [f64; 3],
    },
    Explicit([f64; 3]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Min,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Workholding {
    #[default]
    Table,
    /// The part turns with `joint`; `pivot` is the measured axis position, overriding the
    /// machine's nominal one (roadmap M6).
    Rotary {
        joint: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pivot: Option<[f64; 3]>,
    },
}

/// A region links and rapids must avoid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub name: String,
    pub shape: FixtureShape,
    /// Default: `workpiece` (turns with the part).
    #[serde(default)]
    pub frame: FixtureFrame,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureShape {
    Box { min: [f64; 3], max: [f64; 3] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FixtureFrame {
    #[default]
    Workpiece,
    Machine,
}

/// The clearance surface. Heights are in the workpiece frame along the tool axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Clearance {
    /// `safe_z` default: the highest of stock top and fixture tops plus 5 mm; `clearance_z`
    /// default: `safe_z` (architecture §3, rapid policy).
    Plane {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clearance_z: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        safe_z: Option<f64>,
    },
    /// About the rotary axis (roadmap M6).
    Cylinder { clearance_r: f64, safe_r: f64 },
}

impl Default for Clearance {
    fn default() -> Self {
        Clearance::Plane {
            clearance_z: None,
            safe_z: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    /// Stable and user-visible, such as `op-3`.
    pub id: String,
    /// Default: empty.
    #[serde(default)]
    pub name: String,
    /// Default: true.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// A `tools[].id`.
    pub tool: String,
    /// Default: `{"fixed": [0, 0, 1]}`.
    #[serde(default)]
    pub tool_axis: ToolAxis,
    pub kind: OpKind,
    /// Default: the whole part.
    #[serde(default)]
    pub geometry: GeometrySel,
    pub feeds: Feeds,
    /// Default: every height derived.
    #[serde(default)]
    pub heights: Heights,
    /// Default: plunge entry, no leads, full retract.
    #[serde(default)]
    pub linking: Linking,
}

fn yes() -> bool {
    true
}

/// How the tool axis is chosen (architecture §12). v1 machines `fixed` +Z only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ToolAxis {
    Fixed([f64; 3]),
    /// Rotary joints set to fixed angles (degrees) for the whole operation (roadmap M6).
    Indexed {
        joints: BTreeMap<String, f64>,
    },
    /// Geometry wrapped around `joint` (roadmap M7).
    Wrapped {
        joint: String,
    },
    /// The axis may change on every move (roadmap M7); the policies are defined then.
    Simultaneous {
        policy: String,
    },
}

impl Default for ToolAxis {
    fn default() -> Self {
        ToolAxis::Fixed([0.0, 0.0, 1.0])
    }
}

/// The operation and its parameters; one variant per strategy module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OpKind {
    Facing(Facing),
    Profile(Profile),
    Pocket(Pocket),
    Drill(Drill),
}

/// Flattens the stock top from `heights.top` down to `heights.bottom` over the stock outline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Facing {
    /// Distance between passes as a fraction of the effective tool diameter, above 0 and at most
    /// 1. Default: 0.6.
    #[serde(default = "facing_stepover")]
    pub stepover: f64,
    /// Default: `zigzag`.
    #[serde(default)]
    pub pattern: FacingPattern,
    /// Pass direction in degrees from +X, counter-clockwise seen from +Z. Default: 0.
    #[serde(default)]
    pub angle: f64,
    /// How far each pass runs past the stock edge (mm). Default: the tool radius plus 1 mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrun: Option<f64>,
}

pub const FACING_STEPOVER: f64 = 0.6;

fn facing_stepover() -> f64 {
    FACING_STEPOVER
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FacingPattern {
    /// Alternating directions, staying down between passes.
    #[default]
    Zigzag,
    /// Every pass in the same direction, retracting between passes.
    OneWay,
}

/// Cuts along the selected curves of a 2D part: around regions (`outside`, `inside`) or on
/// the curves themselves (`on`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Default: `outside`.
    #[serde(default)]
    pub side: ProfileSide,
    /// Default: `climb`.
    #[serde(default)]
    pub direction: CutDirection,
    /// Bridges left standing on the last levels so the part stays attached. Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<Tabs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileSide {
    /// The tool stays outside the regions: the regions are the part that remains, so outer
    /// boundaries are cut outside and holes inside.
    #[default]
    Outside,
    /// The tool stays inside the regions: they are cut out.
    Inside,
    /// The tool centre follows the curves (also open ones).
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CutDirection {
    /// The material is on the right of the tool's travel (clockwise around an outside
    /// profile, with the spindle turning clockwise).
    #[default]
    Climb,
    Conventional,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tabs {
    /// Tabs per closed curve, spaced evenly along it; at least 1.
    pub count: u32,
    /// Length along the curve (mm), measured at the tool centre.
    pub width: f64,
    /// Height above `heights.bottom` (mm).
    pub height: f64,
}

/// Clears the inside of the selected regions of a 2D part down to `heights.bottom`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pocket {
    /// Distance between passes as a fraction of the effective tool diameter, above 0 and at most
    /// 1. Default: 0.4.
    #[serde(default = "pocket_stepover")]
    pub stepover: f64,
    /// Default: `offset`.
    #[serde(default)]
    pub pattern: PocketPattern,
    /// Pass direction of `zigzag` in degrees from +X, counter-clockwise seen from +Z.
    /// Default: 0.
    #[serde(default)]
    pub angle: f64,
    /// Default: `climb`.
    #[serde(default)]
    pub direction: CutDirection,
}

impl Default for Pocket {
    fn default() -> Self {
        Pocket {
            stepover: POCKET_STEPOVER,
            pattern: PocketPattern::default(),
            angle: 0.0,
            direction: CutDirection::default(),
        }
    }
}

pub const POCKET_STEPOVER: f64 = 0.4;

fn pocket_stepover() -> f64 {
    POCKET_STEPOVER
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PocketPattern {
    /// Rings offset inwards from the boundary, and outwards from islands.
    #[default]
    Offset,
    /// Parallel passes, then a finishing pass along the boundary.
    Zigzag,
}

/// Drills the centres of the full circles among the selected curves of a 2D part, down to
/// `heights.bottom`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Drill {
    /// Default: `simple`.
    #[serde(default)]
    pub cycle: DrillKind,
    /// Only circles with a diameter in [min, max] (mm) are drilled. Default: every circle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameters: Option<[f64; 2]>,
    /// Height of the R plane above `heights.top` (mm), where each hole starts at feed.
    /// Default: 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<f64>,
}

pub const DRILL_CLEARANCE: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DrillKind {
    /// Straight down and out (G81 semantics).
    #[default]
    Simple,
    /// With a dwell at the bottom (G82 semantics).
    Dwell { seconds: f64 },
    /// Pecks of `depth` mm, retracting to the R plane after each (G83 semantics).
    Peck { depth: f64 },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GeometrySel {
    /// A `parts[].id`. Default: the setup's only part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Default: `all`.
    #[serde(default)]
    pub select: Selection,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    #[default]
    All,
    Faces(Vec<u32>),
    Edges(Vec<u32>),
    /// Curves of a 2D part by index: every curve of the file (closed and open) in the order it
    /// starts in the file, from 0.
    Curves(Vec<u32>),
    /// Regions of a 2D part by index: the closed curves nested into regions (even-odd), in the
    /// order of their outer curves in the file, from 0.
    Regions(Vec<u32>),
}

/// Spindle speed and feeds (mm/min).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Feeds {
    pub rpm: f64,
    pub cut: f64,
    pub plunge: f64,
    /// Default: `plunge`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp: Option<f64>,
    /// Default: `cut`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<f64>,
}

/// Overrides, measured along the tool axis (mm). Unset heights are derived from stock and part.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Heights {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_down: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance_xy: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance_z: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Linking {
    /// Default: `plunge`.
    #[serde(default)]
    pub entry: Entry,
    /// Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_in: Option<Lead>,
    /// Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_out: Option<Lead>,
    /// Default: `full`.
    #[serde(default)]
    pub retract: Retract,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Entry {
    #[default]
    Plunge,
    /// Ramp at `angle` degrees.
    Ramp { angle: f64 },
    /// Helix of radius `r` (mm) at `angle` degrees.
    Helix { r: f64, angle: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Lead {
    /// Tangent arc of radius `r` (mm).
    Arc { r: f64 },
    /// Tangent line of length `length` (mm).
    Line { length: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Retract {
    #[default]
    Full,
    Minimum,
    KeepDown,
}

impl Job {
    /// Parses and validates a job file. `machines` resolves `{"ref": …}` machines; a ref that is
    /// not in it is an `unknown_reference`.
    pub fn from_json(
        text: &str,
        machines: &BTreeMap<String, Machine>,
    ) -> Result<Job, Vec<DataError>> {
        check_size(text).map_err(|e| vec![e])?;
        check_schema(text, JOB_SCHEMA).map_err(|e| vec![e])?;
        let job: Job = serde_json::from_str(text).map_err(|e| vec![DataError::parse(&e)])?;
        let errs = job.validate(machines);
        if errs.is_empty() { Ok(job) } else { Err(errs) }
    }

    /// Pretty JSON with keys in struct order and a final newline (deterministic, architecture §3).
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }

    /// The job's machine: inline, or looked up by id.
    pub fn resolve_machine<'a>(
        &'a self,
        machines: &'a BTreeMap<String, Machine>,
    ) -> Option<&'a Machine> {
        match &self.machine {
            MachineSel::Inline(m) => Some(m),
            MachineSel::Ref { id } => machines.get(id),
        }
    }

    pub fn tool(&self, id: &str) -> Option<&ToolEntry> {
        self.tools.iter().find(|t| t.id == id)
    }

    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }
}
