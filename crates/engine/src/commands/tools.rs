//! `tools.load` and `tools.check`: the user's tool library, `pathcraft.tools/1` (D58,
//! architecture §3 and §9.1).
//!
//! The library is a file of the front end's (the desktop app keeps it in the user's
//! configuration directory); these commands read and check its text, and hand out the demo
//! tools of a fresh installation, so every front end reads it with the one parser. Copying a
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

pub struct Load;
pub struct Check;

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
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    /// The library, as `tools.load` hands it out, edited.
    pub library: Value,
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
fn invalid(errs: &[DataError], at: impl Fn(&pathcraft_job::Location) -> Location) -> CommandError {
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
                   problems) or a `path` to read; with neither, the result is the demo tools a \
                   fresh installation starts with (`demo: true`, an info `demo_tools`). Every \
                   demo tool and preset is marked `demo`: their numbers are worked out from \
                   public-domain machining handbooks (US Army TC 9-524, US Navy NAVEDTRA \
                   12204-A) and must be checked against the tool maker's figures before \
                   cutting. A file that is not a library (not JSON, another schema, larger \
                   than 1 MiB, a bad tool) is `invalid_tool_library` with every problem at its \
                   place. Add a tool to a job with `job.edit`, its entry being the library \
                   tool's `id`, `tool` and `presets`."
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
                    title: "A file of another format".into(),
                    before: vec![],
                    params: json!({ "text": "{\"schema\": \"pathcraft.recent/1\", \"files\": []}", "name": "tools.json" }),
                    expect: Expect::Error(code::INVALID_TOOL_LIBRARY.into()),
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
                    "give `text` or `path`, not both (neither: the demo tools)",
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
                   problem at its place under `/library`. Nothing is written."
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
        let param = |l: &pathcraft_job::Location| match l {
            pathcraft_job::Location::Pointer(ptr) => Location::Param {
                pointer: format!("/library{ptr}"),
            },
            pathcraft_job::Location::Line { .. } => Location::Param {
                pointer: "/library".to_owned(),
            },
        };
        let library =
            ToolLibrary::from_json(&p.library.to_string()).map_err(|errs| invalid(&errs, param))?;
        Ok(Output::new(LibraryOut::new(library, false)))
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
