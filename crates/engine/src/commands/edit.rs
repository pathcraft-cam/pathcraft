//! Editing the job open in the session, with undo and redo (architecture §9, "Editing").
//!
//! `job.new`, `job.open`, `job.get` and `job.save` manage the open job; `job.edit` (JSON Patch)
//! changes any part of it; `op.add`, `op.update`, `op.remove` and `op.move` edit operations by
//! id; `job.rename` renames an item and every field naming it, which `job.references` lists;
//! `job.undo` and `job.redo` walk the history. Every edit is validated as a whole job by
//! `pathcraft-job` before it is accepted, and a rejected edit changes nothing.

use crate::Call;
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
use crate::commands::job::example_job;
use crate::edit::HistoryEntry;
use crate::edit::JobDoc;
use crate::edit::PatchOp;
use crate::edit::apply_op;
use crate::edit::merge_patch;
use crate::edit::push_token;
use crate::load::JobSource;
use crate::load::is_absolute;
use crate::load::load_job;
use crate::load::no_open_job;
use crate::load::relative_path;
use crate::load::sibling;
use crate::sha256;
use pathcraft_job::ItemKind;
use pathcraft_job::JOB_SCHEMA;
use pathcraft_job::Job;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

fn param(pointer: &str) -> Location {
    Location::Param {
        pointer: pointer.to_owned(),
    }
}

fn doc(ctx: &Ctx) -> Result<&JobDoc, CommandError> {
    ctx.session.job.as_ref().ok_or_else(no_open_job)
}

/// Parses and validates a candidate job. Problems point into it (`Location::Job`); a syntax or
/// type error, which has no pointer, points at `origin` (the params that caused it).
pub(crate) fn validate(ctx: &Ctx, candidate: &Value, origin: &str) -> Result<Job, CommandError> {
    Job::from_json(&candidate.to_string(), &ctx.machines).map_err(|errs| {
        let diagnostics: Vec<Diagnostic> = errs
            .iter()
            .map(|e| {
                let location = match &e.location {
                    pathcraft_job::Location::Pointer(p) => Location::Job {
                        pointer: p.clone(),
                        at: None,
                    },
                    pathcraft_job::Location::Line { .. } => param(origin),
                };
                // A line and column into the candidate's text mean nothing to the caller; the
                // typed reading of the value says what is wrong without them.
                let message = match &e.location {
                    pathcraft_job::Location::Line { .. } => {
                        match serde_json::from_value::<Job>(candidate.clone()) {
                            Err(te) => te.to_string(),
                            Ok(_) => e.message.clone(),
                        }
                    }
                    pathcraft_job::Location::Pointer(_) => e.message.clone(),
                };
                Diagnostic::new(Severity::Error, e.code, message, Some(location))
            })
            .collect();
        let mut err = CommandError::new(
            code::INVALID_JOB,
            format!(
                "the edit is rejected: the job would have {} problem(s); nothing was changed",
                diagnostics.len()
            ),
        );
        err.location = diagnostics.first().and_then(|d| d.location.clone());
        err.diagnostics = diagnostics;
        err
    })
}

/// The open job and its history, as `job.get` returns it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobView {
    /// The job in `pathcraft.job/1` (its schema is `schemas/pathcraft.job-1.json`), with every
    /// default written out, as `job.save` writes it.
    pub job: Value,
    /// The job file; part paths are relative to it. Absent for a new or inline job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// True when the job differs from what was last opened from or saved to `path`.
    pub modified: bool,
    /// The steps `job.undo` would take back, newest first.
    pub undo: Vec<HistoryEntry>,
    /// The steps `job.redo` would make again, next first.
    pub redo: Vec<HistoryEntry>,
}

fn view(d: &JobDoc) -> JobView {
    JobView {
        job: d.value(),
        path: d.path.clone(),
        modified: d.modified(),
        undo: d.undo_entries(),
        redo: d.redo_entries(),
    }
}

/// The result of an edit, undo or redo.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EditResult {
    /// JSON pointers into the job of every value the step changed (empty when nothing changed).
    pub changed: Vec<String>,
    pub modified: bool,
    /// Steps that can be undone now.
    pub undo: usize,
    /// Steps that can be redone now.
    pub redo: usize,
    /// The id of the added operation (`op.add`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op_id: Option<String>,
}

fn result(d: &JobDoc, changed: Vec<String>, op_id: Option<String>) -> EditResult {
    EditResult {
        changed,
        modified: d.modified(),
        undo: d.undo_len(),
        redo: d.redo_len(),
        op_id,
    }
}

/// Records the validated job `new` as one undo step.
pub(crate) fn commit(
    ctx: &mut Ctx,
    new: Job,
    command: &str,
    summary: String,
    op_id: Option<String>,
) -> Result<Output<EditResult>, CommandError> {
    let d = ctx.session.job.as_mut().ok_or_else(no_open_job)?;
    let mut diagnostics = Vec::new();
    let changed = match d.commit(
        new,
        HistoryEntry {
            command: command.to_owned(),
            summary,
        },
    ) {
        Some((changed, trimmed)) => {
            if trimmed {
                diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    code::UNDO_TRIMMED,
                    format!(
                        "the history keeps {} steps; the oldest was dropped",
                        crate::edit::MAX_HISTORY
                    ),
                    None,
                ));
            }
            changed
        }
        None => {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                code::NO_CHANGE,
                "the edit leaves the job as it was; no undo step was recorded",
                None,
            ));
            Vec::new()
        }
    };
    Ok(Output {
        value: result(d, changed, op_id),
        diagnostics,
    })
}

fn guard_unsaved(ctx: &Ctx, discard: bool) -> Result<(), CommandError> {
    match &ctx.session.job {
        Some(d) if d.modified() && !discard => Err(CommandError::new(
            code::UNSAVED_CHANGES,
            "the open job has unsaved edits; save it with job.save, or pass `discard: true`",
        )
        .at(param("/discard"))),
        _ => Ok(()),
    }
}

/// Opening a job replaces the open one; say so when edits are thrown away (golden rule 2).
fn open(ctx: &mut Ctx, d: JobDoc) -> Output<JobView> {
    let mut diagnostics = Vec::new();
    if ctx.session.job.as_ref().is_some_and(JobDoc::modified) {
        diagnostics.push(Diagnostic::new(
            Severity::Warning,
            code::UNSAVED_CHANGES,
            "the unsaved edits of the previously open job were discarded",
            None,
        ));
    }
    let value = view(&d);
    ctx.session.job = Some(d);
    Output { value, diagnostics }
}

/// The preparation of the editing examples: the docs' facing job, opened inline.
fn open_call() -> Call {
    Call {
        command: "job.open".into(),
        params: json!({ "job": example_job() }),
    }
}

pub(crate) fn open_example() -> Vec<Call> {
    vec![open_call()]
}

/// The docs' job with a V-carving (`carve`, a 90° V-bit on a drawing) in place of the facing,
/// opened inline.
fn open_vcarve_example() -> Vec<Call> {
    let job = crate::commands::job::example_job_with(|j| {
        j["tools"][0] = json!({
            "id": "v90",
            "tool": {
                "number": 2, "name": "90 degree V-bit",
                "cutter": { "kind": "vbit", "d": 12.7, "angle": 90, "tip_d": 0 },
                "flute_length": 12, "shank_d": 6.35, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        });
        j["parts"][0] = json!({
            "id": "sign",
            "source": { "path": "sign.dxf", "sha256": "0".repeat(64), "format": "dxf" }
        });
        j["setups"][0]["operations"][0] = json!({
            "id": "carve", "tool": "v90", "geometry": { "part": "sign" },
            "kind": { "vcarve": {} },
            "feeds": { "rpm": 18000, "cut": 600, "plunge": 300 }
        });
    });
    vec![Call {
        command: "job.open".into(),
        params: json!({ "job": job }),
    }]
}

/// An open job with an inlay (D79): the pocket board, carving the design 2 mm deep after a
/// pocket that clears its floor (`clears`), and the plug board, with the design placed mirrored
/// and, with `plug`, the plug and the pocket clearing its floor.
fn open_inlay_example(plug: bool) -> Vec<Call> {
    let feeds = json!({ "rpm": 18000, "cut": 600, "plunge": 300 });
    let source = json!({ "path": "design.dxf", "sha256": "0".repeat(64), "format": "dxf" });
    let board = |id: &str, ops: Value| {
        json!({
            "id": id,
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [40, 30, 12] } },
                       "material": { "wood": { "kind": "maple" } } },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": ops
        })
    };
    // The plug's clearing pocket comes with the plug: it clears the floor of the carving it names.
    let plug_ops = if plug {
        json!([
            { "id": "plug-clear", "tool": "flat3", "kind": { "pocket": { "clears": "plug" } }, "feeds": feeds },
            inlay_plug()
        ])
    } else {
        json!([])
    };
    let job = crate::commands::job::example_job_with(|j| {
        j["tools"] = json!([
            { "id": "flat3", "tool": {
                "number": 1, "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 12, "shank_d": 3, "stickout": 20, "gauge_length": 50,
                "flutes": 2, "center_cutting": true } },
            { "id": "v60", "tool": {
                "number": 2, "name": "60 degree V-bit",
                "cutter": { "kind": "vbit", "d": 12, "angle": 60, "tip_d": 0 },
                "flute_length": 12, "shank_d": 6, "stickout": 25, "gauge_length": 55,
                "flutes": 2, "center_cutting": true } }
        ]);
        j["parts"] = json!([
            { "id": "design", "source": source },
            { "id": "design-mirrored", "source": source,
              "transform": [[-1, 0, 0, 40], [0, 1, 0, 0], [0, 0, 1, 0]] }
        ]);
        j["setups"] = json!([
            board(
                "pocket-board",
                json!([
                    { "id": "pocket-clear", "tool": "flat3", "kind": { "pocket": { "clears": "pocket" } },
                      "feeds": feeds },
                    { "id": "pocket", "tool": "v60", "kind": { "vcarve": { "flat_bottom": true } },
                      "geometry": { "part": "design" }, "feeds": feeds, "heights": { "bottom": -2 } }
                ])
            ),
            board("plug-board", plug_ops.clone())
        ]);
    });
    vec![Call {
        command: "job.open".into(),
        params: json!({ "job": job }),
    }]
}

/// The plug of [`open_inlay_example`]'s inlay: a 0.5 mm glue gap, its floor 2.5 mm deep, a
/// 3 mm margin around the mirrored design.
fn inlay_plug() -> Value {
    json!({
        "id": "plug", "tool": "v60", "geometry": { "part": "design-mirrored" },
        "kind": { "vcarve": { "inlay": { "of": "pocket", "glue_gap": 0.5, "depth": 2.5, "margin": 3 } } },
        "feeds": { "rpm": 18000, "cut": 600, "plunge": 300 }
    })
}

pub struct New;

/// `job.new`'s `libraries` (M2i.9): each a name a job can hold (not empty, at most
/// `MAX_NAME_CHARS` characters, none twice, at most `MAX_JOB_LIBRARIES`), and, when the front
/// end handed its libraries over (CLI, MCP), one of them. A name is never dropped: each problem
/// is an `invalid_value` at the param.
fn check_library_names(ctx: &Ctx, names: &[String]) -> Result<(), CommandError> {
    let bad = |pointer: String, message: String| {
        Err(CommandError::new(code::INVALID_VALUE, message).at(param(&pointer)))
    };
    if names.len() > pathcraft_job::MAX_JOB_LIBRARIES {
        return bad(
            "/libraries".to_owned(),
            format!(
                "{} libraries; a job uses at most {}",
                names.len(),
                pathcraft_job::MAX_JOB_LIBRARIES
            ),
        );
    }
    for (i, name) in names.iter().enumerate() {
        let at = format!("/libraries/{i}");
        if name.trim().is_empty() {
            return bad(at, "a library name is empty".to_owned());
        }
        if name.chars().count() > pathcraft_job::MAX_NAME_CHARS {
            return bad(
                at,
                format!(
                    "the library name is longer than {} characters",
                    pathcraft_job::MAX_NAME_CHARS
                ),
            );
        }
        if names.get(..i).is_some_and(|before| before.contains(name)) {
            return bad(at, format!("the library `{name}` is listed twice"));
        }
        // A library the front end did not load is no library here.
        if !ctx.tool_libraries.is_empty() && !ctx.tool_libraries.iter().any(|l| &l.name == name) {
            let known: Vec<&str> = ctx.tool_libraries.iter().map(|l| l.name.as_str()).collect();
            return bad(
                at,
                format!(
                    "`{name}` is not one of the tool libraries here ({}); tools.list lists them",
                    known.join(", ")
                ),
            );
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewParams {
    /// A machine id from the machine library.
    pub machine: String,
    /// Default: empty.
    #[serde(default)]
    pub name: String,
    /// True: replace an open job even if it has unsaved edits. Default: false.
    #[serde(default)]
    pub discard: bool,
    /// The tool libraries the job uses (D119), in the user's order: names, no tools (a tool
    /// comes into the job as its own copy). Each must be a library the front end loaded, when
    /// it loaded any. Default: none.
    #[serde(default)]
    pub libraries: Vec<String>,
}

impl Command for New {
    const ID: &'static str = "job.new";
    type Params = NewParams;
    type Output = JobView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Open a new, empty job for a machine in the session.".into(),
            body: "Call it to start a job from nothing; to start from an existing job or a \
                   built-in example, use `job.open`. The job has no tools, parts or setups yet; \
                   add them with `job.edit` and `op.add`. Returns the job as `job.get` does. It \
                   replaces the open job and its history.\n\n\
                   `libraries` names the tool libraries the job uses (D119; `tools.list` lists \
                   them): the job's `libraries`, names only, so the job still has no tools.\n\n\
                   A front end that hands its libraries to the engine (the CLI and the MCP \
                   server) has each name checked against them; the desktop app's engine has no \
                   list to check against, so the app says at start when a default library of \
                   its preferences is gone, and never sends it.\n\n\
                   Errors: `invalid_job` when `machine` is not an id of the machine library \
                   (`machine.list` lists them); `invalid_value` when a library name is empty, \
                   too long or listed twice, there are too many, or a name is not one of the \
                   libraries loaded here; `unsaved_changes` when the open job has unsaved \
                   edits: save them with `job.save`, or pass `discard: true` to drop them."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A new job".into(),
                    before: vec![],
                    params: json!({ "machine": "generic-grbl-300x300", "name": "bracket" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A new job that uses two tool libraries".into(),
                    before: vec![],
                    params: json!({
                        "machine": "generic-grbl-300x300",
                        "libraries": ["Shop", "Router bits"]
                    }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A library name listed twice".into(),
                    before: vec![],
                    params: json!({
                        "machine": "generic-grbl-300x300",
                        "libraries": ["Shop", "Shop"]
                    }),
                    expect: Expect::Error(code::INVALID_VALUE.into()),
                },
                Example {
                    title: "A machine that is not in the library".into(),
                    before: vec![],
                    params: json!({ "machine": "no-such-machine" }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: NewParams) -> Result<Output<JobView>, CommandError> {
        guard_unsaved(ctx, p.discard)?;
        check_library_names(ctx, &p.libraries)?;
        let mut v = json!({
            "schema": JOB_SCHEMA,
            "meta": { "name": p.name },
            "machine": { "ref": { "id": p.machine } },
            "tools": [], "parts": [], "setups": [],
        });
        if !p.libraries.is_empty() {
            v["libraries"] = json!(p.libraries);
        }
        let job = validate(ctx, &v, "").map_err(|mut e| {
            for d in &mut e.diagnostics {
                match &d.location {
                    Some(Location::Job { pointer, .. }) if pointer == "/machine/ref/id" => {
                        d.location = Some(param("/machine"));
                    }
                    // A library name's problem is the param's.
                    Some(Location::Job { pointer, .. }) if pointer.starts_with("/libraries") => {
                        d.location = Some(param(pointer));
                    }
                    _ => {}
                }
            }
            e.location = e.diagnostics.first().and_then(|d| d.location.clone());
            e
        })?;
        Ok(open(ctx, JobDoc::new(job, None, false)))
    }
}

pub struct Open;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenParams {
    /// Path of a `*.pcjob.json` file. Give this or `job`; with `job`, the file the job is
    /// saved to, which is not read.
    #[serde(default)]
    pub path: Option<String>,
    /// The job itself. Give this or `path`, or both to open it unsaved for that file.
    #[serde(default)]
    pub job: Option<Value>,
    /// True: replace an open job even if it has unsaved edits. Default: false.
    #[serde(default)]
    pub discard: bool,
}

impl Command for Open {
    const ID: &'static str = "job.open";
    type Params = OpenParams;
    type Output = JobView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Open a job file (or an inline job) in the session for editing.".into(),
            body: "Call it before editing a job (`job.edit`, `op.add`, `op.update`, …) or \
                   running it with `session: true`. Give a `path` (a built-in example is \
                   `builtin:examples/<name>/job.json`, readable but never writable) or an \
                   inline `job`. Both open the inline job as the unsaved state of that file, \
                   which is not read: its parts are found beside it and `job.save` writes it \
                   (the desktop app recovers an autosaved job so). The job is validated as `job.validate` does; an invalid job is \
                   not opened. It replaces the open job and its history. The result is the job \
                   in its canonical form, as `job.save` writes it, with every default written \
                   out.\n\n\
                   Errors: `io` when the file cannot be read (missing, or outside the MCP \
                   server's workspace roots); `invalid_job` with every problem located, as \
                   `job.validate` reports them; `unsaved_changes` when the open job has unsaved \
                   edits: save them with `job.save`, or pass `discard: true` to drop them."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Open an inline job".into(),
                    before: vec![],
                    params: json!({ "job": example_job() }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "An inline job for a file, opened unsaved".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "path": "recovered.pcjob.json" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A file that does not exist".into(),
                    before: vec![],
                    params: json!({ "path": "missing.pcjob.json" }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example {
                    title: "Unsaved edits are not discarded silently".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "op.update".into(),
                            params: json!({ "id": "op-1", "changes": { "feeds": { "cut": 900 } } }),
                        },
                    ],
                    params: json!({ "job": example_job() }),
                    expect: Expect::Error(code::UNSAVED_CHANGES.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: OpenParams) -> Result<Output<JobView>, CommandError> {
        guard_unsaved(ctx, p.discard)?;
        // Both: the inline job, unsaved, for the file at `path` (which is not read).
        let (path, unsaved_for) = match (p.path, &p.job) {
            (Some(path), Some(_)) => (None, Some(path)),
            (path, _) => (path, None),
        };
        let loaded = load_job(
            ctx,
            &JobSource {
                path,
                job: p.job,
                session: false,
            },
        )?;
        // A switched-off operation whose faces count in another file (D171).
        let stale = crate::faces::stale_warnings(&loaded);
        let doc = match unsaved_for {
            Some(path) => JobDoc::new(loaded.job, Some(path), false),
            None => {
                let saved = loaded.path.is_some();
                JobDoc::new(loaded.job, loaded.path, saved)
            }
        };
        let mut out = open(ctx, doc);
        out.diagnostics.extend(stale);
        Ok(out)
    }
}

pub struct Close;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloseParams {
    /// True: close the job even if it has unsaved edits. Default: false.
    #[serde(default)]
    pub discard: bool,
}

/// What `job.close` closed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Closed {
    /// Whether a job was open (false: nothing to close, and nothing changed).
    pub closed: bool,
    /// The file of the job that was closed; absent for a job never saved, or when none was
    /// open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Command for Close {
    const ID: &'static str = "job.close";
    type Params = CloseParams;
    type Output = Closed;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Close the job open in the session, so that no job is open.".into(),
            body: "Call it when you are done with a job and want none open, for instance \
                   before a run without `session: true` that must not see it. The job and its \
                   history leave the session; its file stays as it is. Afterwards `job.get` \
                   fails with `no_open_job` until `job.open` or `job.new`. Closing when no job \
                   is open changes nothing and returns `closed: false`.\n\n\
                   Errors: `unsaved_changes` when the open job has unsaved edits: save them \
                   with `job.save`, or pass `discard: true` to drop them (a warning then says \
                   they were dropped)."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Close a saved job".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "job.save".into(),
                            params: json!({ "path": "block.pcjob.json" }),
                        },
                    ],
                    params: json!({}),
                    expect: Expect::Ok(Some(json!({ "closed": true, "path": "block.pcjob.json" }))),
                },
                Example {
                    title: "No job is open".into(),
                    before: vec![],
                    params: json!({}),
                    expect: Expect::Ok(Some(json!({ "closed": false }))),
                },
                Example {
                    title: "Unsaved edits are not discarded silently".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "op.update".into(),
                            params: json!({ "id": "op-1", "changes": { "feeds": { "cut": 900 } } }),
                        },
                    ],
                    params: json!({}),
                    expect: Expect::Error(code::UNSAVED_CHANGES.into()),
                },
                Example {
                    title: "Drop the unsaved edits".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "op.update".into(),
                            params: json!({ "id": "op-1", "changes": { "feeds": { "cut": 900 } } }),
                        },
                    ],
                    params: json!({ "discard": true }),
                    expect: Expect::Ok(Some(json!({ "closed": true }))),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: CloseParams) -> Result<Output<Closed>, CommandError> {
        guard_unsaved(ctx, p.discard)?;
        let mut diagnostics = Vec::new();
        let Some(d) = ctx.session.job.take() else {
            return Ok(Output::new(Closed {
                closed: false,
                path: None,
            }));
        };
        if d.modified() {
            diagnostics.push(Diagnostic::new(
                Severity::Warning,
                code::UNSAVED_CHANGES,
                "the unsaved edits of the closed job were discarded",
                None,
            ));
        }
        Ok(Output {
            value: Closed {
                closed: true,
                path: d.path.clone(),
            },
            diagnostics,
        })
    }
}

pub struct Get;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

impl Command for Get {
    const ID: &'static str = "job.get";
    type Params = NoParams;
    type Output = JobView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "The job open in the session, whether it is modified, and its history.".into(),
            body: "Call it to read the job you are editing: the ids of its tools, parts, setups \
                   and operations, and the JSON pointers `job.edit` takes. Returns the job with \
                   every default written out, its file (`path`), whether it has unsaved edits \
                   (`modified`), and its history: `undo` lists the steps `job.undo` takes back, \
                   newest first; `redo` the steps `job.redo` makes again.\n\n\
                   Errors: `no_open_job` when no job is open: call `job.open` or `job.new` \
                   first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "The open job".into(),
                    before: open_example(),
                    params: json!({}),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "No job is open".into(),
                    before: vec![],
                    params: json!({}),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, _: NoParams) -> Result<Output<JobView>, CommandError> {
        Ok(Output::new(view(doc(ctx)?)))
    }
}

pub struct Save;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveParams {
    /// Where to write the job. Default: the file it was opened from or last saved to.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Saved {
    pub path: String,
    pub bytes: usize,
    /// SHA-256 of the written bytes, hex.
    pub sha256: String,
}

fn directory(path: &str) -> &str {
    path.rfind(['/', '\\'])
        .and_then(|i| path.get(..=i))
        .unwrap_or_default()
}

/// A `part_paths_relative` warning for each relative part path of `job` when it is written to
/// `path` in another directory than that of `old` (the file it came from, if any).
pub(crate) fn part_path_warnings(job: &Job, old: Option<&str>, path: &str) -> Vec<Diagnostic> {
    let moved = old.is_none_or(|old| directory(old) != directory(path));
    let mut diagnostics = Vec::new();
    for (i, part) in job.parts.iter().enumerate() {
        let rel = &part.source.path;
        if moved && !is_absolute(rel) {
            diagnostics.push(Diagnostic::new(
                Severity::Warning,
                code::PART_PATHS_RELATIVE,
                format!(
                    "part path `{rel}` is relative; it is now read from the directory of {path}"
                ),
                Some(Location::Job {
                    pointer: format!("/parts/{i}/source/path"),
                    at: None,
                }),
            ));
        }
    }
    diagnostics
}

/// A part path as a job written to a new file names it ([`rebase_path`]).
pub(crate) enum Rebased {
    /// Relative to the new file.
    Relative(String),
    /// No relative path leads there: the file's own path.
    Absolute(String),
    /// As it was: a relative path of a job that has no file yet, or an absolute one outside
    /// the new file's folder (a relative `..` path there would resolve elsewhere under a linked
    /// folder).
    Kept(String),
    /// A relative path whose old job file has no absolute path here, so that no path from
    /// the new file is known: as it was, read from the new file's folder from now on.
    Moved(String),
}

impl Rebased {
    pub(crate) fn path(self) -> String {
        match self {
            Rebased::Relative(p) | Rebased::Absolute(p) | Rebased::Kept(p) | Rebased::Moved(p) => p,
        }
    }
}

/// Part path `now` of a job read from file `old` (if any), named for the job written to `path`
/// (M2m.15): the same file, relative to `path` where a relative path leads there. An absolute
/// path is made relative only to a file in `path`'s folder or below; one elsewhere stays
/// absolute.
pub(crate) fn rebase_path(old: Option<&str>, path: &str, now: &str) -> Rebased {
    let file = if is_absolute(now) {
        now.to_owned()
    } else {
        match old {
            Some(o) => sibling(Some(o), now),
            None => return Rebased::Kept(now.to_owned()),
        }
    };
    let absolute = is_absolute(now);
    match relative_path(path, &file) {
        Some(rel) if !(absolute && rel.starts_with("..")) => Rebased::Relative(rel),
        Some(_) => Rebased::Kept(now.to_owned()),
        None if is_absolute(&file) => Rebased::Absolute(file),
        None => Rebased::Moved(now.to_owned()),
    }
}

/// The part paths of `job` written to `path` (M2m.15, architecture §3: relative to the job
/// file), one per part in order, and the warnings: each part's file, found from `old` (the
/// file the job came from, if any), is named relative to `path`, so the job saved anywhere
/// keeps reading the same files. Where no relative path leads there (another drive or share)
/// the path is written as it is, absolute, with a `part_paths_relative` warning, as is a relative
/// path whose old file has no absolute path here; an absolute path outside the new file's
/// folder stays absolute; a relative path of a job that has no file yet stays as it is, with
/// the warning of
/// [`part_path_warnings`].
pub(crate) fn rebased_part_paths(
    job: &Job,
    old: Option<&str>,
    path: &str,
) -> (Vec<String>, Vec<Diagnostic>) {
    let mut paths = Vec::with_capacity(job.parts.len());
    let mut diagnostics = Vec::new();
    for (i, part) in job.parts.iter().enumerate() {
        match rebase_path(old, path, &part.source.path) {
            Rebased::Kept(p) | Rebased::Relative(p) => paths.push(p),
            Rebased::Moved(p) => {
                diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    code::PART_PATHS_RELATIVE,
                    format!(
                        "part path `{p}` is relative to {}, from which no path to {path} is \
                         known; it is written as it is and now read from the folder of {path}",
                        old.unwrap_or("the job's old file")
                    ),
                    Some(Location::Job {
                        pointer: format!("/parts/{i}/source/path"),
                        at: None,
                    }),
                ));
                paths.push(p);
            }
            Rebased::Absolute(file) => {
                diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    code::PART_PATHS_RELATIVE,
                    format!(
                        "part path `{file}` has no path relative to {path} (another drive or \
                         share, or a built-in example's file); it is written as it is"
                    ),
                    Some(Location::Job {
                        pointer: format!("/parts/{i}/source/path"),
                        at: None,
                    }),
                ));
                paths.push(file);
            }
        }
    }
    if old.is_none() {
        diagnostics.extend(part_path_warnings(job, old, path));
    }
    (paths, diagnostics)
}

impl Command for Save {
    const ID: &'static str = "job.save";
    type Params = SaveParams;
    type Output = Saved;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Write the open job to its file (or to `path`).".into(),
            body: "Writes the canonical JSON of `pathcraft.job/1` (keys in a fixed order, a \
                   final newline), so saving the same job always gives the same bytes. The \
                   history stays; `modified` becomes false. A relative part path is written \
                   relative to the new job file, and an absolute one inside its folder too, so \
                   the job saved anywhere reads the same part files (their `sha256` unchanged); \
                   the open job and its undo steps take those paths. An absolute path elsewhere \
                   stays absolute; where no relative path leads to a part (another drive or \
                   share, a built-in example's `builtin:` file) it is written absolute, with a \
                   `part_paths_relative` warning, as is a relative path whose old file has no \
                   absolute path or a job that had no file yet. Returns the path written, its size and its SHA-256.\n\n\
                   Errors: `invalid_params` when the job has no file yet (a new or inline job, \
                   or a built-in example) and no `path` is given; `io` when the file cannot be \
                   written (a built-in path, or outside the MCP server's workspace roots); \
                   `no_open_job`."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    title: "Save a job opened inline".into(),
                    before: open_example(),
                    params: json!({ "path": "block.pcjob.json" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "An inline job has no file of its own".into(),
                    before: open_example(),
                    params: json!({}),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: SaveParams) -> Result<Output<Saved>, CommandError> {
        let d = doc(ctx)?;
        let path = p.path.or_else(|| d.path.clone()).ok_or_else(|| {
            CommandError::new(code::INVALID_PARAMS, "the job has no file yet; give `path`")
                .at(param("/path"))
        })?;
        let (paths, diagnostics) = rebased_part_paths(d.job(), d.path.as_deref(), &path);
        let mut job = d.job().clone();
        for (part, p) in job.parts.iter_mut().zip(&paths) {
            p.clone_into(&mut part.source.path);
        }
        let text = job.to_json();
        ctx.host.write(&path, text.as_bytes()).map_err(|e| {
            CommandError::new(code::IO, format!("cannot write {path}: {e}")).at(Location::File {
                path: path.clone(),
                pointer: None,
                line: None,
                column: None,
            })
        })?;
        if let Some(d) = ctx.session.job.as_mut() {
            d.set_part_paths(&paths);
            // The undo and redo steps name the same files for the new file too, so a step
            // undone after a save into another folder still finds its parts.
            let old = d.path.clone();
            d.rebase_history(|p| rebase_path(old.as_deref(), &path, p).path());
            d.mark_saved(path.clone());
        }
        Ok(Output {
            value: Saved {
                path,
                bytes: text.len(),
                sha256: sha256::hex(text.as_bytes()),
            },
            diagnostics,
        })
    }
}

pub struct Edit;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditParams {
    /// JSON Patch operations (RFC 6902), applied in order as one undo step.
    pub patch: Vec<PatchOp>,
    /// What the edit does, for the history. Default: the changed paths.
    #[serde(default)]
    pub summary: Option<String>,
}

impl Command for Edit {
    const ID: &'static str = "job.edit";
    type Params = EditParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Change any part of the open job with a JSON Patch (RFC 6902); one undo step."
                .into(),
            body: "Paths are JSON pointers into the job as `job.get` shows it (`/setups/0/stock`, \
                   `/parts/0/transform`, `/tools/-`). The operations `add`, `remove`, `replace`, \
                   `move`, `copy` and `test` apply in order; then the whole job is validated. If \
                   an operation does not apply (`invalid_params`, located at `/patch/<i>/path`) \
                   or the result is not a valid job (`invalid_job`, every problem located in \
                   the job as the edit would have left it), nothing changes. `changed` lists the \
                   pointers of the values that changed. Removing an optional field sets it back \
                   to its default. Call it for any change no other command makes (stock, WCS, \
                   fixtures, tools, parts, a setup's `nesting` with its instances and their \
                   placements); `op.add` and `op.update` are shorter for operations. A patch \
                   that changes an operation's kind keeps the fields it leaves, so a shared \
                   field the new kind ignores is refused here (`ignored_field`); `op.update` \
                   drops such fields with the old kind.\n\n\
                   Errors: `invalid_params` when a patch operation does not apply: read the \
                   pointers again with `job.get`; `invalid_job`: fix the fields the diagnostics \
                   point at; `no_open_job`: call `job.open` or `job.new` first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Make the stock 2 mm taller".into(),
                    before: open_example(),
                    params: json!({ "patch": [
                        { "op": "replace", "path": "/setups/0/stock/shape/box/max/2", "value": 23 }
                    ] }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/stock/shape/box/max/2"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A stock box with its maximum below its minimum is rejected".into(),
                    before: open_example(),
                    params: json!({ "patch": [
                        { "op": "replace", "path": "/setups/0/stock/shape/box/max/0", "value": -5 }
                    ] }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example {
                    title: "Place two instances of the part on the stock".into(),
                    before: open_example(),
                    params: json!({ "patch": [
                        { "op": "add", "path": "/setups/0/nesting", "value": { "instances": [
                            { "id": "block-1", "part": "block" },
                            { "id": "block-2", "part": "block",
                              "placement": { "offset": [50, 0, 0], "rotation_deg": 180 } }
                        ] } }
                    ] }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/nesting"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "Two instances with one id are rejected".into(),
                    before: open_example(),
                    params: json!({ "patch": [
                        { "op": "add", "path": "/setups/0/nesting", "value": { "instances": [
                            { "id": "block-1", "part": "block" },
                            { "id": "block-1", "part": "block" }
                        ] } }
                    ] }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example {
                    title: "A path that does not exist".into(),
                    before: open_example(),
                    params: json!({ "patch": [{ "op": "remove", "path": "/setups/7" }] }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: EditParams) -> Result<Output<EditResult>, CommandError> {
        let mut v = doc(ctx)?.value();
        if p.patch.is_empty() {
            return Err(
                CommandError::new(code::INVALID_PARAMS, "the patch has no operations")
                    .at(param("/patch")),
            );
        }
        for (i, op) in p.patch.iter().enumerate() {
            apply_op(&mut v, op).map_err(|e| {
                CommandError::new(
                    code::INVALID_PARAMS,
                    format!("patch operation {i}: {}", e.message),
                )
                .at(param(&format!("/patch/{i}/{}", e.field)))
            })?;
        }
        let job = validate(ctx, &v, "/patch")?;
        let summary = p.summary.unwrap_or_else(|| {
            let paths: Vec<&str> = p.patch.iter().map(PatchOp::path).collect();
            paths.join(", ")
        });
        commit(ctx, job, Self::ID, summary, None)
    }
}

/// Where operation `id` is: its setup index and its index there.
fn find_op(job: &Job, id: &str) -> Result<(usize, usize), CommandError> {
    job.setups
        .iter()
        .enumerate()
        .find_map(|(s, setup)| {
            setup
                .operations
                .iter()
                .position(|o| o.id == id)
                .map(|o| (s, o))
        })
        .ok_or_else(|| {
            CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!("no operation `{id}` in the job"),
            )
            .at(param("/id"))
        })
}

/// The index of setup `id`, or of the only setup when `id` is absent.
fn find_setup(job: &Job, id: Option<&str>) -> Result<usize, CommandError> {
    match id {
        Some(id) => job.setups.iter().position(|s| s.id == id).ok_or_else(|| {
            CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!("no setup `{id}` in the job"),
            )
            .at(param("/setup"))
        }),
        None if job.setups.len() == 1 => Ok(0),
        None => Err(CommandError::new(
            code::INVALID_PARAMS,
            format!("required: the job has {} setups", job.setups.len()),
        )
        .at(param("/setup"))),
    }
}

fn op_pointer(s: usize, o: usize) -> String {
    format!("/setups/{s}/operations/{o}")
}

/// Applies internally built patch operations and validates the result.
pub(crate) fn apply_and_validate(
    ctx: &Ctx,
    ops: &[PatchOp],
    origin: &str,
) -> Result<Job, CommandError> {
    let mut v = doc(ctx)?.value();
    for op in ops {
        apply_op(&mut v, op)
            .map_err(|e| CommandError::new(code::INVALID_PARAMS, e.message).at(param(origin)))?;
    }
    validate(ctx, &v, origin)
}

/// The id an operation of `kind` (as in the job file: `{ "drill": { … } }`) gets when it is
/// added without one: its kind's name (`drill`), or with the first free number from 2 where the
/// job uses that (`drill-2`), so the job tree reads what each operation is. A kind whose name is
/// no id (an invalid kind, which validation then reports) is named `op`. `used` says whether the
/// job has an operation of an id. The one rule for `op.add`, `region.preview` and the shell.
pub fn free_op_id(used: impl Fn(&str) -> bool, kind: &Value) -> String {
    let name = kind
        .as_object()
        .and_then(|m| m.keys().next().map(String::as_str))
        .or_else(|| kind.as_str())
        .filter(|k| {
            !k.is_empty()
                && k.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
        .unwrap_or("op");
    if !used(name) {
        return name.to_owned();
    }
    // At most as many ids are used as the job has operations, which a job's size bounds, and
    // one of the first `u32::MAX` numbers is free long before.
    (2..=u32::MAX)
        .map(|n| format!("{name}-{n}"))
        .find(|id| !used(id))
        .unwrap_or_else(|| name.to_owned())
}

pub struct OpAdd;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpAddParams {
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// The operation, as in the job file. Without `id` it is named by its kind (`drill`, `drill-2`).
    pub op: Value,
    /// Its place in the setup's run order (0 = first). Default: last.
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for OpAdd {
    const ID: &'static str = "op.add";
    type Params = OpAddParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Add an operation to a setup of the open job; one undo step.".into(),
            body: format!(
                "The operation is written as in the job file (`tool`, `kind`, `feeds`, …) and \
                   validated with the whole job; an invalid one changes nothing and every problem \
                   is located in the job as the edit would have left it. Without `setup` it goes \
                   to the job's only setup; without an `id` it is named by its kind \
                   (`facing`, or `facing-2` where the job has a `facing`), returned as `op_id`; \
                   without `index` it runs last. A pocket, or a Z-level roughing without adaptive \
                   passes, that names no `linking.entry` starts with a helix at {}° (or the tool's \
                   ramp limit where lower) of {} × the tool's radius, entered with a plunge where \
                   an area has no room for it (`or_plunge`).\n\n\
                   Errors: `invalid_job` when the operation or the job with it is invalid (an \
                   unknown tool, a field out of range): fix the fields the diagnostics point at; \
                   `no_open_job`: call `job.open` or `job.new` first.",
                crate::new_op::HELIX_ANGLE_DEG,
                crate::new_op::HELIX_R_OF_TOOL_RADIUS,
            ),
            read_only: true,
            examples: vec![
                Example {
                    title: "Add a second facing pass at a finer stepover".into(),
                    before: open_example(),
                    params: json!({ "op": {
                        "tool": "flat6", "kind": { "facing": { "stepover": 0.3 } },
                        "feeds": { "rpm": 18000, "cut": 900, "plunge": 300 }
                    } }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/operations"], "modified": true,
                        "undo": 1, "redo": 0, "op_id": "facing"
                    }))),
                },
                Example {
                    title: "Add the plug of an inlay (D79): it takes the regions, V-bit and \
                            depths from its pocket `pocket` on the other board"
                        .into(),
                    before: open_inlay_example(false),
                    params: json!({ "setup": "plug-board", "op": inlay_plug() }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/1/operations"], "modified": true,
                        "undo": 1, "redo": 0, "op_id": "plug"
                    }))),
                },
                Example {
                    title: "An operation with a tool the job does not have".into(),
                    before: open_example(),
                    params: json!({ "op": {
                        "tool": "nope", "kind": { "facing": {} },
                        "feeds": { "rpm": 18000, "cut": 900, "plunge": 300 }
                    } }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: OpAddParams) -> Result<Output<EditResult>, CommandError> {
        let job = doc(ctx)?.job();
        let s = find_setup(job, p.setup.as_deref())?;
        let len = job.setups.get(s).map_or(0, |x| x.operations.len());
        let index = p.index.unwrap_or(len);
        if index > len {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("the setup has {len} operations; index must be at most {len}"),
            )
            .at(param("/index")));
        }
        let mut op = p.op;
        let Value::Object(m) = &mut op else {
            return Err(
                CommandError::new(code::INVALID_PARAMS, "`op` must be an object").at(param("/op")),
            );
        };
        let id = match m.get("id") {
            Some(Value::String(id)) => id.clone(),
            Some(_) => {
                return Err(
                    CommandError::new(code::INVALID_PARAMS, "`id` must be a string")
                        .at(param("/op/id")),
                );
            }
            None => {
                let id = free_op_id(
                    |id| {
                        job.setups
                            .iter()
                            .any(|s| s.operations.iter().any(|o| o.id == id))
                    },
                    &m.get("kind").cloned().unwrap_or_default(),
                );
                m.insert("id".into(), Value::String(id.clone()));
                id
            }
        };
        // A new pocket or roughing that names no entry starts with the helix (D155, D164).
        crate::new_op::with_default_entry(&mut op, &job.tools);
        let path = push_token(&format!("/setups/{s}/operations"), &index.to_string());
        let new = apply_and_validate(ctx, &[PatchOp::Add { path, value: op }], "/op")?;
        commit(ctx, new, Self::ID, format!("add {id}"), Some(id))
    }
}

pub struct OpUpdate;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpUpdateParams {
    /// The operation id.
    pub id: String,
    /// A JSON Merge Patch (RFC 7396) of the operation: objects merge, `null` removes a field
    /// (it goes back to its default), anything else replaces.
    pub changes: Value,
}

impl Command for OpUpdate {
    const ID: &'static str = "op.update";
    type Params = OpUpdateParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Change fields of an operation of the open job; one undo step.".into(),
            body: "`changes` is merged into the operation as in RFC 7396: `{\"feeds\": {\"cut\": \
                   900}}` changes one feed, `{\"heights\": {\"bottom\": null}}` resets a height to \
                   its default, and `{\"kind\": {\"facing\": null, \"pocket\": {}}}` turns a \
                   facing into a pocket; a new kind drops the shared fields it does not read \
                   (a drill's entry, leads, step down, …) unless `changes` sets them, with a \
                   `kind_change_dropped` info for each. The job is validated as a whole; an \
                   invalid result \
                   changes nothing. Call it to change feeds, heights, the kind's parameters or \
                   the tool of an operation; `job.get` shows its fields. `changed` lists the \
                   pointers changed.\n\n\
                   Errors: `unknown_reference` when no operation has the id (`job.get` lists \
                   them); `invalid_job` when the result is invalid: fix the fields the \
                   diagnostics point at; `no_open_job`: call `job.open` or `job.new` first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A slower cutting feed".into(),
                    before: open_example(),
                    params: json!({ "id": "op-1", "changes": { "feeds": { "cut": 900 } } }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/operations/0/feeds/cut"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A V-carving whose walls meet the outline 1.5 mm below the stock \
                            top (an inlay's plug)"
                        .into(),
                    before: open_vcarve_example(),
                    params: json!({
                        "id": "carve",
                        "changes": { "kind": { "vcarve": { "start_depth": 1.5 } } }
                    }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/operations/0/kind/vcarve/start_depth"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A wider glue gap for an inlay's plug".into(),
                    before: open_inlay_example(true),
                    params: json!({
                        "id": "plug",
                        "changes": { "kind": { "vcarve": { "inlay": { "glue_gap": 0.3 } } } }
                    }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/1/operations/1/kind/vcarve/inlay/glue_gap"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "An inlay's plug may not set the start depth it takes from its \
                            pocket"
                        .into(),
                    before: open_inlay_example(true),
                    params: json!({
                        "id": "plug",
                        "changes": { "kind": { "vcarve": { "start_depth": 1.5 } } }
                    }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example {
                    title: "A negative start depth is rejected".into(),
                    before: open_vcarve_example(),
                    params: json!({
                        "id": "carve",
                        "changes": { "kind": { "vcarve": { "start_depth": -1 } } }
                    }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example {
                    title: "A negative stepover is rejected".into(),
                    before: open_example(),
                    params: json!({ "id": "op-1", "changes": { "kind": { "facing": { "stepover": -1 } } } }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example {
                    title: "An unknown operation".into(),
                    before: open_example(),
                    params: json!({ "id": "op-9", "changes": {} }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: OpUpdateParams) -> Result<Output<EditResult>, CommandError> {
        let d = doc(ctx)?;
        let (s, o) = find_op(d.job(), &p.id)?;
        if !p.changes.is_object() {
            return Err(
                CommandError::new(code::INVALID_PARAMS, "`changes` must be an object")
                    .at(param("/changes")),
            );
        }
        let path = op_pointer(s, o);
        let mut op = crate::edit::lookup(&d.value(), &path)
            .cloned()
            .unwrap_or(Value::Null);
        let before = kind_name(&op);
        merge_patch(&mut op, &p.changes);
        // A new kind: the shared fields it ignores (D165) go with the old kind, unless the
        // change itself sets them (then the validator says why they cannot stay), and an info
        // names each, so nothing is dropped unsaid.
        let dropped = if kind_name(&op) != before {
            drop_ignored(&mut op, &p.changes, &path)
        } else {
            Vec::new()
        };
        let new = apply_and_validate(ctx, &[PatchOp::Replace { path, value: op }], "/changes")?;
        let mut out = commit(ctx, new, Self::ID, format!("update {}", p.id), None)?;
        out.diagnostics.extend(dropped);
        Ok(out)
    }
}

/// The name of an operation's kind as the job file writes it (`pocket`); `None` for a `kind`
/// that is not an object of one member.
fn kind_name(op: &Value) -> Option<String> {
    let o = op.get("kind")?.as_object().filter(|o| o.len() == 1)?;
    o.keys().next().cloned()
}

/// Removes from `op` (the operation after a change of its kind) every shared field its new kind
/// ignores (`pathcraft_job::SharedField`, D165) that `changes` does not set itself, an entry
/// other than `plunge` among them; an info per field removed, at its pointer under the
/// operation's `path` in the job.
fn drop_ignored(op: &mut Value, changes: &Value, path: &str) -> Vec<Diagnostic> {
    let Ok(kind) = serde_json::from_value::<pathcraft_job::OpKind>(op["kind"].clone()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &field in kind.ignored_fields() {
        let ptr = field.pointer();
        if changes.pointer(ptr).is_some() {
            continue;
        }
        let set = match op.pointer(ptr) {
            None | Some(Value::Null) => false,
            Some(Value::String(s)) if field == pathcraft_job::SharedField::Entry => s != "plunge",
            Some(_) => true,
        };
        if !set {
            continue;
        }
        let Some((parent, member)) = ptr.rsplit_once('/') else {
            continue;
        };
        if let Some(o) = op.pointer_mut(parent).and_then(Value::as_object_mut) {
            o.remove(member);
        }
        out.push(Diagnostic::new(
            Severity::Info,
            code::KIND_CHANGE_DROPPED,
            format!(
                "`{}` was removed with the change to `{}`, whose kind does not read it",
                field.name(),
                kind.name()
            ),
            Some(Location::Job {
                pointer: format!("{path}{ptr}"),
                at: None,
            }),
        ));
    }
    out
}

pub struct OpRemove;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpIdParams {
    /// The operation id.
    pub id: String,
}

impl Command for OpRemove {
    const ID: &'static str = "op.remove";
    type Params = OpIdParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Remove an operation from the open job; one undo step.".into(),
            body: "The other operations keep their ids. To keep an operation but leave it out \
                   of the program, set its `enabled` to false with `op.update` instead. \
                   `changed` lists the pointers changed; `job.undo` brings it back.\n\n\
                   Errors: `unknown_reference` when no operation has the id (`job.get` lists \
                   them); `no_open_job`: call `job.open` or `job.new` first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Remove the facing operation".into(),
                    before: open_example(),
                    params: json!({ "id": "op-1" }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/operations"], "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "An unknown operation".into(),
                    before: open_example(),
                    params: json!({ "id": "op-9" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: OpIdParams) -> Result<Output<EditResult>, CommandError> {
        let (s, o) = find_op(doc(ctx)?.job(), &p.id)?;
        let path = op_pointer(s, o);
        let new = apply_and_validate(ctx, &[PatchOp::Remove { path }], "/id")?;
        commit(ctx, new, Self::ID, format!("remove {}", p.id), None)
    }
}

pub struct OpMove;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpMoveParams {
    /// The operation id.
    pub id: String,
    /// The setup to move it to. Default: its own setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// Its new place in that setup's run order (0 = first), counted without the operation.
    pub index: usize,
}

impl Command for OpMove {
    const ID: &'static str = "op.move";
    type Params = OpMoveParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Move an operation to another place in the run order (or another setup); \
                      one undo step."
                .into(),
            body: "Operations run in the order of their setup's list, so call it to cut one \
                   before another. `index` counts the target setup's operations without the \
                   moved one, so 0 makes it the first and the setup's length (without it) the \
                   last.\n\n\
                   Errors: `invalid_params` when `index` is past that length (at `/index`); \
                   `unknown_reference` for an unknown operation or setup (`job.get` lists them); \
                   `no_open_job`: call `job.open` or `job.new` first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Run a pocket before the facing".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "op.add".into(),
                            params: json!({ "op": {
                                "id": "finish", "tool": "flat6", "kind": { "facing": { "stepover": 0.3 } },
                                "feeds": { "rpm": 18000, "cut": 900, "plunge": 300 }
                            } }),
                        },
                    ],
                    params: json!({ "id": "finish", "index": 0 }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "An index past the end".into(),
                    before: open_example(),
                    params: json!({ "id": "op-1", "index": 3 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: OpMoveParams) -> Result<Output<EditResult>, CommandError> {
        let job = doc(ctx)?.job();
        let (s, o) = find_op(job, &p.id)?;
        let t = match p.setup.as_deref() {
            Some(_) => find_setup(job, p.setup.as_deref())?,
            None => s,
        };
        let len = job.setups.get(t).map_or(0, |x| x.operations.len());
        let len = if t == s { len.saturating_sub(1) } else { len };
        if p.index > len {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("the setup has {len} other operations; index must be at most {len}"),
            )
            .at(param("/index")));
        }
        let op = PatchOp::Move {
            from: op_pointer(s, o),
            path: op_pointer(t, p.index),
        };
        let new = apply_and_validate(ctx, &[op], "/index")?;
        commit(ctx, new, Self::ID, format!("move {}", p.id), None)
    }
}

pub struct References;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReferencesParams {
    /// The kind of item: `tool`, `laser`, `part`, `setup` or `operation`.
    pub kind: ItemKind,
    /// Its id.
    pub id: String,
}

/// Where an item's id is and the fields that name it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ReferencesView {
    /// The JSON pointer of the item's id in the job.
    pub id: String,
    /// The JSON pointers of every field that names the item, in file order.
    pub references: Vec<String>,
}

impl Command for References {
    const ID: &'static str = "job.references";
    type Params = ReferencesParams;
    type Output = ReferencesView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Where an item of the open job is named: its id and every field naming it."
                .into(),
            body: "Tools and lasers are named by the operations' `tool`; parts by a setup's \
                   `verify_part`, its `from_part` stock and `part_point` origin, and the \
                   operations' `geometry.part`; an operation by the `pocket.clears` of a pocket \
                   that clears its floor and the `vcarve.inlay.of` of its plug; nothing names a \
                   setup. A \
                   `job.edit` that changes an id replaces the value at each of these pointers \
                   too (what `job.rename` does in one step), so that one undo step renames the \
                   item together with other changes. Changes nothing. Call it before removing \
                   or replacing an item, to see what names it.\n\n\
                   Errors: `unknown_reference` when the job has no item of the kind with the id \
                   (`job.get` shows the ids); `no_open_job`: call `job.open` or `job.new` \
                   first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "The operations that cut with a tool".into(),
                    before: open_example(),
                    params: json!({ "kind": "tool", "id": "flat6" }),
                    expect: Expect::Ok(Some(json!({
                        "id": "/tools/0/id",
                        "references": ["/setups/0/operations/0/tool"]
                    }))),
                },
                Example {
                    title: "A tool the job does not have".into(),
                    before: open_example(),
                    params: json!({ "kind": "tool", "id": "nope" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: ReferencesParams) -> Result<Output<ReferencesView>, CommandError> {
        let job = doc(ctx)?.job();
        let id = job.id_pointer(p.kind, &p.id).ok_or_else(|| {
            CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!("no {} `{}` in the job", p.kind.name(), p.id),
            )
            .at(param("/id"))
        })?;
        Ok(Output::new(ReferencesView {
            id,
            references: job.references(p.kind, &p.id),
        }))
    }
}

pub struct Rename;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameParams {
    /// The kind of item: `tool`, `laser`, `part`, `setup` or `operation`.
    pub kind: ItemKind,
    /// Its id.
    pub from: String,
    /// Its new id: 1 to 64 of A-Z a-z 0-9 - _ ., unique among the job's items of the kind.
    pub to: String,
}

impl Command for Rename {
    const ID: &'static str = "job.rename";
    type Params = RenameParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Rename a tool, laser, part, setup or operation of the open job, and every \
                      field naming it; one undo step."
                .into(),
            body: "An item's id is its name. The rename changes it and every field that names \
                   the item (`job.references` lists them), so the job stays valid. An unknown \
                   item is `unknown_reference` (at `/from`); a new id that is not an id \
                   (`invalid_value`) or is taken by another item of the kind, or by a tool for a \
                   laser and a laser for a tool (`duplicate_id`), \
                   is located at `/to`, and nothing changes. `changed` lists the pointers \
                   changed."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Rename the tool; the operation cutting with it follows".into(),
                    before: open_example(),
                    params: json!({ "kind": "tool", "from": "flat6", "to": "endmill-6" }),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/operations/0/tool", "/tools/0/id"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A name another operation has".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "op.add".into(),
                            params: json!({ "op": {
                                "id": "finish", "tool": "flat6", "kind": { "facing": {} },
                                "feeds": { "rpm": 18000, "cut": 900, "plunge": 300 }
                            } }),
                        },
                    ],
                    params: json!({ "kind": "operation", "from": "op-1", "to": "finish" }),
                    expect: Expect::Error(code::DUPLICATE_ID.into()),
                },
                Example {
                    title: "A name with a character a file name cannot hold".into(),
                    before: open_example(),
                    params: json!({ "kind": "setup", "from": "top", "to": "top/flip" }),
                    expect: Expect::Error(code::INVALID_VALUE.into()),
                },
                Example {
                    title: "A part the job does not have".into(),
                    before: open_example(),
                    params: json!({ "kind": "part", "from": "nope", "to": "plate" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: RenameParams) -> Result<Output<EditResult>, CommandError> {
        let mut job = doc(ctx)?.job().clone();
        job.rename(p.kind, &p.from, &p.to).map_err(|e| {
            let at = if e.code == code::UNKNOWN_REFERENCE {
                "/from"
            } else {
                "/to"
            };
            CommandError::new(e.code, e.message).at(param(at))
        })?;
        let v = serde_json::to_value(&job)
            .map_err(|e| CommandError::new(code::INVALID_JOB, format!("the renamed job: {e}")))?;
        let new = validate(ctx, &v, "/to")?;
        let summary = format!("rename {} {} to {}", p.kind.name(), p.from, p.to);
        commit(ctx, new, Self::ID, summary, None)
    }
}

pub struct Undo;
pub struct Redo;

fn walk(ctx: &mut Ctx, back: bool) -> Result<Output<EditResult>, CommandError> {
    let d = doc(ctx)?;
    let (v, changed, entry) = match d.peek(back) {
        Some(Ok(x)) => x,
        Some(Err(e)) => {
            return Err(CommandError::new(
                code::INVALID_JOB,
                format!("the history does not apply to the job: {}", e.message),
            ));
        }
        None if back => {
            return Err(CommandError::new(
                code::NOTHING_TO_UNDO,
                "there is no edit to undo",
            ));
        }
        None => {
            return Err(CommandError::new(
                code::NOTHING_TO_REDO,
                "there is no edit to redo",
            ));
        }
    };
    let job = validate(ctx, &v, "")?;
    let d = ctx.session.job.as_mut().ok_or_else(no_open_job)?;
    d.step(back, job);
    let verb = if back { "undid" } else { "redid" };
    Ok(Output {
        value: result(d, changed, None),
        diagnostics: vec![Diagnostic::new(
            Severity::Info,
            if back { code::UNDONE } else { code::REDONE },
            format!("{verb} {}: {}", entry.command, entry.summary),
            None,
        )],
    })
}

impl Command for Undo {
    const ID: &'static str = "job.undo";
    type Params = NoParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Take back the last edit of the open job.".into(),
            body: "Returns the job exactly to its state before the edit (byte for byte as \
                   `job.save` writes it). The step moves to the redo list; a new edit clears \
                   that list. The history keeps the last 1000 steps. Call it to take back an \
                   edit that did not do what you meant. `changed` lists the pointers it \
                   changed.\n\n\
                   Errors: `nothing_to_undo` when the history is empty (no edit since the job \
                   was opened, or every one already undone); `no_open_job`."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Undo a feed change".into(),
                    before: vec![
                        open_call(),
                        Call {
                            command: "op.update".into(),
                            params: json!({ "id": "op-1", "changes": { "feeds": { "cut": 900 } } }),
                        },
                    ],
                    params: json!({}),
                    expect: Expect::Ok(Some(json!({
                        "changed": ["/setups/0/operations/0/feeds/cut"],
                        "modified": true, "undo": 0, "redo": 1
                    }))),
                },
                Example {
                    title: "Nothing to undo".into(),
                    before: open_example(),
                    params: json!({}),
                    expect: Expect::Error(code::NOTHING_TO_UNDO.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, _: NoParams) -> Result<Output<EditResult>, CommandError> {
        walk(ctx, true)
    }
}

impl Command for Redo {
    const ID: &'static str = "job.redo";
    type Params = NoParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Make the last undone edit of the open job again.".into(),
            body: "Returns the job exactly to its state after the edit; `changed` lists the \
                   pointers it changed. Call it after `job.undo` went one step too far.\n\n\
                   Errors: `nothing_to_redo` when nothing was undone since the last edit (a new \
                   edit clears the redo list; `job.get` lists it); `no_open_job`."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "Nothing to redo".into(),
                before: open_example(),
                params: json!({}),
                expect: Expect::Error(code::NOTHING_TO_REDO.into()),
            }],
        }
    }

    fn run(ctx: &mut Ctx, _: NoParams) -> Result<Output<EditResult>, CommandError> {
        walk(ctx, false)
    }
}
