//! `command.list` and `command.describe`: the registry describing itself, and what complete
//! command docs are ([`doc_problems`], M5.35).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Entry;
use crate::Example;
use crate::Expect;
use crate::Output;
use crate::Registry;
use crate::code;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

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
            body: "Call it first, to find the command for a task. Returns every command's `id`, \
                   `summary` and `read_only`, sorted by id; ids are stable. `command.describe` gives a \
                   command's parameters, output and examples. Over MCP each command is the tool \
                   named after its id with `.` → `_` (`job.validate` is `job_validate`)."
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
            body: "Call it before the first use of a command whose parameters or output you do \
                   not know. Returns the command's docs (summary, body, whether it is read-only, \
                   and examples with the result or error code each one gets), its parameter \
                   schema and its output schema, both JSON Schema (2020-12); MCP uses the \
                   parameter schema as the tool's input schema.\n\n\
                   Errors: `unknown_command` when no command has the id; give the registry id \
                   (`job.validate`, not the MCP tool name `job_validate`), as `command.list` \
                   lists them."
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

/// How deep [`doc_problems`] walks into a parameter schema; deeper is a problem, not a recursion.
const MAX_SCHEMA_DEPTH: usize = 64;

/// What a command's docs lack, one line each; empty when they are complete (M5.35). Complete
/// docs have a summary, a body and at least one example; every error code an example shows is
/// named in the summary or body (an MCP tool's description is the two, so an agent reads there
/// what each error means and what to do about it); and every parameter in the parameter schema
/// has a description. Two kinds of property describe themselves: a constant (the tag of a
/// tagged enum, which is its own name) and the one key of an externally tagged enum's variant,
/// which the variant's description covers.
pub fn doc_problems(e: &Entry) -> Vec<String> {
    let id = e.id;
    let d = &e.docs;
    let mut out = Vec::new();
    if d.summary.trim().is_empty() {
        out.push(format!("{id}: no summary"));
    }
    if d.body.trim().is_empty() {
        out.push(format!("{id}: no body"));
    }
    if d.examples.is_empty() {
        out.push(format!("{id}: no example"));
    }
    let text = format!("{}\n{}", d.summary, d.body);
    let shown: BTreeSet<&str> = d
        .examples
        .iter()
        .filter_map(|x| match &x.expect {
            Expect::Error(code) => Some(code.as_str()),
            Expect::Ok(_) => None,
        })
        .collect();
    for code in shown {
        if !text.contains(&format!("`{code}`")) {
            out.push(format!(
                "{id}: an example fails with `{code}`, which the summary and body do not name"
            ));
        }
    }
    let mut missing = Vec::new();
    undescribed(&e.params_schema, "", false, 0, &mut missing);
    out.extend(
        missing
            .into_iter()
            .map(|at| format!("{id}: parameter schema: {at}")),
    );
    out
}

fn described(s: &Value) -> bool {
    s.get("description")
        .and_then(Value::as_str)
        .is_some_and(|d| !d.trim().is_empty())
}

fn constant(s: &Value) -> bool {
    s.get("const").is_some()
        || s.get("enum")
            .and_then(Value::as_array)
            .is_some_and(|v| v.len() == 1)
}

/// Pushes onto `out` every property of schema `s` (at `at`) without a description, as
/// "`<pointer>` has no description". `variant`: `s` is an alternative of a `oneOf` or `anyOf`.
fn undescribed(s: &Value, at: &str, variant: bool, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_SCHEMA_DEPTH {
        out.push(format!(
            "`{at}` is nested more than {MAX_SCHEMA_DEPTH} deep"
        ));
        return;
    }
    let Some(obj) = s.as_object() else {
        return;
    };
    let next = depth.saturating_add(1);
    if let Some(props) = obj.get("properties").and_then(Value::as_object) {
        let variant_key = variant && props.len() == 1 && described(s);
        for (name, p) in props {
            let here = format!("{at}/properties/{name}");
            if !(described(p) || constant(p) || variant_key) {
                out.push(format!("`{here}` has no description"));
            }
            undescribed(p, &here, false, next, out);
        }
    }
    for key in ["$defs", "definitions"] {
        if let Some(defs) = obj.get(key).and_then(Value::as_object) {
            for (name, d) in defs {
                undescribed(d, &format!("{at}/{key}/{name}"), false, next, out);
            }
        }
    }
    for key in ["items", "additionalProperties"] {
        if let Some(sub) = obj.get(key) {
            undescribed(sub, &format!("{at}/{key}"), false, next, out);
        }
    }
    for key in ["prefixItems", "allOf", "oneOf", "anyOf"] {
        if let Some(subs) = obj.get(key).and_then(Value::as_array) {
            let alternatives = key == "oneOf" || key == "anyOf";
            for (i, sub) in subs.iter().enumerate() {
                undescribed(sub, &format!("{at}/{key}/{i}"), alternatives, next, out);
            }
        }
    }
}
