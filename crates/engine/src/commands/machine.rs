//! `machine.list`: the machine library the front end loaded (architecture §5, §9).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use pathcraft_job::Axis;
use pathcraft_job::RotaryRange;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

pub struct List;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {}

/// One machine axis.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AxisSummary {
    /// The axis letter (X, Y, Z, A, B, C).
    pub name: String,
    /// `linear` or `rotary`.
    pub kind: String,
    /// The direction it moves the tool relative to the workpiece (linear) or turns about
    /// (rotary), in machine coordinates.
    pub dir: [f64; 3],
    /// A linear axis's travel: from `min` to `max`, mm (absent for a rotary axis).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// A rotary axis's range, `[min, max]` in degrees; absent for a linear axis and for a
    /// rotary axis that turns without limit (`continuous`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_deg: Option<[f64; 2]>,
    /// A rotary axis that turns without limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continuous: bool,
    /// A rotary axis that turns the part (on the part side of the kinematic chain), which a
    /// setup can hold its part on (`workholding.rotary.joint`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub part_side: bool,
    /// A rotary unit that can be taken off the table (D44): a setup says whether it is mounted
    /// (`rotary_mounted`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removable: bool,
}

/// One machine of the library.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MachineSummary {
    pub id: String,
    pub name: String,
    /// The controller dialect its programs are posted for.
    pub dialect: String,
    /// Every axis, in the order of the machine file.
    pub axes: Vec<AxisSummary>,
    /// The kinds of head it carries (M2m.15): `spindle`, then `laser` when it has one.
    pub heads: Vec<String>,
    /// The spindle's slowest and fastest speed, rpm (M2l.19: what a feed estimate's speed is
    /// held within).
    pub min_rpm: f64,
    pub max_rpm: f64,
    /// The highest feed of cutting moves, mm/min (`feeds.max_cut`).
    pub max_cut: f64,
    /// The machine has a laser head (its definition has a `laser`), which laser operations
    /// need; absent when it has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub laser: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Where the front end found it: `builtin:machines/<file>` for the built-in library, else
    /// the machine file's path (absent when the front end does not say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The machine files of the same id it hides, lower in the lookup order (the user's
    /// configuration directory, the built-in library), nearest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<String>,
}

impl Command for List {
    const ID: &'static str = "machine.list";
    type Params = ListParams;
    type Output = Vec<MachineSummary>;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "List the machines of the machine library, with their dialect and axes (a \
                      linear axis with its travel, a rotary one with its range and whether it turns the part)."
                .into(),
            body: "The library is what the front end loaded at start, sorted by id. An id is \
                   looked up in `--machines` or `$PATHCRAFT_MACHINES`, then in `machines/` of the \
                   user's configuration directory, then in the built-in library; `source` names \
                   the file a machine came from and `shadows` the files of the same id it hides. \
                   A job names its machine by one of these ids (`job.new`, or `/machine` with \
                   `job.edit`). Call it to choose a machine for a new job, or to see the travel \
                   a job's stock and fixtures must fit in: X, Y and Z travel are in mm, in \
                   machine coordinates. A rotary axis gives its range in degrees (none when \
                   continuous), `part_side` when it turns the part, which a setup's rotary \
                   workholding names, and `removable` when it is a unit a setup mounts or not \
                   (`rotary_mounted`, D44). `laser` says that the machine has a laser head, which \
                   laser operations need. The dialect is the controller's G-code dialect the post \
                   writes for and the oracle reads with."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "The library".into(),
                before: vec![],
                params: serde_json::json!({}),
                expect: Expect::Ok(Some(serde_json::json!([{
                    "id": "generic-grbl-300x300",
                    "name": "Generic GRBL router 300x300",
                    "dialect": "grbl-1.1",
                    "axes": [
                        { "name": "X", "kind": "linear", "dir": [1.0, 0.0, 0.0], "min": 0.0, "max": 300.0 },
                        { "name": "Y", "kind": "linear", "dir": [0.0, 1.0, 0.0], "min": 0.0, "max": 300.0 },
                        { "name": "Z", "kind": "linear", "dir": [0.0, 0.0, 1.0], "min": -80.0, "max": 0.0 }
                    ],
                    "heads": ["spindle"],
                    "min_rpm": 8000.0,
                    "max_rpm": 24000.0,
                    "max_cut": 4000.0,
                    "notes": "A generic 3-axis desktop router for tests and examples; not a product. Limits are typical values, check your machine."
                }]))),
            }],
        }
    }

    fn run(ctx: &mut Ctx, _: ListParams) -> Result<Output<Vec<MachineSummary>>, CommandError> {
        Ok(Output::new(
            ctx.machines
                .values()
                .map(|m| {
                    let source = ctx.machine_sources.get(&m.id);
                    MachineSummary {
                        id: m.id.clone(),
                        name: m.name.clone(),
                        dialect: m.controller.dialect.clone(),
                        axes: m
                            .axes
                            .iter()
                            .map(|a| match a {
                                Axis::Linear {
                                    name,
                                    dir,
                                    min,
                                    max,
                                    ..
                                } => AxisSummary {
                                    name: name.clone(),
                                    kind: "linear".to_owned(),
                                    dir: *dir,
                                    min: Some(*min),
                                    max: Some(*max),
                                    range_deg: None,
                                    continuous: false,
                                    part_side: false,
                                    removable: false,
                                },
                                Axis::Rotary {
                                    name,
                                    dir,
                                    range,
                                    removable,
                                    ..
                                } => AxisSummary {
                                    name: name.clone(),
                                    kind: "rotary".to_owned(),
                                    dir: *dir,
                                    min: None,
                                    max: None,
                                    range_deg: match range {
                                        RotaryRange::Limited { min, max } => Some([*min, *max]),
                                        RotaryRange::Continuous(_) => None,
                                    },
                                    continuous: matches!(range, RotaryRange::Continuous(_)),
                                    part_side: m.kinematics.part_side.contains(name),
                                    removable: *removable,
                                },
                            })
                            .collect(),
                        heads: std::iter::once("spindle")
                            .chain(m.laser.as_ref().map(|_| "laser"))
                            .map(str::to_owned)
                            .collect(),
                        min_rpm: m.spindle.min_rpm,
                        max_rpm: m.spindle.max_rpm,
                        max_cut: m.feeds.max_cut,
                        laser: m.laser.is_some(),
                        notes: m.notes.clone(),
                        source: source.map(|s| s.from.clone()),
                        shadows: source.map(|s| s.shadows.clone()).unwrap_or_default(),
                    }
                })
                .collect(),
        ))
    }
}
