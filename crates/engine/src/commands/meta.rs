//! `command.list` and `command.describe`: the registry describing itself.

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use crate::Registry;
use crate::code;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

pub const LIST: &str = "command.list";
pub const DESCRIBE: &str = "command.describe";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Summary {
    pub id: String,
    pub summary: String,
    pub read_only: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DescribeParams {
    /// A command id, such as `job.validate`.
    pub id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Description {
    pub id: String,
    pub docs: CommandDocs,
    pub params_schema: Value,
    pub output_schema: Value,
}

pub struct List;
pub struct Describe;

impl Command for List {
    const ID: &'static str = LIST;
    type Params = ListParams;
    type Output = Vec<Summary>;
    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "List every command with a one-line summary.".into(),
            body: "Ids are stable; see `command.describe` for parameters, outputs and examples."
                .into(),
            read_only: true,
            examples: vec![Example {
                before: vec![],
                title: "List the commands".into(),
                params: serde_json::json!({}),
                expect: Expect::Ok(None),
            }],
        }
    }
    fn run(_: &mut Ctx, _: ListParams) -> Result<Output<Vec<Summary>>, CommandError> {
        Err(CommandError::new(
            code::UNKNOWN_COMMAND,
            "command.list is answered by the registry",
        ))
    }
}

impl Command for Describe {
    const ID: &'static str = DESCRIBE;
    type Params = DescribeParams;
    type Output = Description;
    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Describe a command: documentation, parameter and output schemas, examples."
                .into(),
            body: "The schemas are JSON Schema (2020-12); MCP uses them as tool input schemas."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    before: vec![],
                    title: "Describe job.validate".into(),
                    params: serde_json::json!({ "id": "job.validate" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    before: vec![],
                    title: "Unknown id".into(),
                    params: serde_json::json!({ "id": "no.such" }),
                    expect: Expect::Error(code::UNKNOWN_COMMAND.into()),
                },
            ],
        }
    }
    fn run(_: &mut Ctx, _: DescribeParams) -> Result<Output<Description>, CommandError> {
        Err(CommandError::new(
            code::UNKNOWN_COMMAND,
            "command.describe is answered by the registry",
        ))
    }
}

fn params<P: serde::de::DeserializeOwned>(id: &str, v: Value) -> Result<P, CommandError> {
    let v = if v.is_null() {
        Value::Object(Default::default())
    } else {
        v
    };
    serde_json::from_value(v)
        .map_err(|e| CommandError::new(code::INVALID_PARAMS, format!("{id}: {e}")))
}

fn out<T: Serialize>(value: T) -> Result<Value, CommandError> {
    serde_json::to_value(Output::new(value))
        .map_err(|e| CommandError::new(code::INVALID_PARAMS, e.to_string()))
}

/// The meta commands need the registry itself, so `Registry::invoke` routes them here.
pub(crate) fn run(r: &Registry, id: &str, p: Value) -> Result<Value, CommandError> {
    if id == LIST {
        let _: ListParams = params(id, p)?;
        return out(r
            .entries()
            .map(|e| Summary {
                id: e.id.to_owned(),
                summary: e.docs.summary.clone(),
                read_only: e.docs.read_only,
            })
            .collect::<Vec<_>>());
    }
    let DescribeParams { id: wanted } = params(id, p)?;
    let e = r.get(&wanted).ok_or_else(|| {
        CommandError::new(
            code::UNKNOWN_COMMAND,
            format!("no command `{wanted}`; see command.list"),
        )
    })?;
    out(Description {
        id: e.id.to_owned(),
        docs: e.docs.clone(),
        params_schema: e.params_schema.clone(),
        output_schema: e.output_schema.clone(),
    })
}
