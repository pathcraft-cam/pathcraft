//! `tools.load`, `tools.check` and `tools.save`: the user's tool library, `pathcraft.tools/1`
//! (D58, architecture §3 and §9.1).
//!
//! The library is a file of the front end's (the desktop app keeps it in the user's
//! configuration directory); these commands read and check its text, and hand out the demo
//! tools of a fresh installation, so every front end reads it with the one parser. A library
//! file of the user's is imported with `tools.load` and its `path`, and exported with
//! `tools.save` (M2d.7), which checks the library and writes it through the host. Copying a
//! library tool into a job is `job.edit` with the tool's entry (`LibraryTool::entry`).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::Severity;
use crate::code;
use pathcraft_job::DataError;
use pathcraft_job::ToolLibrary;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

/// Whether an operation of `kind` (as in the job file: `{ "drill": { … } }`) plans with the tool
/// `tool` (a job's or a library's tool entry: `{ "id", "tool": { "cutter", … } }`), as
/// `pathcraft_strategy::takes_tool` says: what an operation's tool chooser offers (M2l.7).
/// `true` when either cannot be read (a form half filled in): the chooser then offers the tool,
/// and planning names the problem.
pub fn operation_takes_tool(kind: &Value, tool: &Value) -> bool {
    let Ok(kind) = serde_json::from_value::<pathcraft_job::OpKind>(kind.clone()) else {
        return true;
    };
    let Ok(cutter) =
        serde_json::from_value::<pathcraft_tool::Cutter>(tool["tool"]["cutter"].clone())
    else {
        return true;
    };
    pathcraft_strategy::takes_tool(&kind, &cutter)
}

pub struct Load;
pub struct Check;
pub struct Save;

/// Where `tools.load` reads the library from: `text`, or a file at `path`; neither gives the
/// demo tools.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoadParams {
    /// The library file's contents, as stored.
    #[serde(default)]
    pub text: Option<String>,
    /// What `text` is, for the locations of its problems (the file's name). Default: `<text>`.
    #[serde(default)]
    pub name: Option<String>,
    /// A library file to read through the host.
    #[serde(default)]
    pub path: Option<String>,
    /// The name of one of the user's libraries the front end loaded (`tools.list`).
    #[serde(default)]
    pub library: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    /// The library, as `tools.load` hands it out, edited.
    pub library: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveParams {
    /// The library, as `tools.load` hands it out.
    pub library: Value,
    /// The file to write, through the host (atomically: nothing is left half written).
    pub path: String,
}

/// A library file written.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LibrarySaved {
    pub path: String,
    pub bytes: usize,
    /// SHA-256 of the written bytes, hex.
    pub sha256: String,
    /// The number of tools written.
    pub tools: usize,
}

/// A library that passed every check.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryOut {
    /// `pathcraft.tools/1`, as `schemas/pathcraft.tools-1.json` describes it.
    pub library: ToolLibrary,
    /// The library as a file: pretty JSON, keys in a fixed order, a final newline. A front end
    /// stores these bytes.
    pub text: String,
    /// True for the demo tools of a fresh installation (`tools.load` without a library).
    pub demo: bool,
}

impl LibraryOut {
    fn new(library: ToolLibrary, demo: bool) -> Self {
        LibraryOut {
            text: library.to_json(),
            library,
            demo,
        }
    }
}

/// The library's problems as one error, each at its place: `at` maps a problem's location.
pub(super) fn invalid(
    errs: &[DataError],
    at: impl Fn(&pathcraft_job::Location) -> Location,
) -> CommandError {
    let mut e = CommandError::new(
        code::INVALID_TOOL_LIBRARY,
        format!("the tool library has {} problem(s)", errs.len()),
    );
    e.diagnostics = errs
        .iter()
        .map(|d| {
            Diagnostic::new(
                Severity::Error,
                d.code,
                d.message.clone(),
                Some(at(&d.location)),
            )
        })
        .collect();
    e.location = e.diagnostics.first().and_then(|d| d.location.clone());
    e
}

/// A place in a library file named `path`.
fn in_file(path: &str, l: &pathcraft_job::Location) -> Location {
    let (pointer, line, column) = match l {
        pathcraft_job::Location::Pointer(p) => (Some(p.clone()), None, None),
        pathcraft_job::Location::Line { line, column } => (None, Some(*line), Some(*column)),
    };
    Location::File {
        path: path.to_owned(),
        pointer,
        line,
        column,
    }
}

fn example_library() -> Value {
    json!({
        "schema": "pathcraft.tools/1",
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            },
            "presets": [{ "material": "aluminium", "rpm": 12000, "cut": 1800, "plunge": 500,
                          "step_down": 1.5, "step_over": 2.4 }]
        }]
    })
}

/// The example library with a single-form thread mill for M6 × 1 (T2) after its end mill;
/// `neck_d` is its neck's diameter.
fn thread_mill_library(neck_d: f64) -> Value {
    let mut lib = example_library();
    if let Some(tools) = lib["tools"].as_array_mut() {
        tools.push(json!({
            "id": "thread-m6",
            "tool": {
                "number": 2, "name": "M6 x 1 thread mill",
                "cutter": {
                    "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.125,
                    "teeth": 1, "neck_d": neck_d, "neck_len": 12
                },
                "flute_length": 2, "shank_d": 6, "stickout": 25, "gauge_length": 65,
                "flutes": 3, "center_cutting": false
            }
        }));
    }
    lib
}

impl Command for Load {
    const ID: &'static str = "tools.load";
    type Params = LoadParams;
    type Output = LibraryOut;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Read and check a tool library (pathcraft.tools/1), or get the demo tools \
                      of a fresh installation."
                .into(),
            body: "Give the library file's `text` (with its `name` for the locations of its \
                   problems), a `path` to read, or `library`, the name of one of the user's \
                   libraries (`tools.list`); with none of them, the result is the demo tools a \
                   fresh installation starts with (`demo: true`, an info `demo_tools`). Every \
                   demo tool and preset is marked `demo`: their numbers are worked out from \
                   public-domain machining handbooks (US Army TC 9-524, US Navy NAVEDTRA \
                   12204-A) and must be checked against the tool maker's figures before \
                   cutting. A file that is not a library (not JSON, another schema, larger \
                   than 1 MiB, a bad tool) is `invalid_tool_library` with every problem at its \
                   place. Add a tool to a job with `job.edit`, its entry being the library \
                   tool's `id`, `tool` and `presets`. A thread mill (cutter kind \
                   `thread_mill`: crest diameter `d`, the tooth's included `form_angle`, a \
                   `crest_flat` or `crest_r`, `teeth` and for more than one their `pitch`, the \
                   neck's `neck_d` and `neck_len`) may be listed, but no operation of this \
                   build cuts with one. Call it to find a tool and its feeds for a \
                   job; diameters and lengths are in mm, feeds in mm/min, speeds in rpm.\n\n\
                   Errors: `invalid_tool_library` with every problem at its place; \
                   `invalid_params` when two of `text`, `path` and `library` are given; \
                   `unknown_reference` when no loaded library has the name `library`; `io` \
                   when `path` cannot be read."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "The demo tools of a fresh installation".into(),
                    before: vec![],
                    params: json!({}),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A stored library".into(),
                    before: vec![],
                    params: json!({ "text": example_library().to_string(), "name": "tools.json" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A library with a thread mill".into(),
                    before: vec![],
                    params: json!({
                        "text": thread_mill_library(3.4).to_string(), "name": "tools.json"
                    }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A thread mill whose neck is wider than its teeth".into(),
                    before: vec![],
                    params: json!({
                        "text": thread_mill_library(5.0).to_string(), "name": "tools.json"
                    }),
                    expect: Expect::Error(code::INVALID_TOOL_LIBRARY.into()),
                },
                Example {
                    title: "A file of another format".into(),
                    before: vec![],
                    params: json!({ "text": "{\"schema\": \"pathcraft.recent/1\", \"files\": []}", "name": "tools.json" }),
                    expect: Expect::Error(code::INVALID_TOOL_LIBRARY.into()),
                },
                Example {
                    title: "A library the front end did not load".into(),
                    before: vec![],
                    params: json!({ "library": "Shop tools" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
                Example {
                    title: "Both text and a path".into(),
                    before: vec![],
                    params: json!({ "text": "{}", "path": "tools.json" }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: LoadParams) -> Result<Output<LibraryOut>, CommandError> {
        if let Some(name) = &p.library {
            if p.text.is_some() || p.path.is_some() {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    "give `text`, `path` or `library`, not two of them (none: the demo tools)",
                )
                .at(Location::Param {
                    pointer: String::new(),
                }));
            }
            let Some(found) = ctx.tool_libraries.iter().find(|l| &l.name == name) else {
                let names: Vec<String> = ctx
                    .tool_libraries
                    .iter()
                    .map(|l| format!("`{}`", l.name))
                    .collect();
                return Err(CommandError::new(
                    code::UNKNOWN_REFERENCE,
                    if names.is_empty() {
                        format!("no tool library `{name}`: no library was loaded (tools.list)")
                    } else {
                        format!(
                            "no tool library `{name}`; the libraries are {}",
                            names.join(", ")
                        )
                    },
                )
                .at(Location::Param {
                    pointer: "/library".to_owned(),
                }));
            };
            return Ok(Output::new(LibraryOut::new(found.library.clone(), false)));
        }
        let (text, name) = match (p.text, p.path) {
            (None, None) => {
                let mut out = Output::new(LibraryOut::new(pathcraft_job::demo_library(), true));
                out.diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    code::DEMO_TOOLS,
                    format!(
                        "no tool library yet: the demo tools of a fresh installation ({})",
                        pathcraft_job::DEMO_NOTE
                    ),
                    None,
                ));
                return Ok(out);
            }
            (Some(t), None) => (t, p.name.unwrap_or_else(|| "<text>".to_owned())),
            (None, Some(path)) => {
                let bytes = ctx.read(&path)?;
                if bytes.len() > pathcraft_job::MAX_LIBRARY_BYTES {
                    // Refused before it is decoded; `from_json` says the same of a long text.
                    return Err(invalid(
                        &[DataError::at(
                            pathcraft_job::code::TOO_LARGE,
                            "",
                            format!(
                                "{} bytes; a tool library is limited to {} bytes",
                                bytes.len(),
                                pathcraft_job::MAX_LIBRARY_BYTES
                            ),
                        )],
                        |l| in_file(&path, l),
                    ));
                }
                let text = String::from_utf8(bytes).map_err(|_| {
                    CommandError::new(
                        code::INVALID_TOOL_LIBRARY,
                        format!("{path} is not UTF-8 text"),
                    )
                })?;
                (text, path)
            }
            (Some(_), Some(_)) => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    "give `text`, `path` or `library`, not two of them (none: the demo tools)",
                )
                .at(Location::Param {
                    pointer: String::new(),
                }));
            }
        };
        let library =
            ToolLibrary::from_json(&text).map_err(|errs| invalid(&errs, |l| in_file(&name, l)))?;
        Ok(Output::new(LibraryOut::new(library, false)))
    }
}

impl Command for Check {
    const ID: &'static str = "tools.check";
    type Params = CheckParams;
    type Output = LibraryOut;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Check an edited tool library (pathcraft.tools/1) and get the text to \
                      store."
                .into(),
            body: "A front end checks the library with this before it stores it: a tool saved \
                   from a job, a preset saved for a material, a tool removed. On success \
                   `text` is the file to write; otherwise `invalid_tool_library` lists every \
                   problem at its place under `/library`. Nothing is written; `tools.save` \
                   checks and writes in one call.\n\n\
                   Errors: `invalid_tool_library`: fix each problem at the place it names and \
                   check again."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A library with one tool".into(),
                    before: vec![],
                    params: json!({ "library": example_library() }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A tool id used twice".into(),
                    before: vec![],
                    params: json!({ "library": {
                        "schema": "pathcraft.tools/1",
                        "tools": [example_library()["tools"][0], example_library()["tools"][0]]
                    } }),
                    expect: Expect::Error(code::INVALID_TOOL_LIBRARY.into()),
                },
            ],
        }
    }

    fn run(_: &mut Ctx, p: CheckParams) -> Result<Output<LibraryOut>, CommandError> {
        let library =
            ToolLibrary::from_json(&p.library.to_string()).map_err(|errs| invalid(&errs, param))?;
        Ok(Output::new(LibraryOut::new(library, false)))
    }
}

/// The problems of the library param, under `/library`.
fn param(l: &pathcraft_job::Location) -> Location {
    match l {
        pathcraft_job::Location::Pointer(ptr) => Location::Param {
            pointer: format!("/library{ptr}"),
        },
        pathcraft_job::Location::Line { .. } => Location::Param {
            pointer: "/library".to_owned(),
        },
    }
}

impl Command for Save {
    const ID: &'static str = "tools.save";
    type Params = SaveParams;
    type Output = LibrarySaved;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Check a tool library (pathcraft.tools/1) and write it to a file.".into(),
            body: "Exports the library as a file another installation imports with \
                   `tools.load` and its `path`: checked as `tools.check` checks it, then \
                   written through the host as the file `tools.check` hands out (pretty JSON, \
                   keys in a fixed order, a final newline), atomically. Returns the path, \
                   size, SHA-256 and number of tools written.\n\n\
                   Errors: `invalid_tool_library` with every problem at its place under \
                   `/library`, and nothing is written: fix them and save again; `io` when the \
                   file cannot be written (outside the MCP server's workspace roots)."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    title: "Export a library with one tool".into(),
                    before: vec![],
                    params: json!({ "library": example_library(), "path": "my-tools.json" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A library without T numbers: they are optional in a library".into(),
                    before: vec![],
                    params: json!({ "library": {
                        "schema": "pathcraft.tools/1",
                        "tools": [{
                            "id": "flat3",
                            "tool": {
                                "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                                "flute_length": 12, "shank_d": 3, "stickout": 20,
                                "gauge_length": 60, "flutes": 2, "center_cutting": true
                            }
                        }]
                    }, "path": "small.json" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A library with a broken tool is not written".into(),
                    before: vec![],
                    params: json!({ "library": {
                        "schema": "pathcraft.tools/1",
                        "tools": [{ "id": "flat6", "tool": { "name": "no dimensions" } }]
                    }, "path": "broken.json" }),
                    expect: Expect::Error(code::INVALID_TOOL_LIBRARY.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: SaveParams) -> Result<Output<LibrarySaved>, CommandError> {
        let library =
            ToolLibrary::from_json(&p.library.to_string()).map_err(|errs| invalid(&errs, param))?;
        let text = library.to_json();
        ctx.host.write(&p.path, text.as_bytes()).map_err(|e| {
            CommandError::new(code::IO, format!("cannot write {}: {e}", p.path)).at(
                Location::File {
                    path: p.path.clone(),
                    pointer: None,
                    line: None,
                    column: None,
                },
            )
        })?;
        Ok(Output::new(LibrarySaved {
            bytes: text.len(),
            sha256: crate::sha256::hex(text.as_bytes()),
            tools: library.tools.len(),
            path: p.path,
        }))
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
