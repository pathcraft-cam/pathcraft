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
use pathcraft_tool::Laser;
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
    /// The job's laser heads. An operation's `tool` names a tool or a laser, so the two lists
    /// share their ids. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lasers: Vec<LaserEntry>,
    /// The names of the tool libraries the job uses (D119), in the user's order; a tool's
    /// `library` names one of them. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub libraries: Vec<String>,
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
    /// The name of the tool library the tool came from (D119), if any. It need not be among
    /// the job's `libraries`: the library may be missing on this computer, and the job plans
    /// from its own copy either way. Default: none, the job's own tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
    /// The id of the library tool it is linked to, given only where it differs from the job
    /// tool's `id` (a copy renamed because the job had another tool of that id). Needs
    /// `library`. Default: none, the same id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_id: Option<String>,
}

/// A laser head of the job: the laser's data under the id operations name it by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaserEntry {
    /// Unique among the job's tools and lasers.
    pub id: String,
    pub laser: Laser,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedPreset {
    /// The stock material these feeds are for. Default: none, the tool's default preset (M2h.1),
    /// for a material no other preset of the tool names; a tool has at most one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    pub rpm: f64,
    /// mm/min.
    pub cut: f64,
    /// mm/min.
    pub plunge: f64,
    /// mm.
    pub step_down: f64,
    /// mm.
    pub step_over: f64,
    /// Demo data: a preset PathCraft ships for trying it out, its numbers worked out from a
    /// cited public source (`pathcraft.tools/1`, `demo_tools`), not from the tool maker. Check
    /// them against the tool maker's figures before cutting. Default: false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub demo: bool,
}

/// For `skip_serializing_if`: leaves a default `false` out of the file.
fn is_true(b: &bool) -> bool {
    *b
}

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Material {
    Aluminium,
    /// A plastic; `kind` names which (PMMA, POM). Default: none, any plastic (M2h.1).
    Plastic {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
    },
    /// A wood; `kind` names which (oak, MDF). Default: none, any wood (M2h.1).
    Wood {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
    },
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
    /// The point of the part its pose is expressed by (D87, M2g.15): its position is where
    /// `transform` puts this point, and a turn of its pose turns about it. It is a point of
    /// the part's own frame (file coordinates after unit conversion), so it moves and turns with
    /// the part, and changing it never moves the part: `transform` alone places the part.
    /// Default: `file_zero`.
    #[serde(default, skip_serializing_if = "Anchor::is_file_zero")]
    pub anchor: Anchor,
    /// The turns (degrees) nesting may give an instance of this part, such as `[0, 180]` for a
    /// part that must follow the grain: the `placement.rotation_deg` of every instance of the
    /// part (`setups[].nesting.instances`) is one of them, up to full turns. At least one.
    /// Default: any turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nest_rotations: Option<Vec<f64>>,
}

/// The point of a part its pose is expressed by (D87).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Anchor {
    /// The file's zero, (0, 0, 0) in the file after unit conversion.
    #[default]
    FileZero,
    /// A point of the part's bounding box in its own frame (file coordinates after unit
    /// conversion): along each of the file's axes its low side, its middle or its high side.
    Box(BoxPoint),
    /// A point of a drawing's page in its own frame (M2m.13), as for `box`: an SVG's page (its
    /// `width` and `height` from the `viewBox`'s corner), a DXF's drawing extents (`$EXTMIN`,
    /// `$EXTMAX`). A drawing is flat: its page has no height. Only a DXF or SVG part has one.
    Page(BoxPoint),
}

impl Anchor {
    pub fn is_file_zero(&self) -> bool {
        *self == Anchor::FileZero
    }

    /// Whether the anchor is a point of the drawing's page (M2m.13).
    pub fn is_page(&self) -> bool {
        matches!(self, Anchor::Page(_))
    }

    /// The anchor's point in the part's own frame, for a part whose box there runs from `min`
    /// to `max` (a flat part's box has `min == max` along its normal, so its levels coincide);
    /// for `page`, `min` and `max` are the page's corners.
    pub fn point(&self, min: [f64; 3], max: [f64; 3]) -> [f64; 3] {
        match self {
            Anchor::FileZero => [0.0; 3],
            Anchor::Box(b) | Anchor::Page(b) => {
                let at = |a: Along, i: usize| match a {
                    Along::Min => min[i],
                    Along::Mid => min[i] + (max[i] - min[i]) / 2.0,
                    Along::Max => max[i],
                };
                [at(b.x, 0), at(b.y, 1), at(b.z, 2)]
            }
        }
    }
}

/// A point of a box: where along each of its axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoxPoint {
    pub x: Along,
    pub y: Along,
    pub z: Along,
}

/// Where along one axis of a box: its low side, its middle or its high side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Along {
    Min,
    Mid,
    Max,
}

impl Along {
    pub const ALL: [Along; 3] = [Along::Min, Along::Mid, Along::Max];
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
    /// Whether the machine's removable rotary unit (D44) is on the table for this setup. With
    /// table workholding a mounted unit keeps its joint at 0 and its `body` is a keep-out;
    /// rotary workholding needs it mounted. A machine whose rotary axes are not `removable`
    /// always has them mounted. Default: true.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub rotary_mounted: bool,
    /// A 3D part (`parts[].id`, STL) of the finished shape that the oracle verifies this
    /// setup's programs against (D30). Default: the operations' part, or for 2D drawings a part
    /// derived from the drawing and the operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_part: Option<String>,
    /// Material this setup leaves on purpose (D141), such as the frame around a 3D part cut
    /// out with tabs: the oracle excuses leftover inside each region up to its `top` and
    /// reports it as `ignored_leftover`; a gouge inside one is judged as anywhere else.
    /// Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify_ignore: Vec<DeclaredRegion>,
    /// Parts placed on the stock, each as often as it has instances, and the parameters they
    /// were packed with. Default: none (every part is machined once, where it lies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nesting: Option<Nesting>,
    pub operations: Vec<Operation>,
}

/// Nesting of a setup (architecture §3, "Nesting"): the instances of parts on the stock with
/// the placement stored for each, and the parameters a packing keeps. The placements are data
/// of the job, so its G-code follows from the file alone (architecture §10).
///
/// A part with instances in the setup is machined there once per instance, and not where it
/// lies itself: wherever the setup reads the part (an operation's geometry, `verify_part`), it
/// reads all its instances, in the order of `instances`. A part without instances is machined
/// where it lies.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nesting {
    /// The least distance (mm) a packing leaves between the material two instances keep, on
    /// top of the room the tools need between them; 0 or more. Default: 0.
    #[serde(default)]
    pub gap: f64,
    /// Places on the stock a packing puts no part in (besides the setup's fixtures).
    /// Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep_outs: Vec<NestRegion>,
    /// Flaws of the stock (a knot, a scratch, a hole from an earlier job) a packing puts no
    /// part on. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flaws: Vec<NestRegion>,
    /// The instances, in the order they are machined in. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<Instance>,
}

/// The most instances a setup holds (a cap on input-sized work, AGENTS.md rule 3).
pub const MAX_INSTANCES: usize = 4096;

/// A place on the stock closed to parts: everything of the stock that `shape` covers, seen
/// along the placements' axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NestRegion {
    /// Default: empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// In the job frame, mm.
    pub shape: FixtureShape,
}

/// One instance of a part on the stock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    /// Unique among the instances of the whole job.
    pub id: String,
    /// A `parts[].id`.
    pub part: String,
    /// Default: where the part lies.
    #[serde(default, skip_serializing_if = "Placement::is_identity")]
    pub placement: Placement,
}

/// Where an instance lies on the stock: the part as its `transform` places it in the job
/// frame, turned by `rotation_deg` about `axis` through the job frame's origin and then moved
/// by `offset`. A placement moves a part in the plane of the stock only, so `offset` is
/// perpendicular to `axis`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// The move in the job frame (mm), perpendicular to `axis`. Default: none.
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub offset: [f64; 3],
    /// The turn in degrees, counter-clockwise seen from the tip of `axis`. Default: 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_deg: f64,
    /// The unit vector the instance turns about, in the job frame: the tool axis of the
    /// setup's operations. This build places parts about +Z only (`unsupported_axis_mode`
    /// otherwise). Default: `[0, 0, 1]`.
    #[serde(default = "axis_z", skip_serializing_if = "is_axis_z")]
    pub axis: [f64; 3],
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            offset: [0.0; 3],
            rotation_deg: 0.0,
            axis: AXIS_Z,
        }
    }
}

impl Placement {
    /// Whether the placement leaves the part where it lies.
    pub fn is_identity(&self) -> bool {
        *self == Placement::default()
    }
}

const AXIS_Z: [f64; 3] = [0.0, 0.0, 1.0];

fn axis_z() -> [f64; 3] {
    AXIS_Z
}

fn is_axis_z(a: &[f64; 3]) -> bool {
    *a == AXIS_Z
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_zero3(v: &[f64; 3]) -> bool {
    *v == [0.0; 3]
}

impl Setup {
    /// The setup's instances of part `part`, in order, with their indices in
    /// `nesting.instances`.
    pub fn instances_of<'a>(
        &'a self,
        part: &'a str,
    ) -> impl Iterator<Item = (usize, &'a Instance)> + 'a {
        self.nesting
            .iter()
            .flat_map(|n| n.instances.iter().enumerate())
            .filter(move |(_, i)| i.part == part)
    }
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

impl Setup {
    /// The stock top in the setup's workpiece frame (mm), worked out from the job alone: a box
    /// stock's top less the WCS origin's height, when the workpiece frame is the job frame moved
    /// (identity `orientation`). `None` where the stock or the origin needs a part's geometry
    /// (`from_part`, `from_mesh`), a cylinder, or a turned frame: only the engine
    /// knows it then.
    pub fn stock_top_in_workpiece(&self) -> Option<f64> {
        if self.wcs.orientation != ROT_IDENTITY {
            return None;
        }
        let StockShape::Box { min, max } = &self.stock.shape else {
            return None;
        };
        let origin_z = match &self.wcs.origin {
            WcsOrigin::StockCorner { z: Face::Top, .. } | WcsOrigin::StockTopCenter => max[2],
            WcsOrigin::StockCorner {
                z: Face::Bottom, ..
            } => min[2],
            WcsOrigin::PartPoint { point, .. } | WcsOrigin::Explicit(point) => point[2],
        };
        let top = max[2] - origin_z;
        top.is_finite().then_some(top)
    }
}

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

/// A region of a setup's `verify_ignore` (D141): a polygon in the workpiece XY plane (mm),
/// closed implicitly, with at least three points and not crossing itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeclaredRegion {
    pub polygon: Vec<[f64; 2]>,
    /// The highest material the region excuses (workpiece z, mm). Default: any height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f64>,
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
    /// About the rotary axis of the setup's rotary workholding (architecture §12.1). Radii
    /// from the axis, mm. `safe_r` default: the largest distance from the axis of the stock,
    /// the workpiece-frame fixtures and the tops of the machine's keep-outs, plus 5 mm;
    /// `clearance_r` default: `safe_r` (D64).
    Cylinder {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clearance_r: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        safe_r: Option<f64>,
    },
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
    /// A `tools[].id`, or a `lasers[].id` for a laser operation.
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
    /// The core kept around the setup's rotary axis (mm, above 0; architecture §12.1): a
    /// wrapped profile, pocket or engraving keeps its floor, and rotary roughing and finishing
    /// the tool's tip, at least this far from the axis, and a cut nearer is an error. Those
    /// operations only read it; on any other it is an error (a wrapped drill may pass the
    /// axis). Default: `MIN_CORE_DEFAULT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_core: Option<f64>,
    /// Default: plunge entry, no leads, full retract.
    #[serde(default)]
    pub linking: Linking,
}

fn yes() -> bool {
    true
}

/// The default of an operation's `min_core` (mm, a radius about the rotary axis).
///
/// **Awaiting the owner's decision (D176):** 1.0 mm is the proposed value, not a decided one.
/// Reasons for the proposal: it is far above every tolerance that meets at the axis
/// (`ARC_RADIUS_TOL` 1e-6 mm, the footprint's 0.005 mm), it leaves a core 2 mm thick, which
/// still holds a small part between its ends, and the wrapped footprint rule (D175) already
/// refuses the common tools well above it, so the default seldom decides anything; a job that
/// means to cut nearer says so with a smaller `min_core`.
pub const MIN_CORE_DEFAULT: f64 = 1.0;

impl Operation {
    /// Whether the operation reads `min_core` (architecture §12.1): a wrapped profile, pocket
    /// or engraving, whose floor it holds, and rotary roughing and finishing, whose tip it
    /// holds. A wrapped drill moves along its tool axis only and may pass the axis; a laser
    /// cuts no depth; fixed and indexed work states depth as a height, not a radius.
    pub fn reads_min_core(&self) -> bool {
        match (&self.tool_axis, &self.kind) {
            (_, OpKind::RotaryRough(_) | OpKind::RotaryFinish(_)) => true,
            (
                ToolAxis::Wrapped { .. },
                OpKind::Profile(_) | OpKind::Pocket(_) | OpKind::Engrave(_),
            ) => true,
            _ => false,
        }
    }

    /// The core this operation keeps around the rotary axis (mm): `min_core`, else
    /// [`MIN_CORE_DEFAULT`].
    pub fn core(&self) -> f64 {
        self.min_core.unwrap_or(MIN_CORE_DEFAULT)
    }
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
    /// A drawing wrapped onto the cylinder of radius `radius` about the setup's rotary joint
    /// `joint` (architecture §12.1, "Wrapped 2.5D"): its first coordinate runs along the axis,
    /// its second is arc length on that cylinder, and the tool axis passes through and stands
    /// perpendicular to the rotary axis. Needs rotary workholding on `joint`.
    Wrapped {
        joint: String,
        /// The wrap radius (mm, above 0). Default: the radius of the setup's cylinder stock,
        /// which must then lie on the joint's axis.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<f64>,
    },
    /// The axis may change on every move (architecture §12.1, "`Simultaneous`"): `policy` says
    /// how it is chosen. Needs rotary workholding.
    Simultaneous {
        // Read as text so that an unknown name is an error at its pointer
        // (`SimultaneousPolicy::parse`); the schema lists the names.
        #[schemars(with = "SimultaneousPolicy")]
        policy: String,
    },
}

/// How a `simultaneous` tool axis is chosen (architecture §12.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SimultaneousPolicy {
    /// Through and perpendicular to the setup's rotary axis: what a 4-axis machine with a
    /// fixed spindle offers.
    Radial,
}

impl SimultaneousPolicy {
    /// Every policy, in the order the messages name them.
    pub const ALL: [SimultaneousPolicy; 1] = [SimultaneousPolicy::Radial];

    /// The name as written in files.
    pub fn name(self) -> &'static str {
        match self {
            SimultaneousPolicy::Radial => "radial",
        }
    }

    /// The policy named `s` as written in files, if there is one.
    pub fn parse(s: &str) -> Option<SimultaneousPolicy> {
        Self::ALL.into_iter().find(|p| p.name() == s)
    }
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
    Dropcutter(Dropcutter),
    Waterline(Waterline),
    Zlevel(Zlevel),
    Adaptive(Adaptive),
    Engrave(Engrave),
    Vcarve(Vcarve),
    Chamfer(Chamfer),
    Thread(Thread),
    LaserLine(LaserLine),
    LaserFill(LaserFill),
    RotaryRough(RotaryRough),
    RotaryFinish(RotaryFinish),
}

impl OpKind {
    /// The kind's tag in files (`facing`, `dropcutter`, …).
    pub fn name(&self) -> &'static str {
        match self {
            OpKind::Facing(_) => "facing",
            OpKind::Profile(_) => "profile",
            OpKind::Pocket(_) => "pocket",
            OpKind::Drill(_) => "drill",
            OpKind::Dropcutter(_) => "dropcutter",
            OpKind::Waterline(_) => "waterline",
            OpKind::Zlevel(_) => "zlevel",
            OpKind::Adaptive(_) => "adaptive",
            OpKind::Engrave(_) => "engrave",
            OpKind::Vcarve(_) => "vcarve",
            OpKind::Chamfer(_) => "chamfer",
            OpKind::Thread(_) => "thread",
            OpKind::LaserLine(_) => "laser_line",
            OpKind::LaserFill(_) => "laser_fill",
            OpKind::RotaryRough(_) => "rotary_rough",
            OpKind::RotaryFinish(_) => "rotary_finish",
        }
    }

    /// Whether the operation machines a 3D part (a closed mesh: STL, STEP or 3MF), rather than
    /// a drawing's curves or the stock alone.
    pub fn needs_solid(&self) -> bool {
        matches!(
            self,
            OpKind::Dropcutter(_)
                | OpKind::Waterline(_)
                | OpKind::Zlevel(_)
                | OpKind::RotaryRough(_)
                | OpKind::RotaryFinish(_)
        )
    }

    /// Whether the operation may be wrapped onto a cylinder (`tool_axis: wrapped`,
    /// architecture §12.1): the 2D operations of roadmap M7.13 (profile, pocket, drill,
    /// engrave) and the laser's (M7.18). Every kind is listed, so a new one has to say.
    pub fn wraps(&self) -> bool {
        match self {
            OpKind::Profile(_)
            | OpKind::Pocket(_)
            | OpKind::Drill(_)
            | OpKind::Engrave(_)
            | OpKind::LaserLine(_)
            | OpKind::LaserFill(_) => true,
            OpKind::Facing(_)
            | OpKind::Dropcutter(_)
            | OpKind::Waterline(_)
            | OpKind::Zlevel(_)
            | OpKind::Adaptive(_)
            | OpKind::Vcarve(_)
            | OpKind::Chamfer(_)
            | OpKind::Thread(_)
            | OpKind::RotaryRough(_)
            | OpKind::RotaryFinish(_) => false,
        }
    }

    /// Whether the operation turns the part under a tool whose axis changes as it cuts
    /// (`tool_axis: simultaneous`, architecture §12.1): the rotary roughing and finishing, and
    /// they only. Every kind is listed, so a new one has to say.
    pub fn turns_simultaneously(&self) -> bool {
        match self {
            OpKind::RotaryRough(_) | OpKind::RotaryFinish(_) => true,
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
            | OpKind::LaserLine(_)
            | OpKind::LaserFill(_) => false,
        }
    }

    /// Whether the operation takes a `faces` selection of its 3D part (`geometry.select`,
    /// architecture §3 "Face selections"): the waterline, which then finishes only where the
    /// cutter touches the selected faces; the 2.5D operations that take their contours from
    /// picked faces (M2j): `profile`, `pocket` and `chamfer`, which otherwise read a drawing; and
    /// the thread, which is cut on the cylinder the faces lie on (D139, "A thread's faces").
    /// Every other kind refuses `faces` as `unsupported`. This is what the job accepts; a
    /// strategy that does not read the faces yet refuses them itself, located at the selection.
    pub fn reads_faces(&self) -> bool {
        matches!(
            self,
            OpKind::Waterline(_)
                | OpKind::Profile(_)
                | OpKind::Pocket(_)
                | OpKind::Chamfer(_)
                | OpKind::Thread(_)
        )
    }

    /// Whether the operation takes an `edges` selection of a STEP part (`geometry.select`, D137,
    /// M2j.14): the chamfer, which bevels the picked edges. Every other kind, and a mesh part,
    /// refuses `edges` as `unsupported`. This is what the job accepts; a strategy that does not
    /// read the edges yet refuses them itself, located at the selection.
    pub fn reads_edges(&self) -> bool {
        matches!(self, OpKind::Chamfer(_))
    }

    /// The 3D part the operation's curves are projected onto (`engrave.onto`, M5.14;
    /// `laser_line.onto`, M5.15) and the field that names it, if any.
    pub fn onto(&self) -> Option<(&str, &'static str)> {
        match self {
            OpKind::Engrave(g) => g.onto.as_ref().map(|o| (o.part.as_str(), "engrave")),
            OpKind::LaserLine(l) => l.onto.as_ref().map(|o| (o.part.as_str(), "laser_line")),
            _ => None,
        }
    }

    /// The id of the part named by [`OpKind::onto`], to change it.
    pub fn onto_part_mut(&mut self) -> Option<&mut String> {
        match self {
            OpKind::Engrave(g) => g.onto.as_mut().map(|o| &mut o.part),
            OpKind::LaserLine(l) => l.onto.as_mut().map(|o| &mut o.part),
            _ => None,
        }
    }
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
/// the curves themselves (`on`). On a 3D part it runs round the closed loops of its picked
/// walls (`faces`), or round its silhouette seen along the tool axis (`all`); the faces give the
/// side and, when `heights.bottom` is unset, the bottom: the walls' lowest point, or the part's.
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
    /// Isolation passes (PCB isolation milling, roadmap M5.9): with `side: outside` only, the
    /// tool runs `passes` loops around the regions (the copper), the first touching them, each
    /// further one the cut's width less `overlap` of it further out. The cut is as wide as the
    /// tool at the depth: a flat end mill's diameter, or a V-bit's or an engraver's width at
    /// `heights.bottom` below the stock top, which they cut into: a `heights.top` other than
    /// the stock top is `unsupported`, as is any `heights.top` where the stock top is not known
    /// from the setup alone (a stock from a part or a mesh, or a cylinder). Gaps narrower
    /// than that width are not cut (an `unreachable` warning with their places). It
    /// cuts in one level unless `heights.step_down` is set. Without it, one loop. A setup with
    /// isolation is verified against its `verify_part`. Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<Isolation>,
}

/// The most isolation passes (roadmap M5.9).
pub const MAX_ISOLATION_PASSES: u32 = 16;

/// Isolation passes of a profile ([`Profile::isolation`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Isolation {
    /// Loops around the regions, from 1 to [`MAX_ISOLATION_PASSES`].
    pub passes: u32,
    /// How much of the cut's width each loop overlaps the one inside it: at least 0, below 1.
    /// Default: 0.
    #[serde(default)]
    pub overlap: f64,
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
    /// The tab's section along the curve. Default: `rect`.
    #[serde(default, skip_serializing_if = "TabShape::is_rect")]
    pub shape: TabShape,
}

impl TabShape {
    /// Whether this is the default, `rect`, which a job leaves unwritten (D27: jobs from before
    /// D149 read and write back unchanged).
    pub fn is_rect(&self) -> bool {
        *self == TabShape::Rect
    }
}

/// The section of a profile's tab along the curve (D149).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TabShape {
    /// `height` over the whole `width`: the cut stops at the tab and resumes beyond it.
    #[default]
    Rect,
    /// A triangle on the tab's span: from `heights.bottom` at both ends of `width` to `height`
    /// at the middle. The tool climbs and descends its flanks at feed, so a flank must be no
    /// steeper than the tool's `max_ramp_angle`.
    Triangle,
}

/// Engraves the selected curves of a 2D part: the tool's tip follows each curve on centre at
/// `heights.bottom`, open curves as they are drawn and closed ones as loops, with an end mill, a
/// V-bit or an engraver, into the stock top (a `heights.top` other than it is unsupported). The
/// line is as wide as the cutter is at that depth, which the run reports. `heights.step_down`
/// cuts deep lines in several passes (default: one pass); the allowances do not apply.
///
/// With `onto`, the curves are engraved into the surface of a 3D part instead of the stock top
/// (projected along the tool axis, +Z): the tool rides on the part's drop-cutter surface along
/// each curve, lowered by `onto.depth`, so no point of it cuts deeper than that below the
/// surface along the axis, whatever the slope. `heights.bottom` is then the lowest the tip goes
/// (default: the stock bottom), and `heights.top` does not apply.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Engrave {
    /// The 3D part whose surface the curves are engraved into. Default: none, the stock top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onto: Option<Onto>,
}

/// The surface an engraving is projected onto (M5.14).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Onto {
    /// A `parts[].id` of a 3D part (STL, STEP or 3MF); the operation's `geometry.part` stays the
    /// drawing whose curves are engraved.
    pub part: String,
    /// How deep (mm) the tool cuts below the surface, along the tool axis; above 0 and at most
    /// the tool's cutting length (`flute_length`). With a V-bit or an engraver it also sets the
    /// line's width, `tip + 2 depth tan(angle / 2)` where the surface is level, which the run
    /// reports.
    pub depth: f64,
}

/// Bevels the top edges of the selected regions of a 2D part with the flank of a chamfer mill
/// or V-bit, in one pass or, with `heights.step_down`, in passes of growing depth along the same
/// path. The edges lie at the stock top: a `heights.top` other than it is `unsupported`. The
/// bevel is `width` wide across the tool axis and `width` / tan(half the tool's included
/// angle) deep, so a 90° tool cuts it as deep as wide. `heights.bottom`, when set, is the floor
/// beside the edges: a tip that would run below it, or below the stock's bottom, is an error.
/// Where a wall is narrower than the bevels cut into it, its top is cut away: a warning
/// (`bevels_meet`) with the place and how far the edge drops. Each pass leaves the cut straight
/// up at feed, so a `linking.lead_out` is `unsupported`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chamfer {
    /// Width of the bevel (mm), measured from the edge across the tool axis; above 0.
    pub width: f64,
    /// How far (mm) the tip runs below the bevel's lower end, so that the flank cuts the edge
    /// and not the tip, where a cone hardly cuts; at least 0. The tool centre then runs the
    /// cone's radius at that height away from the wall. Default: 0.5.
    #[serde(default = "chamfer_tip_offset")]
    pub tip_offset: f64,
    /// Default: `outside`.
    #[serde(default)]
    pub side: ChamferSide,
    /// Default: `climb`.
    #[serde(default)]
    pub direction: CutDirection,
}

pub const CHAMFER_TIP_OFFSET: f64 = 0.5;

/// Thread milling (M5.44): an ISO metric thread (the ISO 68-1 basic profile of `major_d` and
/// `pitch`, 60° flanks) cut with a thread mill at every selected full circle of a 2D drawing:
/// inside a drilled hole (`internal`) or around a boss (`external`). The thread runs from
/// `heights.top` (default the stock top) down to `heights.bottom`, the lowest the tool's tip
/// goes; each radial pass is one helix turn per pitch with an arc lead-in and lead-out
/// (`strategy::thread`). The thread mill's own leads replace the linking's: a
/// `linking.lead_in`, `lead_out` or a ramp or helix entry is `unsupported`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    /// The thread's major (nominal) diameter D (mm): 6 for M6. Above 0.
    pub major_d: f64,
    /// The thread's pitch P (mm), the axial distance between neighbouring crests: 1 for M6
    /// coarse. Above 0.
    pub pitch: f64,
    /// Default: `internal`.
    #[serde(default)]
    pub side: ThreadSide,
    /// Default: `right`.
    #[serde(default)]
    pub hand: ThreadHand,
    /// Default: `climb`.
    #[serde(default)]
    pub direction: CutDirection,
    /// Radial passes, the depth of the thread split evenly between them; 1 to 100. Default: 1.
    #[serde(default = "thread_passes")]
    pub passes: u32,
    /// Only circles with a diameter in [min, max] (mm) are threaded. Default: every circle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameters: Option<[f64; 2]>,
}

/// The most radial passes of a thread.
pub const MAX_THREAD_PASSES: u32 = 100;

fn thread_passes() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSide {
    /// A tapped hole: each circle is the drilled hole, at least the thread's minor diameter
    /// and below its major diameter.
    #[default]
    Internal,
    /// A bolt's thread: each circle is the boss, above the thread's minor diameter and at most
    /// its major diameter, with room around it for the tool.
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadHand {
    /// Tightens turning clockwise, seen from the head: the usual thread.
    #[default]
    Right,
    Left,
}

fn chamfer_tip_offset() -> f64 {
    CHAMFER_TIP_OFFSET
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChamferSide {
    /// The regions are the part that remains: the tool runs outside their outer boundaries and
    /// inside their holes, and bevels the regions' edges.
    #[default]
    Outside,
    /// The regions are cut out (pockets, holes): the tool runs inside them and bevels the
    /// edges of the material around them.
    Inside,
}

/// A laser follows the selected curves of a drawing on centre, at a fixed focus height
/// (`heights.top`, default the stock top), at `power` and the operation's cut feed: engraving
/// in one pass, cutting in several, with the focus lowered by `focus_step` after each. Open
/// curves run in the direction they are drawn, closed ones as loops from their first vertex.
/// The operation's tool is a laser of the job's `lasers`; `feeds.rpm` is 0 (a laser has no
/// spindle speed) and `feeds.plunge` is the feed of the focus steps.
///
/// With `onto`, the curves are projected along the tool axis (+Z) onto the surface of a 3D part
/// instead, and the focus follows that surface under them, as fast along Z as the machine's Z
/// axis allows at the cut feed; `focus_step` lowers it below the surface after each pass, and
/// `heights.top` does not apply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaserLine {
    /// The beam's power while it burns, a fraction of the machine's full power, above 0 and at
    /// most 1, within the laser's and the machine's power range.
    pub power: f64,
    /// How many times each curve is burnt; at least 1. Default: 1.
    #[serde(default = "one_pass")]
    pub passes: u32,
    /// How far (mm) the focus is lowered after each pass, to follow a cut into the material;
    /// at least 0. Default: 0 (every pass at the focus height).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub focus_step: f64,
    /// The 3D part whose surface the focus follows. Default: none, a fixed focus height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onto: Option<LaserOnto>,
}

/// The surface a laser line is projected onto (M5.15).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaserOnto {
    /// A `parts[].id` of a 3D part (STL, STEP or 3MF); the operation's `geometry.part` stays the
    /// drawing whose curves are burnt.
    pub part: String,
    /// How far (mm) the focus may lie from the surface under the curve, along the tool axis,
    /// before the run warns that the line is burnt out of focus there; above 0. It is the
    /// laser's depth of focus for the line it should burn, which the operator knows.
    pub focus_tolerance: f64,
}

fn one_pass() -> u32 {
    1
}

// Exact comparison: the field is left out of a file only when it holds the default itself.
fn is_zero_f64(x: &f64) -> bool {
    *x == 0.0
}

/// A laser fills the selected closed regions of a drawing with parallel raster lines at a fixed
/// focus height (`heights.top`, default the stock top), back and forth, at `power` and the
/// operation's cut feed. Each line runs `overscan` past the region at both ends with the beam
/// off, so the head is at speed where it burns, and steps over to the next line there, with the
/// beam off. The operation's tool is a laser of the job's `lasers`; `feeds.rpm` is 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaserFill {
    /// The beam's power while it burns, a fraction of the machine's full power, above 0 and at
    /// most 1, within the laser's and the machine's power range.
    pub power: f64,
    /// Distance (mm) between raster lines; above 0. Default: half the laser's spot diameter,
    /// so every point of the region, also where its boundary runs nearly along the lines, lies
    /// within half a spot of a burnt line. Lines further apart than the spot leave unburnt
    /// strips between them (a warning).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    /// Line direction in degrees from +X, counter-clockwise seen from +Z. Default: 0.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub angle: f64,
    /// How far (mm) each line runs past the region at both ends with the beam off; at least 0.
    /// Default: 2.
    #[serde(default = "laser_overscan")]
    pub overscan: f64,
}

/// The default `overscan` of `laser_fill` (mm).
pub const LASER_OVERSCAN: f64 = 2.0;

fn laser_overscan() -> f64 {
    LASER_OVERSCAN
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
    /// Feed modulation: each cutting move's feed is scaled so that the largest chip it cuts is
    /// the chip at the nominal engagement of `stepover` (slower where the tool engages more,
    /// as in corners, faster where it engages less), within 0.2 to 3 times `feeds.cut` and the
    /// machine's limits. The paths stay the same. With `rest`, the engagement is read on the
    /// material the setup's earlier operations left.
    /// Default: false (every move at `feeds.cut`).
    #[serde(default)]
    pub feed_modulation: bool,
    /// Rest machining: machine only the material the earlier operations of the setup left
    /// (the enabled ones before this one, in order), inside this pocket's regions. Needs an
    /// enabled operation before it in the setup. Default: false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rest: bool,
    /// Makes this pocket clear the flat floor of a V-carving (`vcarve` with `flat_bottom`, or
    /// an inlay's plug): the `operations[].id` of a carving later in the same setup. The
    /// pocket then takes its part, regions, `heights.bottom` and `heights.allowance_xy` from
    /// that carving at planning time: the carving's own (a plug's derived from its pocket, D79),
    /// its floor, and the wall allowance `(F − S) · tan(angle / 2)` that keeps the end mill off
    /// the sloped walls (`F` the floor's depth, `S` the start depth), so they follow every edit
    /// of the carving. Default: none (the pocket's own geometry and heights).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clears: Option<String>,
}

impl Default for Pocket {
    fn default() -> Self {
        Pocket {
            stepover: POCKET_STEPOVER,
            pattern: PocketPattern::default(),
            angle: 0.0,
            direction: CutDirection::default(),
            feed_modulation: false,
            rest: false,
            clears: None,
        }
    }
}

pub const POCKET_STEPOVER: f64 = 0.4;

/// Which way the passes of a rotary operation run (architecture §12.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RotaryPasses {
    /// Around the rotary axis, one turn of the part per pass, the passes stepping along it.
    #[default]
    Around,
    /// Along the rotary axis, the passes stepping around it.
    Along,
}

/// Roughing of a 3D part around the setup's rotary axis (architecture §12.1, roadmap M7.15):
/// radial levels from the cylinder stock down to the part plus `heights.allowance_xy` and
/// `allowance_z`, at most `heights.step_down` apart, the tool radial
/// (`tool_axis: {"simultaneous": {"policy": "radial"}}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RotaryRough {
    /// Distance between passes as a fraction of the effective tool diameter, as for pockets,
    /// above 0 and at most 1. Default: a pocket's, `POCKET_STEPOVER`.
    #[serde(default = "pocket_stepover")]
    pub stepover: f64,
    /// Default: `around`.
    #[serde(default)]
    pub passes: RotaryPasses,
}

impl Default for RotaryRough {
    fn default() -> Self {
        RotaryRough {
            stepover: POCKET_STEPOVER,
            passes: RotaryPasses::default(),
        }
    }
}

/// Finishing of a 3D part around the setup's rotary axis (architecture §12.1, roadmap M7.14):
/// passes on the radial cutter-location surface, the cutter dropped along radial lines, the
/// tool radial (`tool_axis: {"simultaneous": {"policy": "radial"}}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RotaryFinish {
    /// Distance between passes in **mm** on the stock's surface, above 0 and at most the
    /// effective tool diameter, as a raster's (`dropcutter`). Required.
    pub stepover: f64,
    /// Default: `around`.
    #[serde(default)]
    pub passes: RotaryPasses,
}

fn pocket_stepover() -> f64 {
    POCKET_STEPOVER
}

/// Adaptive clearing (Stage A) of the selected regions of a 2D part down to `heights.bottom`:
/// offset passes with rounded corners, and loops wherever a pass would engage the tool more
/// than `target_engagement_deg` (architecture §3). It plans on the material the setup's
/// earlier enabled operations left (the in-process material), so it clears only what remains.
/// It enters closed material with pairs of vertical plunges of its own, or from places free of
/// material: `linking.entry` and the leads do not apply to it, and a tool that cannot plunge
/// needs an open side or a hole where it enters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Adaptive {
    /// The largest radial engagement of any level move, in degrees, from 10 to 180 (180: a full
    /// slot). Default: 90.
    #[serde(default = "adaptive_target")]
    pub target_engagement_deg: f64,
    /// Distance between passes as a fraction of the effective tool diameter, above 0 and at
    /// most 0.5; a straight pass at it must engage at least 2° less than the target. Default:
    /// 0.2.
    #[serde(default = "adaptive_stepover")]
    pub stepover: f64,
    /// The radius (mm) the corners of the inner passes are rounded with, used up to the tool
    /// radius and never below `corner_radius`; 0 or more. Default: the tool radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing_radius: Option<f64>,
    /// The radius (mm) the corners of the pass along the walls keep, from 0.2 mm to the tool
    /// radius; what it leaves in the walls' corners is reported (`engagement_limited`).
    /// Default: a twentieth of the tool diameter, at least 0.2 mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f64>,
    /// The radius (mm) of a corner loop or groove circle, from 0.2 mm to the tool radius.
    /// Default: the tool radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_radius: Option<f64>,
    /// Default: `climb`.
    #[serde(default)]
    pub direction: CutDirection,
    /// Each move's feed is scaled by the engagement it was planned with, at equal maximum chip
    /// load with a straight pass at `stepover`, within 0.2 to 3 times `feeds.cut` and the
    /// machine's limits. Default: true.
    #[serde(default = "yes")]
    pub feed_modulation: bool,
}

impl Default for Adaptive {
    fn default() -> Self {
        Adaptive {
            target_engagement_deg: ADAPTIVE_TARGET_DEG,
            stepover: ADAPTIVE_STEPOVER,
            smoothing_radius: None,
            corner_radius: None,
            loop_radius: None,
            direction: CutDirection::default(),
            feed_modulation: true,
        }
    }
}

/// Adaptive clearing's default engagement target (degrees) and its range.
pub const ADAPTIVE_TARGET_DEG: f64 = 90.0;
pub const ADAPTIVE_MIN_TARGET_DEG: f64 = 10.0;
pub const ADAPTIVE_MAX_TARGET_DEG: f64 = 180.0;
/// Adaptive clearing's default stepover and its largest (fractions of the diameter).
pub const ADAPTIVE_STEPOVER: f64 = 0.2;
pub const ADAPTIVE_MAX_STEPOVER: f64 = 0.5;
/// How much (degrees) less than the target a straight pass at the stepover must engage.
pub const ADAPTIVE_STEPOVER_HEADROOM_DEG: f64 = 2.0;
/// The smallest corner and loop radius (mm).
pub const ADAPTIVE_MIN_RADIUS: f64 = 0.2;

fn adaptive_target() -> f64 {
    ADAPTIVE_TARGET_DEG
}

fn adaptive_stepover() -> f64 {
    ADAPTIVE_STEPOVER
}

impl Adaptive {
    /// The smoothing, corner and loop radii (mm) for a tool of effective diameter `d`: the
    /// given ones, else the defaults the format names.
    pub fn radii(&self, d: f64) -> (f64, f64, f64) {
        (
            self.smoothing_radius.unwrap_or(0.5 * d),
            self.corner_radius
                .unwrap_or((0.05 * d).max(ADAPTIVE_MIN_RADIUS)),
            self.loop_radius.unwrap_or(0.5 * d),
        )
    }
}

/// V-carving of the selected regions of a 2D part with a V-bit: the tool follows each region's
/// medial axis (its centre lines) at the depth where the bit is as wide as the region, so its
/// flanks cut the drawn outline `start_depth` below the stock top (default: at the top) and
/// sloped walls below it, and sharp corners stay sharp. The depth at a place where the region
/// is `w` wide is `start_depth + (w − tip_d) / 2 / tan(angle / 2)` below the stock top. The
/// carving counts from the stock top: a `heights.top` other than it is `unsupported`.
///
/// The depth is limited by the bit's cutting depth (the height of its cone, at most its flute
/// length) and by `heights.bottom` when given (the operation's maximum depth; default: none),
/// both measured from the stock top. Where the region is wider than the bit cuts at the limit,
/// the tool follows the centre line at the limit and the walls beside it are not cut: each such
/// place is a warning (`depth_limited`, `unreachable`). `heights.step_down` cuts in passes that
/// far apart (default: one pass at full depth). The allowances do not apply, and the tool
/// enters by plunging: a ramp or helix entry and leads are `unsupported`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Vcarve {
    /// Flat-bottom mode: `heights.bottom` (then required) is the carving's flat floor instead
    /// of a depth limit. Where a region is wider than the bit cuts at the floor's depth `F`
    /// (the stock top less `heights.bottom`), the bit follows the outline at the distance
    /// `tip_d / 2 + (F − start_depth) · tan(angle / 2)` with its tip on the floor, so its flank
    /// cuts the wall from the outline down to the floor; where the region is narrower (and into
    /// every sharp corner) it follows the centre line at the depth it fits, as without the
    /// mode. The bit does not clear the floor. That is the work of the setup's operations
    /// before this one, with end mills on the same curves:
    ///
    /// - a `pocket` with the same `heights.bottom` and `heights.allowance_xy` of
    ///   `(F − start_depth) · tan(angle / 2)`, which keeps the end mill off the sloped walls;
    /// - for the corners that end mill cannot enter, a `pocket` with `rest` and a smaller end
    ///   mill, with the same bottom and allowance.
    ///
    /// This operation comes last and reads the material the earlier ones left: every place of
    /// the floor that still stands is an `unreachable` warning with its location. The floor
    /// may not lie below the bit's cutting depth. With `heights.step_down` the levels are at
    /// most half a step apart: a level's outline pass lies further in than the one before,
    /// where the material stands higher, and its tip cuts twice the levels' spacing, so no pass
    /// cuts deeper than the step. Default: false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flat_bottom: bool,
    /// How far below the stock top (mm, at least 0) the walls meet the regions' outlines; the
    /// cone cuts above that depth too, into the material beside the outline, up to the stock
    /// top. With a start depth `S` the tip runs `S + (r − tip_d / 2) / tan(angle / 2)` deep
    /// where the region's clearance (the distance from the centre line to the outline) is `r`,
    /// and the carving at a depth `z` above `S` is the region grown by `(S − z) · tan(angle / 2)`:
    /// the walls go on at the bit's angle past the outline up to the stock top. Below `S` it is
    /// the region shrunk by `(z − S) · tan(angle / 2)`, as a carving from the top is. The depth
    /// limits and the flat floor are measured from the stock top, so the start depth moves only
    /// the walls; it must lie above both, else nothing is left to carve.
    ///
    /// This is the plug of an inlay (D79): carved around the mirrored design (the design's
    /// shapes are islands of the region), the material that stands at the depth `z < S` is the
    /// design shrunk by `(S − z) · tan(angle / 2)`, which is the pocket's (a carving from the
    /// top of the design, with a floor `Df` deep) at the depth `S − z`. With the plug's start
    /// depth `S = Df − glue_gap` and the plug turned over into the pocket, the walls meet and
    /// the plug's face stays `glue_gap` above the pocket's floor. Corners, for a sharp bit:
    ///
    /// - a sharp convex corner of the design stays sharp on the plug at every depth: the
    ///   region's reflex corner there stays sharp as the region grows (equally, a corner of the
    ///   design rounded with a radius below the shrinking comes out sharp), as the pocket's
    ///   convex corner stays sharp as it shrinks;
    /// - a concave corner of the design is rounded on the plug with the radius `(S − z) ·
    ///   tan(angle / 2)` about the drawn corner, the radius of the pocket's corner at the depth
    ///   `S − z`: the two meet as the walls do.
    ///
    /// A tip flat of radius `a` leaves material on the plug's concave corners where that radius
    /// is below `a`, and rounds the pocket's convex corners with `a` at every depth while the
    /// plug's stay sharp: a pocket and plug cut with a flat-tipped bit meet at the corners
    /// before the walls do. Default: 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub start_depth: f64,
    /// Makes this carving the plug of an inlay (D79): linked to the pocket, the flat-bottom
    /// `vcarve` of the design in another setup, from which it takes its regions, V-bit and
    /// depths at planning time ([`Inlay`]). Default: none (an ordinary carving).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inlay: Option<Inlay>,
}

/// The plug of a V-carved inlay (D79): a pocket (female) and a plug (male) carved from the
/// mirrored design and glued together, each on its own board, in two setups of one job.
///
/// The pocket is an ordinary flat-bottom `vcarve` of the design, with its floor `Df` below its
/// stock top. The plug is a `vcarve` carrying this link and stores only its own values: at
/// planning time it takes the pocket's regions (mirrored, and inverted within `margin`), its
/// V-bit and its floor depth `Df`, and carves with the start depth `S = Df − glue_gap`, so its
/// walls meet the drawn outline `S` below its top; an edit of the pocket moves the plug at the
/// next plan. Turned over into the pocket, the plug's walls meet the pocket's and its face
/// stays `glue_gap` above the pocket's floor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Inlay {
    /// The pocket: the `operations[].id` of an enabled flat-bottom `vcarve` in another setup,
    /// carved from its stock top (`start_depth` 0).
    pub of: String,
    /// The room left for glue between the plug's face and the pocket's floor (mm): above 0 and
    /// below the pocket's floor depth `Df`.
    pub glue_gap: f64,
    /// The plug's flat floor below its stock top (mm), the depth the plug's background is
    /// cleared to; deeper than the start depth `S`, so the plug's board stays clear of the
    /// pocket's when the walls meet.
    pub depth: f64,
    /// How far around the design the plug's background is carved (mm, above 0): the plug's
    /// regions are the design grown by `margin`, less the design.
    pub margin: f64,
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
    /// Pecks of `depth` mm, retracting to `safe_z` after each (G83 semantics, as plain moves).
    Peck { depth: f64 },
}

/// Drop-cutter raster finishing of a 3D part (architecture §3): parallel passes across the
/// stock, the tool tip riding on the part. `heights.bottom` is the lowest the tip goes (default
/// the stock bottom); `top` and `step_down` do not apply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dropcutter {
    /// Distance between passes in **mm**, above 0 and at most the effective tool diameter.
    /// Unlike the clearing operations' fraction of the diameter: a finishing stepover is chosen
    /// for the scallop it leaves, `R − √(R² − (s/2)²)` for a ball, which is a length. Required.
    pub stepover: f64,
    /// Pass direction in degrees from +X, counter-clockwise seen from +Z. Default: 0.
    #[serde(default)]
    pub angle: f64,
    /// `zigzag` joins each pass to the next where the move stays on the part; `one_way` cuts
    /// every pass in the same direction. Default: `zigzag`.
    #[serde(default)]
    pub pattern: FacingPattern,
    /// Cut only where the part's slope lies in this range (D53), for example `{"max_deg": 45}`
    /// beside a waterline with `{"min_deg": 45}` for the steep rest. Default: everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope: Option<Slope>,
    /// Rest machining: machine only the material the earlier operations of the setup left,
    /// keeping the passes where that material stands above the finished surface (architecture
    /// §3). Needs an enabled operation before it in the setup. Default: false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rest: bool,
}

/// Waterline finishing of a 3D part (architecture §3): closed loops of constant height from one
/// step below `heights.top` (default the part's top) down to `heights.bottom` (default the
/// part's lowest point), at most `heights.step_down` apart (default a quarter of the diameter).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Waterline {
    /// `climb`: the part on the right of the travel; `conventional`: on the left. Default:
    /// `climb`.
    #[serde(default)]
    pub direction: CutDirection,
    /// A level at every horizontal upward face of the part (plus `allowance_z`), besides the
    /// evenly spaced ones. Default: true.
    #[serde(default = "yes")]
    pub flat_levels: bool,
    /// Cut only where the part's slope lies in this range (D53), for example `{"min_deg": 45}`
    /// beside a raster with `{"max_deg": 45}` for the shallow rest. Default: everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope: Option<Slope>,
    /// The order the loops are cut in (M2h.14): `level`, every loop of a level before the next
    /// level down; `region`, each stack of loops nested level to level down to its bottom before
    /// the next stack. Default: `level` (left out of the file).
    #[serde(default, skip_serializing_if = "WaterlineOrder::is_level")]
    pub order: WaterlineOrder,
    /// Distance between levels along the surface in **mm** (M2m.9), above 0 and at most the
    /// effective tool diameter: the levels lie closer where the finished faces are shallow, so
    /// that the surface between two levels is at most this long, and at most
    /// `heights.step_down` apart. Default: none, the levels evenly spread at most
    /// `heights.step_down` apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stepover: Option<f64>,
}

/// The order of a waterline's loops (M2h.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaterlineOrder {
    /// Level by level, top first; each level's loops nearest first.
    #[default]
    Level,
    /// Stack by stack: the loops nested from one level to the next form a stack, cut down to its
    /// bottom before the next stack, nearest first.
    Region,
}

impl WaterlineOrder {
    /// The default, which the file leaves out.
    pub fn is_level(&self) -> bool {
        *self == WaterlineOrder::Level
    }
}

impl Default for Waterline {
    fn default() -> Self {
        Waterline {
            direction: CutDirection::default(),
            flat_levels: true,
            slope: None,
            order: WaterlineOrder::default(),
            stepover: None,
        }
    }
}

/// Z-level roughing of a 3D part (architecture §3): the stock cleared level by level from
/// `heights.top` (default the stock top) down to `heights.bottom` (default the part's lowest
/// point), at most `heights.step_down` apart, leaving the allowances on the part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Zlevel {
    /// Distance between passes as a fraction of the effective tool diameter, as for pockets,
    /// above 0 and at most 0.5 (so the innermost ring leaves no island). Default: 0.4.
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
    /// Rest machining: machine only the material the earlier operations of the setup left,
    /// clearing on each level only where it remains (architecture §3). Needs an enabled
    /// operation before it in the setup. Default: false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rest: bool,
    /// Adaptive passes: each level is cleared with adaptive clearing's passes (as the
    /// `adaptive` kind clears a drawing's region, with these parameters) instead of offset or
    /// zigzag passes, so no level move engages the tool more than
    /// `adaptive.target_engagement_deg`. Each level plans on the material the setup's earlier
    /// enabled operations left there. With it, `stepover`, `pattern`, `angle` and `direction`
    /// above stay at their defaults (the passes take `adaptive.stepover` and
    /// `adaptive.direction`), `rest` stays false (the levels already clear only what is left),
    /// the tool is a flat end mill, and `linking.entry` does not apply: closed material is
    /// entered with pairs of vertical plunges, as the `adaptive` kind enters. Default: none
    /// (offset or zigzag passes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive: Option<Adaptive>,
}

impl Default for Zlevel {
    fn default() -> Self {
        Zlevel {
            stepover: POCKET_STEPOVER,
            pattern: PocketPattern::default(),
            angle: 0.0,
            direction: CutDirection::default(),
            rest: false,
            adaptive: None,
        }
    }
}

/// The largest Z-level stepover (a fraction of the diameter).
pub const ZLEVEL_MAX_STEPOVER: f64 = 0.5;

/// A range of the part's slope (D53). A facet's slope is the angle in degrees between its
/// outward normal and the tool axis: 0 on a floor, 90 on a vertical wall. Faces turned down
/// (overhangs, the part's underside) are in no range: a tool along the axis cannot reach them.
/// A cutter position lies in the range when its footprint (the disc of the cutter's radius and
/// the radial allowance about its axis) covers part of a facet whose slope lies in the range,
/// so a raster up to 45° and a waterline from 45° overlap along the boundary (architecture §3).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Slope {
    /// The least slope (degrees, 0 to 90). Default: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_deg: Option<f64>,
    /// The greatest slope (degrees, 0 to 90). Default: 90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_deg: Option<f64>,
}

impl Slope {
    /// The range in degrees, an unset end at 0 or 90.
    pub fn range(&self) -> (f64, f64) {
        (self.min_deg.unwrap_or(0.0), self.max_deg.unwrap_or(90.0))
    }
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
    /// With a `faces` selection, the part file its indices count in: the lower-case hex
    /// SHA-256 of the file when the faces were chosen (`parts[].source.sha256` then). Required
    /// with `faces` and unset otherwise. A face is known by its index (or a mesh's by one of
    /// its triangles) alone, which says nothing once the file is another one: when this
    /// differs from the part's `sha256`, the selection is refused (`selection_stale`) until
    /// the faces are chosen again, never counted in the new file. Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces_sha256: Option<String>,
    /// How closed curves that cross, overlap or touch are read where the operation reads
    /// regions (D97). Default: `refuse`.
    #[serde(default, skip_serializing_if = "Overlaps::is_refuse")]
    pub overlaps: Overlaps,
    /// A line of text to engrave instead of a drawing's curves (`engrave` only, D78): laid out
    /// with a single-line font into curves the operation follows as it follows a drawing's.
    /// With `text`, `part`, `select` and `overlaps` stay unset. Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
}

/// A line of engraved text (architecture §3 "Engraved text", D78). It lies in the plane of the
/// setup's workpiece frame normal to the tool axis, at the stock top as a drawing's curves do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// The line engraved: one line (no control characters), at most 4096 characters, not only
    /// spaces.
    pub content: String,
    /// A single-line font by its file stem: `<stem>.svg` (an SVG 1.1 font) or `<stem>.jhf` (a
    /// Hershey font) in the directory `PATHCRAFT_FONTS_DIR` names. Fonts are never part of a
    /// job or of PathCraft (golden rule 8). ASCII letters, digits, `-` and `_`, at most 64.
    pub font: String,
    /// The height of the font's capital letters (mm); above 0 and at most 1000.
    pub size: f64,
    /// Space added between letters (mm), either sign, at most 1000 in size. Default: 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub spacing: f64,
    /// Which point of the line `at` places. Default: `left`.
    #[serde(default, skip_serializing_if = "TextAlign::is_left")]
    pub align: TextAlign,
    /// Where the line's alignment point lies on its baseline: x and y in the setup's workpiece
    /// frame (mm).
    pub at: [f64; 2],
}

/// Which point of a line of text its `at` places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    /// The start of the first letter.
    #[default]
    Left,
    /// Halfway along the line.
    Center,
    /// The end of the line (the last letter's advance).
    Right,
}

impl TextAlign {
    pub fn is_left(&self) -> bool {
        *self == TextAlign::Left
    }
}

/// How an operation reads closed curves of a drawing that cross, overlap or touch (D97).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Overlaps {
    /// Such curves are an error, located at the curves (architecture §3).
    #[default]
    Refuse,
    /// Different closed curves that cross, overlap or touch are read as their union (nonzero,
    /// as SVG paints them) before the regions are nested; a curve that crosses itself is still
    /// an error. Only operations that read regions take it: profile `inside` and `outside`,
    /// pocket, adaptive, chamfer and laser_fill. Not yet implemented: every operation refuses
    /// it as `unsupported` until the strategies read it.
    Join,
}

impl Overlaps {
    pub fn is_refuse(&self) -> bool {
        *self == Overlaps::Refuse
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    #[default]
    All,
    /// Faces of a 3D part (architecture §3 "Face selections"). For a STEP part the entries are
    /// face indices, from 0: its B-rep faces, its solids in the order of the file's entity names
    /// and each solid's faces in the order of its shell. For an STL or 3MF part the entries are
    /// triangle indices, from 0 in the file's order: each names the planar face that holds that
    /// triangle (any triangle of it, each face once; the facets of curved surfaces are none).
    /// With it, `geometry.faces_sha256` names the file the entries count in. Only an operation that
    /// reads faces takes it ([`OpKind::reads_faces`]).
    Faces(Vec<u32>),
    /// Edges of a STEP part by index, from 0 (D137, M2j.14): its B-rep edges in the order the
    /// import counts them from the file (`pathcraft_import::step::StepReport::edges`),
    /// independent of the tessellation. With it, `geometry.faces_sha256` names the file the
    /// entries count in. Only an operation that reads edges takes it ([`OpKind::reads_edges`]);
    /// a mesh part has no edges.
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
    /// Helix of radius `r` (mm) at `angle` degrees. With `or_plunge` (D164 (b); default
    /// false), an area whose first cut has no room for the helix is entered with a plunge
    /// instead, and an info names it; a tool that cannot plunge still gets the error there.
    Helix {
        r: f64,
        angle: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        or_plunge: bool,
    },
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
