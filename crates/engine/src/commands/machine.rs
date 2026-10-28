//! `machine.list`: the machine library the front end loaded (architecture §5, §9).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use pathcraft_job::Axis;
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
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl Command for List {
    const ID: &'static str = "machine.list";
    type Params = ListParams;
    type Output = Vec<MachineSummary>;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "List the machines of the machine library, with their dialect and axes."
                .into(),
            body: "The library is what the front end loaded at start (`--machines`, \
                   `$PATHCRAFT_MACHINES`, `./machines`), sorted by id. A job names its machine by \
                   one of these ids (`job.new`, or `/machine` with `job.edit`)."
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
                        { "name": "X", "kind": "linear" },
                        { "name": "Y", "kind": "linear" },
                        { "name": "Z", "kind": "linear" }
                    ],
                    "notes": "A generic 3-axis desktop router for tests and examples; not a product. Limits are typical values, check your machine."
                }]))),
            }],
        }
    }

    fn run(ctx: &mut Ctx, _: ListParams) -> Result<Output<Vec<MachineSummary>>, CommandError> {
        Ok(Output::new(
            ctx.machines
                .values()
                .map(|m| MachineSummary {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    dialect: m.controller.dialect.clone(),
                    axes: m
                        .axes
                        .iter()
                        .map(|a| AxisSummary {
                            name: a.name().to_owned(),
                            kind: match a {
                                Axis::Linear { .. } => "linear".to_owned(),
                                Axis::Rotary { .. } => "rotary".to_owned(),
                            },
                        })
                        .collect(),
                    notes: m.notes.clone(),
                })
                .collect(),
        ))
    }
}
