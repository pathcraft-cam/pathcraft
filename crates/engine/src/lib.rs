//! Command registry, session and pipeline (architecture §9).
//!
//! Every action of the UI, the CLI and the MCP server is a registry command, invoked by id with
//! JSON params through `Registry::invoke`; there is no other path into the engine. Commands do
//! I/O only through the front end's `Host`, so the engine never touches the file system (§11).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]
// CommandError carries every diagnostic of a failed command; errors are the cold path, and
// boxing them would only add indirection to every signature.
#![allow(clippy::result_large_err)]

pub mod base64;
pub mod bundled_fonts;
pub mod commands;
pub mod cycle_time;
pub mod edit;
pub mod explain;
pub mod faces;
mod inlay;
pub use inlay::bit_reach;
pub use inlay::plug_bounds;
pub mod keep_down;
mod keep_outs;
mod laser;
pub mod libraries;
mod load;
pub mod nesting;
pub mod new_op;
pub use load::PartGeom;
pub mod parts_cache;
mod pipeline;
pub use pipeline::derived_part_refusal;
pub use pipeline::drawing_judgement_refusal;
pub mod plan_cache;
pub mod play;
pub mod pose;
pub mod preview;
pub mod progress;
pub use progress::Progress;
pub mod reuse;
pub mod sha256;
pub mod sim;
pub mod sim_region;
pub mod sim_rotary;
mod text;
pub mod transform;
mod turning;
mod verified;

pub use pathcraft_geom::Cancel;
use pathcraft_job::Machine;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Error and diagnostic codes of the engine (job, strategy and import codes pass through).
pub mod code {
    pub use pathcraft_strategy::code::*;
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    pub const INVALID_PARAMS: &str = "invalid_params";
    pub const INVALID_JOB: &str = "invalid_job";
    /// `op.update` changed an operation's kind and removed a shared field the new kind does
    /// not read (an info per field, D165).
    pub const KIND_CHANGE_DROPPED: &str = "kind_change_dropped";
    /// A tool library (`pathcraft.tools/1`) that does not read or check (`tools.load`,
    /// `tools.check`, `tools.save`).
    pub const INVALID_TOOL_LIBRARY: &str = "invalid_tool_library";
    /// A machine definition (`pathcraft.machine/1`) that does not read or check
    /// (`machine.check`, `machine.add`).
    pub const INVALID_MACHINE: &str = "invalid_machine";
    /// A machine the open job names cannot be removed from the library (`machine.remove`).
    pub const MACHINE_IN_USE: &str = "machine_in_use";
    /// No tool library was given: the demo tools of a fresh installation (an info).
    pub const DEMO_TOOLS: &str = "demo_tools";
    /// `tools.sync` gave a job tool a value of its library tool (an info per value).
    pub const TOOL_SYNCED: &str = "tool_synced";
    /// A job tool's library is not at hand; the job keeps its copy (an info).
    pub const LIBRARY_MISSING: &str = "library_missing";
    /// A job tool's library has no tool of its id; the job keeps its copy (an info).
    pub const LIBRARY_TOOL_MISSING: &str = "library_tool_missing";
    /// The job would not be valid with a library tool, so `tools.sync` left the job's copy (a
    /// warning).
    pub const TOOL_NOT_SYNCED: &str = "tool_not_synced";
    pub const IMPORT_FAILED: &str = "import_failed";
    pub const IO: &str = "io";
    pub const PART_CHANGED: &str = "part_changed";
    pub const BOUNDING_BOX: &str = "bounding_box";
    /// `part.replace`: a picked face or edge the part's new file does not have (a warning).
    pub const FACE_LOST: &str = "face_lost";
    /// `part.replace`: an operation kept none of its picked faces or edges, so it is switched
    /// off and selects `all` (a warning).
    pub const SELECTION_LOST: &str = "selection_lost";
    /// `part.replace`: a selected curve or region the part's new drawing does not have (a
    /// warning).
    pub const CURVE_LOST: &str = "curve_lost";
    /// `part.replace`: how many selected faces, edges, curves and regions the new file has
    /// unchanged (an info).
    pub const FACES_CARRIED: &str = "faces_carried";
    pub const IMPORT_WARNING: &str = "import_warning";
    /// Content an import ignored because it does not change the shape (3MF materials).
    pub const IMPORT_INFO: &str = "import_info";
    pub const INVALID_TOOLPATH: &str = "invalid_toolpath";
    /// An inlay's plug that does not fit its pocket (D79, `inlay`): turned over into it, its
    /// material stands past the pocket's walls by more than the oracle's gouge tolerance.
    pub const INLAY_INTERFERENCE: &str = "inlay_interference";
    /// How an inlay's plug fits its pocket (an info): the smallest gap between their walls.
    pub const INLAY_FIT: &str = "inlay_fit";
    /// Which finished shape the oracle judged a setup against (D30).
    pub const VERIFY_PART: &str = "verify_part";
    /// Linking lowered the feed of moves to the machine's axis limits or `max_plunge` (an info).
    pub const FEED_LIMITED: &str = "feed_limited";
    /// An operation of a rotary setup declares a radial engagement target, which the oracle does
    /// not measure there (a warning).
    pub const ENGAGEMENT_NOT_MEASURED: &str = "engagement_not_measured";
    /// A session command needs an open job (`job.new` or `job.open` first).
    pub const NO_OPEN_JOB: &str = "no_open_job";
    /// Opening or creating a job would discard unsaved edits (pass `discard: true`).
    pub const UNSAVED_CHANGES: &str = "unsaved_changes";
    pub const NOTHING_TO_UNDO: &str = "nothing_to_undo";
    pub const NOTHING_TO_REDO: &str = "nothing_to_redo";
    /// An edit left the job as it was; no undo step was recorded.
    pub const NO_CHANGE: &str = "no_change";
    /// The oldest undo step was dropped (`edit::MAX_HISTORY`).
    pub const UNDO_TRIMMED: &str = "undo_trimmed";
    /// A job saved to another directory keeps part paths relative to the new one.
    pub const PART_PATHS_RELATIVE: &str = "part_paths_relative";
    /// Which step `job.undo` took back (info).
    pub const UNDONE: &str = "undone";
    /// Which step `job.redo` made again (info).
    pub const REDONE: &str = "redone";
    /// Stored instances of a setup overlap, lie on a fixture, a keep-out or a flaw, or come
    /// closer than the separation (a warning where the setup is machined; `job.nest` stores no
    /// such layout).
    pub const NEST_LAYOUT: &str = "nest_layout";
    /// `job.nest` found no place on the stock for some instances.
    pub const DOES_NOT_FIT: &str = "does_not_fit";
    /// Engraved text names a font that is not there: `PATHCRAFT_FONTS_DIR` unset, or no
    /// `<stem>.svg` or `<stem>.jhf` in it (D78).
    pub const FONT_MISSING: &str = "font_missing";
    /// A font file that does not read as a single-line font, or a stem with a file of each
    /// format (D78).
    pub const FONT_INVALID: &str = "font_invalid";
    /// Engraved text holds characters its font has no glyph for, or whose glyph draws no
    /// stroke (D78).
    pub const GLYPH_MISSING: &str = "glyph_missing";
    /// Engraved text reaches beyond the stock's outline (a warning, D78).
    pub const TEXT_OFF_STOCK: &str = "text_off_stock";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Where a diagnostic points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Location {
    /// A JSON pointer into the command's params.
    Param { pointer: String },
    /// A place in a file: a JSON pointer, or a line and column.
    File {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pointer: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<usize>,
    },
    /// An operation by id.
    Op { op_id: String },
    /// A point in the workpiece frame (mm).
    Point { at: [f64; 3] },
    /// A line of a G-code program (1-based).
    GcodeLine { line: u32 },
    /// A JSON pointer into the job open in the session (`job.get`); for a rejected edit, into
    /// the job as the edit would have left it. `at`: the place in the workpiece frame (mm) a
    /// diagnostic of an operation is about, where it has one (a piece of material the tool
    /// cannot reach, a drilled hole's centre, M2l.12).
    Job {
        pointer: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 3]>,
    },
    /// Curves of a drawing, by their indices over every curve of it as the setup reads it
    /// (`geometry.select.curves`, counted from 0), and a place on them: a point in the
    /// workpiece frame (mm). A message names the same curves as contours, numbered from 1
    /// as the desktop app numbers them: its "contour 3" is `2` here.
    Curves {
        /// The drawing's part id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        curves: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 3]>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
}

impl Diagnostic {
    pub fn new(
        severity: Severity,
        code: &str,
        message: impl Into<String>,
        location: Option<Location>,
    ) -> Self {
        Diagnostic {
            severity,
            code: code.to_owned(),
            message: message.into(),
            location,
        }
    }
}

/// A command's result: the value plus every warning (warnings never vanish).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Output<T> {
    pub value: T,
    pub diagnostics: Vec<Diagnostic>,
}

impl<T> Output<T> {
    pub fn new(value: T) -> Self {
        Output {
            value,
            diagnostics: Vec::new(),
        }
    }
}

/// A failed command: a code the caller can act on, plus every problem found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CommandError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    /// Further problems (all validation errors, warnings found before the failure).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
}

impl CommandError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        CommandError {
            code: code.to_owned(),
            message: message.into(),
            location: None,
            diagnostics: Vec::new(),
        }
    }

    pub fn at(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }
}

/// The error of a command stopped by its cancellation token ([`Ctx::cancel`]).
pub fn cancelled() -> CommandError {
    CommandError::new(
        code::CANCELLED,
        "the command was cancelled; it changed nothing and wrote nothing",
    )
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CommandError {}

/// I/O provided by the front end. Paths are as the user gave them; the host resolves them
/// (and, for MCP, confines them to the workspace roots, §9).
pub trait Host {
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;
    /// Whether `path` names no file, as far as the host knows: `true` only when it is sure.
    /// A file it may not read (outside a workspace root, no permission, too large) is not
    /// absent; a read of it fails with its own reason. Engraved text tells a font that is not
    /// there from one that cannot be read by it (`text::load`).
    fn absent(&self, _path: &str) -> bool {
        false
    }
    /// Writes atomically (temporary file, then rename), so a failed command leaves no partial
    /// output (§13).
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String>;
}

/// Where the items of a posted program are: the lines each item wrote (in program order) and
/// the name of each file (`verified::file_labels`, as `job.run` names them).
#[derive(Debug, Clone, Default)]
pub struct PostedLines {
    pub lines: Vec<pathcraft_post::ItemLines>,
    pub names: Vec<String>,
}

/// Open documents. Grows with the commands that need it.
#[derive(Debug, Default)]
pub struct Session {
    /// The job open for editing, with its undo and redo history (`job.open`, `op.update`, …).
    pub job: Option<edit::JobDoc>,
    /// Imported parts by path, in mm (file units converted).
    pub parts: BTreeMap<String, PartGeom>,
    /// The last generated toolpath program, by job path or `<inline>`.
    pub programs: BTreeMap<String, pathcraft_ir::Program>,
    /// The G-code lines each item of the program in `programs` wrote, and the names of the
    /// files they are in, by the same key, when `job.run` posted it (`toolpath.generate` posts
    /// nothing and removes them): `view.scene` hands every toolpath segment its file and line.
    pub program_lines: BTreeMap<String, PostedLines>,
    /// The programs the last `job.run` posted and the oracle judged, by job source (as
    /// `programs`) and setup id, for simulation playback (`sim.stock`).
    pub simulations: BTreeMap<(String, String), sim::Simulation>,
    /// The last judged run per job source and setup, reused on identical inputs (M2e.11).
    pub runs: reuse::Runs,
    /// Imported parts, reused while their file and placement are the same (M2e.11).
    pub part_cache: parts_cache::Parts,
    /// Strategy plans, reused by an operation whose strategy inputs are the same (M2e.13).
    pub plan_cache: plan_cache::Plans,
}

impl Session {
    /// How many part imports this session ran; the others came from its cache (M2e.11).
    pub fn part_imports(&self) -> u64 {
        self.part_cache.imports()
    }

    /// How many operations this session planned; the others took a kept plan (M2e.13).
    pub fn plans_made(&self) -> u64 {
        self.plan_cache.planned()
    }
}

/// Where the front end found a machine of the library (M5.28, architecture §9, "Where the data
/// comes from"); `machine.list` shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineSource {
    /// Its file: `builtin:machines/<file>` for the built-in library, else the file's path.
    pub from: String,
    /// The files of the same id it hides, lower in the lookup order, nearest first.
    pub shadows: Vec<String>,
}

pub struct Ctx {
    pub session: Session,
    pub host: Box<dyn Host>,
    /// The machine library by id (loaded by the front end).
    pub machines: BTreeMap<String, Machine>,
    /// Where each machine of `machines` came from, by id, when the front end says (M5.28).
    pub machine_sources: BTreeMap<String, MachineSource>,
    /// The user's tool libraries in use (loaded by the front end from the configuration
    /// directory's `tool-libraries/`, D119): `tools.list` shows them, `tools.sync` refreshes
    /// a job's linked tools from them. Default: none.
    pub tool_libraries: Vec<libraries::LoadedLibrary>,
    /// The running command's cancellation token (M2e.9, `geom::cancel`): a front end that can
    /// cancel sets a fresh one before each command and may set it from another thread while the
    /// command runs. Never set by default. A command stopped by it returns `cancelled` and has
    /// changed nothing and written nothing ([`Ctx::checkpoint`]).
    pub cancel: Cancel,
    /// Where the running command reports its stage (M2l.3, [`progress`]): a front end that
    /// shows it sets a fresh one before each command and reads it from another thread. Never
    /// set by default; reporting never changes a result.
    pub progress: Progress,
    /// The directory of single-line fonts engraved text names by stem (`PATHCRAFT_FONTS_DIR`,
    /// set by the front end; D78). Read through `host`; unset, text cannot be engraved.
    pub fonts_dir: Option<String>,
}

impl Ctx {
    pub fn new(host: Box<dyn Host>, machines: BTreeMap<String, Machine>) -> Self {
        Ctx {
            session: Session::default(),
            host,
            machines,
            machine_sources: BTreeMap::new(),
            tool_libraries: Vec::new(),
            cancel: Cancel::never(),
            progress: Progress::none(),
            fonts_dir: None,
        }
    }

    /// A checkpoint of the running command: `cancelled` once its token is set. Commands check
    /// only before they change the session or write a file, so a cancelled command leaves both
    /// as they were.
    #[track_caller]
    pub fn checkpoint(&self) -> Result<(), CommandError> {
        self.cancel.check().map_err(|_| cancelled())
    }

    /// Reads a file through the host; errors carry the path.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, CommandError> {
        self.host.read(path).map_err(|e| {
            CommandError::new(code::IO, format!("cannot read {path}: {e}")).at(Location::File {
                path: path.to_owned(),
                pointer: None,
                line: None,
                column: None,
            })
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    /// Success; the value must equal this when given.
    Ok(Option<Value>),
    /// Failure with this error code.
    Error(String),
}

/// A command call, as an example's preparation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Call {
    pub command: String,
    pub params: Value,
}

/// A documented example; every example runs as a test (§9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Example {
    pub title: String,
    /// Calls that run first, in the same session, and must succeed (opening a job to edit, for
    /// example). Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<Call>,
    pub params: Value,
    pub expect: Expect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CommandDocs {
    pub summary: String,
    /// Markdown.
    pub body: String,
    /// True when the command writes no files and changes nothing outside the session; MCP
    /// marks it `readOnlyHint`, otherwise `destructiveHint`.
    pub read_only: bool,
    pub examples: Vec<Example>,
}

pub trait Command {
    const ID: &'static str;
    type Params: DeserializeOwned + JsonSchema;
    type Output: Serialize + JsonSchema;
    fn docs() -> CommandDocs;
    fn run(ctx: &mut Ctx, params: Self::Params) -> Result<Output<Self::Output>, CommandError>;
}

type Invoke = fn(&mut Ctx, Value) -> Result<Value, CommandError>;

/// A registered command with its type erased.
pub struct Entry {
    pub id: &'static str,
    pub docs: CommandDocs,
    pub params_schema: Value,
    pub output_schema: Value,
    invoke: Invoke,
}

fn invoke_typed<C: Command>(ctx: &mut Ctx, params: Value) -> Result<Value, CommandError> {
    let params = if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    };
    let p: C::Params = serde_json::from_value(params)
        .map_err(|e| CommandError::new(code::INVALID_PARAMS, format!("{}: {e}", C::ID)))?;
    let out = C::run(ctx, p)?;
    serde_json::to_value(out)
        .map_err(|e| CommandError::new(code::INVALID_PARAMS, format!("{}: output: {e}", C::ID)))
}

fn schema<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

/// Every command, by id in sorted order.
pub struct Registry {
    entries: BTreeMap<&'static str, Entry>,
}

impl Registry {
    /// The registry with every command of this build.
    pub fn new() -> Self {
        let mut r = Registry {
            entries: BTreeMap::new(),
        };
        commands::register(&mut r);
        r
    }

    pub fn add<C: Command>(&mut self) {
        self.entries.insert(
            C::ID,
            Entry {
                id: C::ID,
                docs: C::docs(),
                params_schema: schema::<C::Params>(),
                output_schema: schema::<Output<C::Output>>(),
                invoke: invoke_typed::<C>,
            },
        );
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }

    /// Runs command `id` with JSON `params`; the result is `{ "value": …, "diagnostics": […] }`.
    pub fn invoke(&self, ctx: &mut Ctx, id: &str, params: Value) -> Result<Value, CommandError> {
        if id == commands::meta::LIST || id == commands::meta::DESCRIBE {
            return commands::meta::run(self, id, params);
        }
        let entry = self.entries.get(id).ok_or_else(|| {
            CommandError::new(
                code::UNKNOWN_COMMAND,
                format!("no command `{id}`; see command.list"),
            )
        })?;
        (entry.invoke)(ctx, params)
    }
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod nesting_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod corpus_rotary;
#[cfg(test)]
mod corpus_rotary_tests;
#[cfg(test)]
mod corpus_tests;

#[cfg(test)]
mod corpus_3d_tests;

#[cfg(test)]
mod corpus_m4_tests;

#[cfg(test)]
mod corpus_nest_tests;

#[cfg(test)]
mod corpus_hemisphere_tests;

#[cfg(test)]
mod corpus_ruler_tests;

#[cfg(test)]
mod dropcutter_oracle_tests;

#[cfg(test)]
mod dropcutter_tests;

#[cfg(test)]
mod dropcutter_body_tests;

#[cfg(test)]
mod edit_tests;

#[cfg(test)]
mod crossing_tests;

#[cfg(test)]
mod explain_tests;
#[cfg(test)]
pub(crate) mod test_font;
#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod laser_post_tests;

#[cfg(test)]
mod laser_ops_tests;

#[cfg(test)]
mod laser_projected_tests;

#[cfg(test)]
mod corpus_ruler_focus_tests;

#[cfg(test)]
mod part_transform_tests;
#[cfg(test)]
mod pose_tests;

#[cfg(test)]
mod step_tests;

#[cfg(test)]
mod faces_tests;
#[cfg(test)]
mod verify_ignore_tests;

#[cfg(test)]
mod threemf_tests;

#[cfg(test)]
mod waterline_tests;

#[cfg(test)]
mod steep_shallow_tests;

#[cfg(test)]
mod zlevel_tests;

#[cfg(test)]
mod material_tests;

#[cfg(test)]
mod rest3d_tests;

#[cfg(test)]
mod feed_tests;

#[cfg(test)]
mod adaptive_tests;
#[cfg(test)]
mod chamfer_edges_tests;
#[cfg(test)]
mod chamfer_tests;
#[cfg(test)]
mod cleared_tests;
#[cfg(test)]
mod minimum_tests;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod sim_region_tests;
#[cfg(test)]
mod sim_rotary_tests;
#[cfg(test)]
mod thread_faces_tests;
#[cfg(test)]
mod thread_tests;

#[cfg(test)]
mod adaptive_level_tests;
#[cfg(test)]
mod below_axis_tests;
#[cfg(test)]
mod cancel_tests;
#[cfg(test)]
mod cutter_kinds_tests;
#[cfg(test)]
mod engagement_tests;
#[cfg(test)]
mod engrave_tests;
#[cfg(test)]
mod hemisphere_offset_tests;
#[cfg(test)]
mod indexed_tests;
#[cfg(test)]
mod inlay_tests;
#[cfg(test)]
mod isolation_tests;
#[cfg(test)]
mod laser_tests;
#[cfg(test)]
mod machine_library_tests;
#[cfg(test)]
mod projected_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod rotary_tests;
#[cfg(test)]
mod turning_tests;
#[cfg(test)]
mod vcarve_tests;
#[cfg(test)]
mod zlevel_morph_tests;
