//! `tools.list` and `tools.sync`: the user's tool libraries beside a job (D119, architecture
//! §9.1).
//!
//! The libraries are files of the front end's, in the configuration directory's
//! `tool-libraries/`; the front end reads them and hands them to the engine (`Ctx`'s
//! `tool_libraries`, as it hands over the machine library), which decides what is a library
//! and what each is called (`crate::libraries`). `tools.list` shows them. A job plans from its
//! own copies of its tools, so one job file gives one program on every computer;
//! `tools.sync` is the one command that refreshes those copies from the libraries, and it
//! says what it changed.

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
use crate::commands::edit::EditResult;
use crate::commands::edit::Saved;
use crate::commands::edit::open_example;
use crate::commands::job::example_job_with;
use crate::libraries::LoadedLibrary;
use crate::libraries::MAX_LIBRARY_FILES;
use crate::libraries::ToolChange;
use crate::load::JobSource;
use crate::load::Loaded;
use crate::load::load_job;
use pathcraft_job::Job;
use pathcraft_job::ToolLibrary;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

pub struct List;
pub struct Sync;

/// The most `tool_synced` infos one call returns; the rest are counted in one more.
pub const MAX_SYNC_INFOS: usize = 256;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {}

/// One tool library the front end loaded.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LibrarySummary {
    /// The library's name: what a job tool's `library` and a job's `libraries` hold.
    pub name: String,
    /// The file it came from.
    pub source: String,
    /// The number of its tools.
    pub tools: usize,
    /// The number of its laser heads.
    pub lasers: usize,
}

impl Command for List {
    const ID: &'static str = "tools.list";
    type Params = ListParams;
    type Output = Vec<LibrarySummary>;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "List the user's tool libraries: their names, files and sizes.".into(),
            body: "The libraries are the `pathcraft.tools/1` files of `tool-libraries/` in the \
                   user's configuration directory, as the front end loaded them at start, in \
                   the order of their file names; before that folder exists, the one library \
                   is the `tools.json` beside it, called `My tools`. A library goes by its \
                   `name` (a file without one by its file name without `.json`), and names are \
                   unique: a file with the name of an earlier one, or one that is no valid \
                   library, is not listed (the front end says so at start). A job tool's \
                   `library` names the library it came from. Read a library's tools with \
                   `tools.load` and its `library`; refresh a job's linked tools with \
                   `tools.sync`. A front end without a configuration directory lists none."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "No libraries were loaded".into(),
                before: vec![],
                params: json!({}),
                expect: Expect::Ok(Some(json!([]))),
            }],
        }
    }

    fn run(ctx: &mut Ctx, _: ListParams) -> Result<Output<Vec<LibrarySummary>>, CommandError> {
        Ok(Output::new(
            ctx.tool_libraries
                .iter()
                .map(|l| LibrarySummary {
                    name: l.name.clone(),
                    source: l.source.clone(),
                    tools: l.library.tools.len(),
                    lasers: l.library.lasers.len(),
                })
                .collect(),
        ))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncParams {
    /// Path of the job file; the refreshed job comes back in `job`, or is written to `output`.
    /// Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session; the refresh is stored there as one undo step.
    #[serde(default)]
    pub session: bool,
    /// The job itself; the refreshed job comes back in `job`, or is written to `output`.
    #[serde(default)]
    pub job: Option<Value>,
    /// Where to write the refreshed job (with `path` or `job`; it may be the file `path`
    /// names, which is then written only when a tool changed). The result then has `written`
    /// in place of `job`. The session's job is saved with `job.save`.
    #[serde(default)]
    pub output: Option<String>,
    /// The libraries to refresh from (each a `pathcraft.tools/1` library with its `name`), in
    /// place of those the front end loaded (`tools.list`). Default: the loaded ones.
    #[serde(default)]
    pub libraries: Option<Vec<Value>>,
}

/// A job tool `tools.sync` refreshed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SyncedTool {
    /// The job tool's id.
    pub tool: String,
    /// The library it was refreshed from.
    pub library: String,
    /// The library tool's id.
    pub library_id: String,
    /// JSON pointers into the job tool of the values that changed (`/tool/flute_length`,
    /// `/presets/0/cut`; `/presets` when a preset was added or removed).
    pub fields: Vec<String>,
}

/// What `tools.sync` did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SyncView {
    /// The tools refreshed, in the job's order (empty when nothing differs).
    pub changes: Vec<SyncedTool>,
    /// The libraries job tools name that are not at hand; their tools keep the job's copies.
    pub missing: Vec<String>,
    /// The edit stored in the session (`session: true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditResult>,
    /// The job after the refresh (`path` or `job`, without `output`), with every default
    /// written out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<Value>,
    /// The file the job was written to (`output`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<Saved>,
}

fn param(pointer: &str) -> Location {
    Location::Param {
        pointer: pointer.to_owned(),
    }
}

fn bad(pointer: &str, message: impl Into<String>) -> CommandError {
    CommandError::new(code::INVALID_PARAMS, message).at(param(pointer))
}

/// The libraries of the `libraries` param, read and checked as files are: each needs a name,
/// and no two the same.
fn given_libraries(list: &[Value]) -> Result<Vec<LoadedLibrary>, CommandError> {
    if list.len() > MAX_LIBRARY_FILES {
        return Err(bad(
            "/libraries",
            format!("{} libraries; give at most {MAX_LIBRARY_FILES}", list.len()),
        ));
    }
    let mut out: Vec<LoadedLibrary> = Vec::with_capacity(list.len());
    for (i, v) in list.iter().enumerate() {
        let at = format!("/libraries/{i}");
        let library = ToolLibrary::from_json(&v.to_string()).map_err(|errs| {
            super::tools::invalid(&errs, |l| match l {
                pathcraft_job::Location::Pointer(p) => param(&format!("{at}{p}")),
                pathcraft_job::Location::Line { .. } => param(&at),
            })
        })?;
        let Some(name) = library.name.clone() else {
            return Err(bad(
                &format!("{at}/name"),
                "the library has no `name`; a job tool's `library` names its library by it",
            ));
        };
        if out.iter().any(|l| l.name == name) {
            return Err(bad(
                &format!("{at}/name"),
                format!("two libraries are called `{name}`; names are unique"),
            ));
        }
        out.push(LoadedLibrary {
            name,
            source: format!("<libraries/{i}>"),
            library,
        });
    }
    Ok(out)
}

/// `job` with the tools of `changes` refreshed.
fn refreshed(job: &Job, changes: &[&ToolChange]) -> Job {
    let mut new = job.clone();
    for c in changes {
        if let Some(t) = new.tools.get_mut(c.index) {
            *t = c.entry.clone();
        }
    }
    new
}

/// Validates a refreshed job; `Err` is the validator's first problem in words.
fn check(ctx: &Ctx, job: &Job) -> Result<Job, String> {
    let v = serde_json::to_value(job).map_err(|e| format!("the job: {e}"))?;
    Job::from_json(&v.to_string(), &ctx.machines).map_err(|errs| {
        errs.first()
            .map_or_else(|| "the job is not valid".to_owned(), ToString::to_string)
    })
}

/// The library example of the docs: the example job's `flat6` with longer flutes.
fn example_library() -> Value {
    json!({
        "schema": "pathcraft.tools/1",
        "name": "My tools",
        "tools": [{
            "id": "flat6",
            "tool": {
                "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 22, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }]
    })
}

/// The example job with its tool linked to the library `name`.
fn linked_job(name: &str) -> Value {
    example_job_with(|j| j["tools"][0]["library"] = json!(name))
}

impl Command for Sync {
    const ID: &'static str = "tools.sync";
    type Params = SyncParams;
    type Output = SyncView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Refresh a job's linked tools from their tool libraries, and say what \
                      changed."
                .into(),
            body: "A job plans from its own copies of its tools, so one job file gives one \
                   program on every computer; this command is the only one that brings a \
                   library's later changes into a job. A job tool is linked when it has a \
                   `library` (the library's name): its library tool is the one whose id is the \
                   job tool's `library_id`, or its `id` without one. The refresh replaces the \
                   job tool's `tool` data, except its T `number`, and its `presets` with the \
                   library tool's; the tool's `id`, `library` and `library_id` and the job's \
                   `libraries` stay as they are, and so does every tool without a `library`. \
                   The libraries are those the front end loaded (`tools.list`), or the \
                   `libraries` given.\n\n\
                   Give the job as a `path`, inline as `job`, or `session: true` for the open \
                   job, where the refresh is one undo step (saved with `job.save`). `output` \
                   writes the refreshed job of `path` or `job`; when it is the file `path` \
                   names and nothing changed, the file is not written. `changes` lists each \
                   refreshed tool with pointers to its changed values, and an info \
                   `tool_synced` says each change in words (old → new), located in the job; \
                   past 256 of them one info counts the rest. When nothing differs the job is \
                   unchanged (info `no_change`, no undo step). A library that is not at hand \
                   is an info `library_missing` and its name is in `missing`; a library \
                   without the tool is an info `library_tool_missing`; either way the job \
                   keeps its copy. A library tool that would make the job invalid (an \
                   operation cannot use its new cutter) is not taken: a warning \
                   `tool_not_synced` says why, and the other tools are still refreshed. Run \
                   `job.run` afterwards: a changed tool changes the program.\n\n\
                   Errors: `invalid_params` when not exactly one of `path`, `job` and \
                   `session` is given, `output` comes with `session`, or a library of \
                   `libraries` has no name or a name twice; `invalid_tool_library` when one of \
                   `libraries` is no valid library; `invalid_job` when the job itself is not \
                   valid; `no_open_job`; `io` when a file cannot be read or written."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    title: "The library's tool has longer flutes than the job's copy".into(),
                    before: vec![],
                    params: json!({
                        "job": linked_job("My tools"), "libraries": [example_library()]
                    }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "The open job, refreshed as one undo step".into(),
                    before: vec![crate::Call {
                        command: "job.open".into(),
                        params: json!({ "job": linked_job("My tools") }),
                    }],
                    params: json!({ "session": true, "libraries": [example_library()] }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A job without linked tools: nothing changes".into(),
                    before: open_example(),
                    params: json!({ "session": true, "libraries": [example_library()] }),
                    expect: Expect::Ok(Some(json!({
                        "changes": [], "missing": [],
                        "edit": { "changed": [], "modified": true, "undo": 0, "redo": 0 }
                    }))),
                },
                Example {
                    title: "The job's library is not on this computer: it keeps its copies".into(),
                    before: vec![],
                    params: json!({ "job": linked_job("Shop tools"), "libraries": [] }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "No job is open".into(),
                    before: vec![],
                    params: json!({ "session": true }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
                Example {
                    title: "The session's job is not written by `output`".into(),
                    before: vec![],
                    params: json!({ "session": true, "output": "job.json" }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "A library without a name".into(),
                    before: vec![],
                    params: json!({
                        "job": linked_job("My tools"),
                        "libraries": [{ "schema": "pathcraft.tools/1", "tools": [] }]
                    }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: SyncParams) -> Result<Output<SyncView>, CommandError> {
        if p.session && p.output.is_some() {
            return Err(bad(
                "/output",
                "`output` writes a job given by `path` or inline; the session's job is saved \
                 with job.save",
            ));
        }
        let given = p.libraries.as_deref().map(given_libraries).transpose()?;
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path.clone(),
                job: p.job.clone(),
                session: p.session,
            },
        )?;
        let libraries: &[LoadedLibrary] = given.as_deref().unwrap_or(&ctx.tool_libraries);
        let plan = crate::libraries::plan(&loaded.job, libraries);
        let mut diagnostics = Vec::new();

        // Every refresh at once; when the job would not be valid with them all, each on top
        // of those already taken, so one library tool the job cannot use leaves the others.
        let all: Vec<&ToolChange> = plan.changes.iter().collect();
        let mut taken: Vec<&ToolChange> = Vec::new();
        let mut new = loaded.job.clone();
        if !all.is_empty() {
            match check(ctx, &refreshed(&loaded.job, &all)) {
                Ok(job) => {
                    new = job;
                    taken = all;
                }
                Err(_) => {
                    for c in &plan.changes {
                        ctx.checkpoint()?;
                        let mut with = taken.clone();
                        with.push(c);
                        match check(ctx, &refreshed(&loaded.job, &with)) {
                            Ok(job) => {
                                new = job;
                                taken = with;
                            }
                            Err(why) => diagnostics.push(not_synced(&loaded, c, &why)),
                        }
                    }
                }
            }
        }

        let total: usize = taken.iter().map(|c| c.fields.len()).sum();
        let mut said = 0usize;
        for c in &taken {
            let id = tool_id(&loaded, c);
            for f in &c.fields {
                if said == MAX_SYNC_INFOS {
                    break;
                }
                said += 1;
                diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    code::TOOL_SYNCED,
                    format!("tool `{id}` from library `{}`: {}", c.library, f.text),
                    Some(loaded.locate(&format!("/tools/{}{}", c.index, f.pointer))),
                ));
            }
        }
        if total > said {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                code::TOOL_SYNCED,
                format!(
                    "and {} more changed values; `changes` lists every one",
                    total - said
                ),
                Some(loaded.locate("/tools")),
            ));
        }
        for (name, tools) in &plan.missing_libraries {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                code::LIBRARY_MISSING,
                format!(
                    "the tool library `{name}` is not at hand: {} keep(s) the job's copy",
                    ids(tools)
                ),
                Some(loaded.locate("/tools")),
            ));
        }
        for m in &plan.missing_tools {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                code::LIBRARY_TOOL_MISSING,
                format!(
                    "the tool library `{}` has no tool `{}`: tool `{}` keeps the job's copy",
                    m.library, m.library_id, m.tool
                ),
                Some(loaded.locate(&format!("/tools/{}", m.index))),
            ));
        }

        let changes: Vec<SyncedTool> = taken
            .iter()
            .map(|c| SyncedTool {
                tool: tool_id(&loaded, c),
                library: c.library.clone(),
                library_id: c.library_id.clone(),
                fields: c.fields.iter().map(|f| f.pointer.clone()).collect(),
            })
            .collect();
        let missing: Vec<String> = plan.missing_libraries.keys().cloned().collect();
        let no_change = || {
            Diagnostic::new(
                Severity::Info,
                code::NO_CHANGE,
                "no linked tool differs from its library tool; the job is as it was",
                None,
            )
        };
        ctx.checkpoint()?;
        let (edit, job, written) = if loaded.session {
            let summary = format!("refresh {} tool(s) from their libraries", taken.len());
            let out = crate::commands::edit::commit(ctx, new, Self::ID, summary, None)?;
            diagnostics.extend(out.diagnostics);
            (Some(out.value), None, None)
        } else {
            if taken.is_empty() {
                diagnostics.push(no_change());
            }
            match &p.output {
                Some(path) if taken.is_empty() && p.path.as_deref() == Some(path.as_str()) => {
                    (None, None, None)
                }
                Some(path) => {
                    diagnostics.extend(crate::commands::edit::part_path_warnings(
                        &new,
                        p.path.as_deref(),
                        path,
                    ));
                    let text = new.to_json();
                    ctx.host.write(path, text.as_bytes()).map_err(|e| {
                        CommandError::new(code::IO, format!("cannot write {path}: {e}")).at(
                            Location::File {
                                path: path.clone(),
                                pointer: None,
                                line: None,
                                column: None,
                            },
                        )
                    })?;
                    let saved = Saved {
                        path: path.clone(),
                        bytes: text.len(),
                        sha256: crate::sha256::hex(text.as_bytes()),
                    };
                    (None, None, Some(saved))
                }
                None => {
                    let out = serde_json::to_value(&new).map_err(|e| {
                        CommandError::new(code::INVALID_JOB, format!("the job: {e}"))
                    })?;
                    (None, Some(out), None)
                }
            }
        };
        Ok(Output {
            value: SyncView {
                changes,
                missing,
                edit,
                job,
                written,
            },
            diagnostics,
        })
    }
}

/// The id of the job tool a change refreshes.
fn tool_id(loaded: &Loaded, c: &ToolChange) -> String {
    loaded
        .job
        .tools
        .get(c.index)
        .map_or_else(|| c.entry.id.clone(), |t| t.id.clone())
}

/// Tool ids as a message lists them: `` `a`, `b` ``.
fn ids(tools: &[String]) -> String {
    let list: Vec<String> = tools.iter().map(|t| format!("`{t}`")).collect();
    format!("tool {}", list.join(", "))
}

/// The warning for a library tool the job cannot take.
fn not_synced(loaded: &Loaded, c: &ToolChange, why: &str) -> Diagnostic {
    Diagnostic::new(
        Severity::Warning,
        code::TOOL_NOT_SYNCED,
        format!(
            "tool `{}` is not refreshed from library `{}`: the job would not be valid with \
             its library tool ({why}); it keeps the job's copy",
            tool_id(loaded, c),
            c.library
        ),
        Some(loaded.locate(&format!("/tools/{}", c.index))),
    )
}

#[cfg(test)]
#[path = "libraries_tests.rs"]
mod tests;
