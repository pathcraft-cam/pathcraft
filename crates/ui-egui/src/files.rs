//! Files (M2b.5, architecture §9.1): native open and save dialogs, drag-and-drop onto the
//! window, the recent files and the start screen.
//!
//! The shell only picks paths here. Opening, saving, importing and exporting stay the registry
//! commands they were (`job.open`, `job.save`, `part.import` with `job.edit`, `job.run`), run
//! through [`Shell::call`] and listed in the Commands tab; typed absolute paths keep working
//! beside the dialogs.
//!
//! What the desktop provides comes in through traits the front end implements: a
//! [`FileDialog`] (the app: rfd's native dialogs; the tests: a fake that answers from a list),
//! [`Settings`] (the app: a file in the user's configuration directory, written through its
//! desktop `Host`; the tests: memory) and a [`FileManager`] that shows a folder (the app: the
//! system's file manager; the tests: a fake that records what it was asked, M2b.23). Without
//! them the dialog buttons and *Show folder* are disabled with the reason, and no recent files
//! are kept.
//!
//! Each file action starts an action of the Messages tab ([`crate::messages`]): open and save
//! of [`Scope::Job`], an import of [`Scope::Import`], a drop of [`Scope::Drop`] (one drop is one
//! action, whatever it opens and imports). Their errors go there, with the shell's codes in
//! [`crate::messages::code`]; a problem with the stored recent files is a start-up notice.

use crate::Shell;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::path_prompt::PathFor;
use crate::path_prompt::PathPrompt;
use crate::theme;
use crate::theme::ActionButton;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::path::Path;

/// Parts imported one after another off the UI thread (M2e.9, [`crate::busy`]): an import
/// from the dialog, the recent files or the empty state, or the parts of a drop.
pub(crate) struct Import {
    /// The parts still to import.
    pub queue: std::collections::VecDeque<String>,
    /// The part whose `part.import` runs.
    pub path: String,
    /// What the action says after the parts (a drop's files it does not use).
    pub problems: Vec<(&'static str, String)>,
    /// The `discard` of a new job for the parts, as the action had it when it started.
    pub discard: bool,
}

/// A file filter of a dialog: its name and the extensions it shows (without the dot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filter {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

/// The extensions of the part formats `part.import` reads.
pub const PART_EXTENSIONS: [&str; 6] = ["stl", "3mf", "step", "stp", "dxf", "svg"];

/// Job files.
pub const JOB_FILTERS: &[Filter] = &[Filter {
    name: "PathCraft job (.json)",
    extensions: &["json"],
}];

/// Parts and drawings: all of them first, then each format.
pub const PART_FILTERS: &[Filter] = &[
    Filter {
        name: "Parts and drawings",
        extensions: &PART_EXTENSIONS,
    },
    Filter {
        name: "STL mesh (.stl)",
        extensions: &["stl"],
    },
    Filter {
        name: "3MF package (.3mf)",
        extensions: &["3mf"],
    },
    Filter {
        name: "STEP model (.step, .stp)",
        extensions: &["step", "stp"],
    },
    Filter {
        name: "DXF drawing (.dxf)",
        extensions: &["dxf"],
    },
    Filter {
        name: "SVG drawing (.svg)",
        extensions: &["svg"],
    },
];

/// G-code programs, for the export.
pub const GCODE_FILTERS: &[Filter] = &[Filter {
    name: "G-code (.nc, .gcode, .ngc, .tap)",
    extensions: &["nc", "gcode", "ngc", "tap"],
}];

/// What a dialog is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogRequest {
    pub title: &'static str,
    pub filters: &'static [Filter],
    /// The directory it starts in, absolute.
    pub directory: Option<String>,
    /// A save dialog's suggested file name.
    pub file_name: Option<String>,
}

/// A dialog's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// The absolute path chosen.
    Path(String),
    /// The user closed the dialog without choosing: nothing happens.
    Cancelled,
    /// The dialog could not be shown, or its answer cannot be used (a path that is not valid
    /// text): shown as an error, the user types the path instead.
    Failed(String),
}

/// Native file dialogs. They only pick a path; the command that uses it is the shell's. Each
/// starts in the request's directory when it has one.
pub trait FileDialog {
    fn open(&mut self, request: &DialogRequest) -> Picked;
    fn save(&mut self, request: &DialogRequest) -> Picked;
    /// A folder (the Preferences' default folders, M2c.4); the request has no filters.
    fn folder(&mut self, request: &DialogRequest) -> Picked;
}

/// The desktop's file manager (M2b.23): it shows a folder, as the export toast's *Show folder*
/// asks. Like the file dialog it is a host action outside the registry: it runs no command and
/// changes nothing in the job.
pub trait FileManager {
    /// Shows the folder `dir` (absolute) in the file manager; the error says why it could not.
    fn show_folder(&mut self, dir: &str) -> Result<(), String>;
}

/// The shell's small store of settings (the recent files), by name, and whether a file is
/// there (recent files that are gone are shown as missing).
pub trait Settings {
    /// The stored bytes, `None` when nothing was stored yet.
    fn load(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
    /// Stores under `name`, which may lie in a folder of the store (`tool-libraries/a.json`):
    /// the folder is made with its first file.
    fn store(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn exists(&self, path: &str) -> bool;
    /// Whether `path` is a folder that is there (M2l.14: a typed path naming one is refused).
    /// A store that cannot tell says no.
    fn is_dir(&self, path: &str) -> bool {
        let _ = path;
        false
    }
    /// The names of the files stored in the folder `dir` of the store (`a.json`, without the
    /// folder), in any order; `None` when there is no such folder. Every store answers for
    /// itself: there is no default, since "no folder" starts the tool libraries anew.
    fn names(&self, dir: &str) -> Result<Option<Vec<String>>, String>;
    /// Renames the stored `from` to `to` (M2i.9: a tool library set aside). Never over a name
    /// that is there: that is an error, as is a `from` that is not.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String>;
    /// The folder the store keeps its files in, absolute, for the user to open (M2i.9: the
    /// configuration folder); `None` when the store is no folder.
    fn folder(&self) -> Option<String> {
        None
    }
}

/// What a file is, by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// A job file (`.json`): it opens the job.
    Job,
    /// A part or drawing (`PART_EXTENSIONS`): it is imported into the open job, or into a new
    /// one.
    Part,
}

impl FileKind {
    fn name(self) -> &'static str {
        match self {
            FileKind::Job => "job",
            FileKind::Part => "part",
        }
    }
}

/// The extension of `path`, lower case, without the dot; empty when it has none.
pub(crate) fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// The kind of `path` by its extension, `None` for anything else.
pub fn kind_of(path: &str) -> Option<FileKind> {
    let ext = extension(path);
    if ext == "json" {
        Some(FileKind::Job)
    } else if PART_EXTENSIONS.contains(&ext.as_str()) {
        Some(FileKind::Part)
    } else {
        None
    }
}

/// What PathCraft opens, for an error about a file it does not.
const WHAT_OPENS: &str = "PathCraft opens job files (.json) and imports STL, 3MF, STEP (.step, \
                          .stp), DXF and SVG parts";

/// Why `path` is not opened: its extension names no format PathCraft reads.
fn not_read(path: &str) -> String {
    match extension(path).as_str() {
        "" => format!("{path}: a file without an extension; {WHAT_OPENS}"),
        ext => format!("{path}: .{ext} is not a file PathCraft reads: {WHAT_OPENS}"),
    }
}

/// The most files one drop opens or imports; the rest are listed as left out.
pub const MAX_DROPPED: usize = 32;

/// The file name of `path`, or the whole path.
pub(crate) fn file_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}

/// The directory of `path`, or nothing.
pub(crate) fn directory(path: &str) -> Option<String> {
    Path::new(path)
        .parent()
        .and_then(|p| p.to_str())
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
}

/// The file name without its extension, as a job's or a part's name.
fn stem(path: &str) -> &str {
    Path::new(path)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("part")
}

// ---------------------------------------------------------------------------------------------
// Recent files.

/// The settings name of the recent files list.
pub const RECENT_NAME: &str = "recent.json";

/// The schema id of the recent files list (`{"schema", "files": [{"path", "kind"}]}`).
pub const RECENT_SCHEMA: &str = "pathcraft.recent/1";

/// The most recent files kept; older ones drop off the end.
pub const MAX_RECENT: usize = 10;

/// The largest recent files list read; a larger file is not one this shell wrote.
pub const MAX_RECENT_BYTES: usize = 64 * 1024;

/// One recent file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentEntry {
    /// Absolute.
    pub path: String,
    pub kind: FileKind,
}

/// The recent files, newest first, at most [`MAX_RECENT`], each path once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentFiles {
    entries: Vec<RecentEntry>,
}

impl RecentFiles {
    pub fn entries(&self) -> &[RecentEntry] {
        &self.entries
    }

    /// Puts `path` first (moving it there if it is listed already) and drops the oldest past
    /// [`MAX_RECENT`].
    pub fn add(&mut self, path: &str, kind: FileKind) {
        self.entries.retain(|e| e.path != path);
        self.entries.insert(
            0,
            RecentEntry {
                path: path.to_owned(),
                kind,
            },
        );
        self.entries.truncate(MAX_RECENT);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The newest entry of a kind.
    pub fn newest(&self, kind: FileKind) -> Option<&RecentEntry> {
        self.entries.iter().find(|e| e.kind == kind)
    }

    /// The list as it is stored.
    pub fn to_bytes(&self) -> Vec<u8> {
        let files: Vec<Value> = self
            .entries
            .iter()
            .map(|e| json!({ "path": e.path, "kind": e.kind.name() }))
            .collect();
        let v = json!({ "schema": RECENT_SCHEMA, "files": files });
        let mut s = serde_json::to_string_pretty(&v).unwrap_or_default();
        s.push('\n');
        s.into_bytes()
    }

    /// Reads a stored list. Whatever is wrong with it is a problem to report, never a panic:
    /// a file that is not such a list gives an empty list; entries that are not absolute
    /// paths of a known kind, repeats and those past [`MAX_RECENT`] are left out.
    pub fn parse(bytes: &[u8]) -> (RecentFiles, Vec<String>) {
        let mut problems = Vec::new();
        let mut list = RecentFiles::default();
        if bytes.len() > MAX_RECENT_BYTES {
            problems.push(format!(
                "the recent files list is larger than {MAX_RECENT_BYTES} bytes; it starts empty"
            ));
            return (list, problems);
        }
        let v: Value = match serde_json::from_slice(bytes) {
            Ok(v) => v,
            Err(e) => {
                problems.push(format!(
                    "the recent files list is not valid JSON ({e}); it starts empty"
                ));
                return (list, problems);
            }
        };
        if v["schema"] != RECENT_SCHEMA {
            problems.push(format!(
                "the recent files list is not a {RECENT_SCHEMA} list; it starts empty"
            ));
            return (list, problems);
        }
        let Some(files) = v["files"].as_array() else {
            problems.push("the recent files list has no `files` array; it starts empty".into());
            return (list, problems);
        };
        let mut left_out = 0usize;
        for f in files {
            let kind = match f["kind"].as_str() {
                Some("job") => Some(FileKind::Job),
                Some("part") => Some(FileKind::Part),
                _ => None,
            };
            let path = f["path"].as_str().filter(|p| Path::new(p).is_absolute());
            match (path, kind) {
                (Some(path), Some(kind))
                    if list.entries.len() < MAX_RECENT
                        && !list.entries.iter().any(|e| e.path == path) =>
                {
                    list.entries.push(RecentEntry {
                        path: path.to_owned(),
                        kind,
                    });
                }
                _ => left_out = left_out.saturating_add(1),
            }
        }
        if left_out > 0 {
            problems.push(format!(
                "{left_out} entries of the recent files list were left out (not an absolute \
                 path of a job or part, listed twice, or more than {MAX_RECENT})"
            ));
        }
        (list, problems)
    }
}

// ---------------------------------------------------------------------------------------------
// Examples.

/// A job of the examples (the repository's `corpus/`, parts generated in code), on the start
/// screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Example {
    /// Its directory's name (`07-pocket-rect`).
    pub name: String,
    /// The absolute path of its job file.
    pub job: String,
    /// What it shows (the job's `meta.notes`): its first clause under the button, all of it in
    /// the tooltip.
    pub notes: String,
    /// The heading of its group (M2l.1); the examples come in group order, and one with no
    /// group is shown under none.
    pub group: String,
    /// The single-line fonts it needs that are not where `PATHCRAFT_FONTS_DIR` points (D153):
    /// the start screen says how to set it.
    pub missing_fonts: Vec<String>,
}

/// The first clause of an example's notes: up to the first `: ` or `. `, without the full stop.
pub fn notes_summary(notes: &str) -> &str {
    let end = [": ", ". "]
        .iter()
        .filter_map(|sep| notes.find(sep))
        .min()
        .unwrap_or(notes.len());
    notes
        .get(..end)
        .unwrap_or(notes)
        .trim_end_matches('.')
        .trim()
}

/// The front end's file services and what the shell keeps of them.
#[derive(Default)]
pub(crate) struct Files {
    pub dialog: Option<Box<dyn FileDialog>>,
    pub settings: Option<Box<dyn Settings>>,
    /// Shows the folder of exported files (M2b.23).
    pub folders: Option<Box<dyn FileManager>>,
    pub recent: RecentFiles,
    pub examples: Vec<Example>,
    /// Where the examples were looked for and why there are none, for the start screen.
    pub examples_note: Option<String>,
    /// The path typed where the dialog failed (M2l.14), while it is asked for.
    pub path_prompt: Option<crate::path_prompt::PathPrompt>,
}

/// The label prefixes of the start screen's (and the Open recent menu's) rows; the rest of the
/// label is the file. [`crate::actions::ROWS`] names their commands.
pub const RECENT_JOB: &str = "Recent job: ";
pub const RECENT_PART: &str = "Recent part: ";
pub const EXAMPLE: &str = "Example: ";

/// The label of a recent entry's row.
pub fn recent_label(e: &RecentEntry) -> String {
    let prefix = match e.kind {
        FileKind::Job => RECENT_JOB,
        FileKind::Part => RECENT_PART,
    };
    match directory(&e.path) {
        Some(dir) => format!("{prefix}{} in {dir}", file_name(&e.path)),
        None => format!("{prefix}{}", e.path),
    }
}

/// The scope of an action on a file of `kind`.
fn scope_of(kind: FileKind) -> Scope {
    match kind {
        FileKind::Job => Scope::Job,
        FileKind::Part => Scope::Import,
    }
}

impl Shell {
    /// The front end's native file dialogs (M2b.5); without them the dialog buttons are
    /// disabled and paths are typed.
    pub fn with_dialog(mut self, dialog: Box<dyn FileDialog>) -> Self {
        self.files.dialog = Some(dialog);
        self
    }

    /// The front end's file manager (M2b.23): the export toast's *Show folder* opens the folder
    /// the files went to; without it the button is disabled with the reason.
    pub fn with_file_manager(mut self, folders: Box<dyn FileManager>) -> Self {
        self.files.folders = Some(folders);
        self
    }

    /// The front end's settings store: the recent files are read from it on the first frame
    /// and written to it after every change.
    pub fn with_settings(mut self, settings: Box<dyn Settings>) -> Self {
        self.files.settings = Some(settings);
        self
    }

    /// The examples for the start screen; `note` says why there are none, when there are none.
    pub fn with_examples(mut self, examples: Vec<Example>, note: Option<String>) -> Self {
        self.files.examples = examples;
        self.files.examples_note = note;
        self
    }

    pub fn recent(&self) -> &RecentFiles {
        &self.files.recent
    }

    /// Reads the recent files (first frame); a problem with them is a start-up notice (the
    /// Messages tab), and the list starts as much as could be read.
    pub(crate) fn load_recent(&mut self) {
        let Some(s) = &self.files.settings else {
            return;
        };
        match s.load(RECENT_NAME) {
            Ok(None) => {}
            Ok(Some(bytes)) => {
                let (list, problems) = RecentFiles::parse(&bytes);
                self.files.recent = list;
                for p in problems {
                    self.notice(p);
                }
            }
            Err(e) => self.notice(format!(
                "the recent files list cannot be read ({e}); it starts empty"
            )),
        }
    }

    /// Puts `path` first in the recent files and stores the list.
    pub(crate) fn remember(&mut self, path: &str, kind: FileKind) {
        if self.files.settings.is_none() {
            return;
        }
        self.files.recent.add(path, kind);
        self.store_recent();
    }

    /// Writes the recent files list; a failure is a warning of the action under way, which
    /// itself is done.
    fn store_recent(&mut self) {
        let bytes = self.files.recent.to_bytes();
        let Some(s) = self.files.settings.as_mut() else {
            return;
        };
        if let Err(e) = s.store(RECENT_NAME, &bytes) {
            self.msgs.push(
                Severity::Warning,
                code::RECENT_NOT_SAVED,
                format!("the recent files list cannot be saved: {e}"),
                None,
                None,
            );
        }
    }

    /// Whether a file is there (a recent one, a save path typed into the path prompt).
    pub(crate) fn exists(&self, path: &str) -> bool {
        self.files.settings.as_ref().is_some_and(|s| s.exists(path))
    }

    /// Whether `path` is a folder that is there.
    pub(crate) fn is_dir(&self, path: &str) -> bool {
        self.files.settings.as_ref().is_some_and(|s| s.is_dir(path))
    }

    /// Why the dialog buttons are disabled, if they are.
    pub(crate) fn dialog_ready(&self) -> Result<(), &'static str> {
        if self.files.dialog.is_some() {
            Ok(())
        } else {
            Err("No file dialog here: drop the file onto the window")
        }
    }

    /// An error of the action under way, with one of the shell's codes.
    fn file_error(&mut self, code: &str, text: String) {
        self.msgs.push(Severity::Error, code, text, None, None);
    }

    /// Asks the dialog for a path for `for_`; a cancel is `None`, a failure is an error of the
    /// action under way and opens the path prompt (M2l.14), whose answer goes to
    /// [`Shell::picked`].
    pub(crate) fn pick(&mut self, for_: PathFor, request: DialogRequest) -> Option<String> {
        let save = for_.save();
        let Some(d) = self.files.dialog.as_mut() else {
            self.file_error(
                code::NO_FILE_DIALOG,
                "no file dialog is available: drop the file onto the window".into(),
            );
            return None;
        };
        let picked = if save {
            d.save(&request)
        } else {
            d.open(&request)
        };
        match picked {
            Picked::Path(p) if Path::new(&p).is_absolute() => Some(p),
            Picked::Path(p) => {
                self.file_error(
                    code::FILE_DIALOG_FAILED,
                    format!(
                        "{p}: the file dialog returned a relative path; nothing was opened or saved"
                    ),
                );
                None
            }
            Picked::Cancelled => None,
            Picked::Failed(e) => {
                self.file_error(
                    code::FILE_DIALOG_FAILED,
                    format!("the file dialog failed: {e}; type the path instead"),
                );
                self.files.path_prompt = Some(PathPrompt::new(for_, &request));
                None
            }
        }
    }

    /// The directory a dialog for `kind` starts in when the preferences set no folder: that of
    /// the open job, else of the newest recent file of the kind.
    pub(crate) fn start_dir(&self, kind: FileKind) -> Option<String> {
        let job = self.ws.job.as_ref().and_then(|j| j.path.as_deref());
        let recent = self.files.recent.newest(kind).map(|e| e.path.as_str());
        match kind {
            FileKind::Job => job.or(recent),
            FileKind::Part => recent.or(job),
        }
        .and_then(directory)
    }

    /// Where *Save as…* and *Export G-code…* start: beside the job's file, else in the jobs
    /// folder of the preferences (M2c.4), else beside the newest recent job.
    pub(crate) fn save_dir(&self) -> Option<String> {
        self.ws
            .job
            .as_ref()
            .and_then(|j| j.path.as_deref())
            .and_then(directory)
            .or_else(|| self.pref_folder(FileKind::Job))
            .or_else(|| self.start_dir(FileKind::Job))
    }

    /// *Open…*: the dialog picks a job file, `job.open` opens it.
    pub(crate) fn open_dialog(&mut self) {
        self.begin(Scope::Job);
        let request = DialogRequest {
            title: "Open a job",
            filters: JOB_FILTERS,
            // The jobs folder of the preferences (M2c.4), else beside the last job.
            directory: self
                .pref_folder(FileKind::Job)
                .or_else(|| self.start_dir(FileKind::Job)),
            file_name: None,
        };
        if let Some(path) = self.pick(PathFor::Open, request) {
            self.picked(PathFor::Open, path);
        }
    }

    /// *Import part…* (and the start screen's *Import a part…*): the dialog picks a part, which
    /// is imported into the open job, or into a new one.
    pub(crate) fn import_dialog(&mut self) {
        self.begin(Scope::Import);
        let request = DialogRequest {
            title: "Import a part",
            filters: PART_FILTERS,
            // The parts folder of the preferences (M2c.4), else beside the last part.
            directory: self
                .pref_folder(FileKind::Part)
                .or_else(|| self.start_dir(FileKind::Part)),
            file_name: None,
        };
        if let Some(path) = self.pick(PathFor::Import, request) {
            self.picked(PathFor::Import, path);
        }
    }

    /// *Save as…*: the dialog picks where, `job.save` writes it there. A name without an
    /// extension gets `.pcjob.json`; another extension than `.json` is refused.
    pub(crate) fn save_as_dialog(&mut self) {
        let Some(j) = &self.ws.job else {
            return;
        };
        let name = j.job["meta"]["name"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("job");
        let file_name = match &j.path {
            Some(p) => file_name(p).to_owned(),
            None => format!("{name}.pcjob.json"),
        };
        self.begin(Scope::Job);
        let request = DialogRequest {
            title: "Save the job as",
            filters: JOB_FILTERS,
            directory: self.save_dir(),
            file_name: Some(file_name),
        };
        if let Some(path) = self.pick(PathFor::SaveAs, request) {
            self.picked(PathFor::SaveAs, path);
        }
    }

    /// Goes on with the absolute `path` picked in a dialog, or typed into the path prompt, for
    /// `for_`, within the action under way.
    pub(crate) fn picked(&mut self, for_: PathFor, path: String) {
        let mut path = save_path(for_, &path);
        match for_ {
            PathFor::Open => self.open_file(&path, FileKind::Job),
            PathFor::Import => self.open_file(&path, FileKind::Part),
            PathFor::SaveAs => {
                match extension(&path).as_str() {
                    "json" => {}
                    other => {
                        self.file_error(
                            code::JOB_FILE_EXTENSION,
                            format!(
                                "{path}: a job file ends in .json, not .{other}; nothing was saved"
                            ),
                        );
                        return;
                    }
                }
                self.save_job_to(&path);
            }
            PathFor::Export => {
                self.panel.export_path = std::mem::take(&mut path);
                self.export();
            }
            PathFor::LibraryImport => self.import_library_from(&path),
            PathFor::LibraryExport => self.export_library_to(&path),
            PathFor::Replace => {
                if let Some(id) = self.ws.replacing.take() {
                    self.replace_file(&id, &path);
                }
            }
        }
    }

    /// `job.save` to `path` (Save as, typed or picked); the file becomes a recent one.
    pub(crate) fn save_job_to(&mut self, path: &str) {
        self.begin(Scope::Job);
        if self.edit("job.save", json!({ "path": path })).is_some() {
            self.remember(path, FileKind::Job);
        }
    }

    /// `job.save` to the job's own file.
    pub(crate) fn save_job(&mut self) {
        self.begin(Scope::Job);
        if self.edit("job.save", json!({})).is_some()
            && let Some(p) = self.ws.job.as_ref().and_then(|j| j.path.clone())
        {
            self.remember(&p, FileKind::Job);
        }
    }

    /// *Export G-code…*: the dialog picks the output file, then *Export G-code* writes it. A
    /// name without an extension gets `.nc`. A locked program is refused before the dialog
    /// opens; one out of date asks to recalculate first (D61), and the dialog opens once the
    /// recalculated program passed ([`crate::export`]).
    pub(crate) fn export_dialog(&mut self) {
        let setup = self.setup.clone().unwrap_or_default();
        self.begin(Scope::Export(setup.clone()));
        if !self.export_allowed() {
            return;
        }
        if let Some(crate::status_bar::ExportBlock::OutOfDate(why)) = self.export_block() {
            self.ask_recalculate(setup, why, crate::export::Via::Dialog);
            return;
        }
        self.export_dialog_now();
    }

    /// The file name the export's save dialog suggests: the job's name, and the active setup's
    /// only once there are two (M2c.10): "bracket.nc", "bracket-flip.nc". `None` without a job.
    pub fn export_file_name(&self) -> Option<String> {
        let j = self.ws.job.as_ref()?;
        let name = j.job["meta"]["name"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("job");
        Some(match self.setup.as_deref() {
            Some(setup) if !self.quiet_setup() => format!("{name}-{setup}.nc"),
            _ => format!("{name}.nc"),
        })
    }

    /// The save dialog for the export, then the export to the path it picked.
    pub(crate) fn export_dialog_now(&mut self) {
        let request = DialogRequest {
            title: "Export G-code to",
            filters: GCODE_FILTERS,
            directory: self.save_dir(),
            file_name: self.export_file_name(),
        };
        if let Some(path) = self.pick(PathFor::Export, request) {
            self.picked(PathFor::Export, path);
        }
    }

    /// Opens a job file or imports a part, as `expected`: from a dialog (what it was asked
    /// for) or a recent file. A file of the other kind, or of none, is an error and runs
    /// nothing.
    pub(crate) fn open_file(&mut self, path: &str, expected: FileKind) {
        self.begin(scope_of(expected));
        match (kind_of(path), expected) {
            (None, _) => self.file_error(code::UNKNOWN_FILE_TYPE, not_read(path)),
            (Some(FileKind::Part), FileKind::Job) => self.file_error(
                code::WRONG_FILE_TYPE,
                format!(
                    "{path} is a part, not a job file (.json): import it with Import part… or \
                     drop it on the window"
                ),
            ),
            (Some(FileKind::Job), FileKind::Part) => self.file_error(
                code::WRONG_FILE_TYPE,
                format!(
                    "{path} is a job file, not a part: open it with Open… or drop it on the \
                     window"
                ),
            ),
            (Some(FileKind::Job), FileKind::Job) => {
                // Unsaved edits: the prompt first (M2b.14).
                if !self.ask_first(crate::basics::Replace::Open(path.to_owned())) {
                    self.open_job_file_in(path);
                }
            }
            (Some(FileKind::Part), FileKind::Part) => self.import_into_job_in(path),
        }
    }

    /// `job.open` of a job file (an example, the prompt's answer); it becomes a recent file.
    pub(crate) fn open_job_file(&mut self, path: &str) {
        if self.ask_first(crate::basics::Replace::Open(path.to_owned())) {
            return;
        }
        self.begin(Scope::Job);
        self.open_job_file_in(path);
    }

    /// [`Shell::open_job_file`] within the action under way; false when it did not open.
    fn open_job_file_in(&mut self, path: &str) -> bool {
        let p = json!({ "path": path, "discard": self.ws.discard });
        let opened = self.open_job_in("job.open", p);
        if opened {
            self.remember(path, FileKind::Job);
        }
        opened
    }

    /// Imports a part into the open job, within the action under way (an import from the
    /// dialog or the recent files, a drop); without one, a new job for the first machine of the
    /// library, named after the file, is started once the file was read, so a file that cannot
    /// be read leaves no empty new job behind (finding M8 of the UI review, M2b.11). One import
    /// action, the new job included. `part.import` runs off the UI thread ([`crate::busy`]).
    fn import_into_job_in(&mut self, path: &str) {
        self.import_parts(vec![path.to_owned()], Vec::new());
    }

    /// Imports `parts` one after another as [`Shell::import_into_job_in`] imports one, then
    /// says the `problems` of the action (a drop's files it does not use).
    pub(crate) fn import_parts(
        &mut self,
        parts: Vec<String>,
        problems: Vec<(&'static str, String)>,
    ) {
        let next = self.import_next(Import {
            queue: parts.into(),
            path: String::new(),
            problems,
            discard: self.ws.discard,
        });
        self.drive(next);
    }

    /// The next part's `part.import`, or the end of the import with its problems said.
    fn import_next(&mut self, mut im: Import) -> Next {
        while let Some(path) = im.queue.pop_front() {
            if self.ws.job.is_none() && self.ws.new_machine.is_empty() {
                self.file_error(
                    code::NO_MACHINE,
                    format!(
                        "{path}: no job is open and the machine library is empty, so no new \
                         job can be started for it"
                    ),
                );
                continue;
            }
            let doing = format!("Importing part {}", file_name(&path));
            let params = json!({ "path": path });
            im.path = path;
            return Next::Run(Run {
                id: "part.import".to_owned(),
                params,
                doing,
                then: Task::Import(Box::new(im)),
            });
        }
        for (code, text) in std::mem::take(&mut im.problems) {
            self.file_error(code, text);
        }
        Next::Done
    }

    /// Applies a part's `part.import` (as `act` would: its notes or its error in the Messages
    /// tab): `job.new` when no job is open, then `job.edit` adds the part; then the next part.
    pub(crate) fn import_resume(
        &mut self,
        im: Import,
        result: Result<Value, CommandError>,
    ) -> Next {
        let read = match result {
            Ok(v) => {
                self.msgs.diagnostics(&v, "part.import");
                Some(v)
            }
            Err(e) => {
                self.msgs.error(&e, "part.import");
                None
            }
        };
        if let Some(read) = read {
            let path = im.path.clone();
            let opened = self.ws.job.is_some() || {
                let mut p = json!({
                    "machine": self.ws.new_machine,
                    "name": stem(&path),
                    "discard": im.discard,
                });
                // The Preferences' default tool libraries (M2i.9).
                let libraries = self.new_job_libraries();
                if !libraries.is_empty() {
                    p["libraries"] = json!(libraries);
                }
                self.open_job_in("job.new", p)
            };
            if opened && self.add_part(&path, &read) {
                self.remember(&path, FileKind::Part);
            }
        }
        self.import_next(im)
    }

    /// A cancelled import: the part being read and those after it are not imported, and the
    /// job is as it was before that part (a part imported earlier in the same drop stays).
    pub(crate) fn import_cancelled(&mut self, mut im: Import) {
        let mut text = format!(
            "Import of {} cancelled; the job is as it was",
            file_name(&im.path)
        );
        let rest: Vec<&str> = im.queue.iter().map(|p| file_name(p)).collect();
        if !rest.is_empty() {
            text.push_str(&format!("; not imported either: {}", rest.join(", ")));
        }
        self.cancel_note(text);
        for (code, text) in std::mem::take(&mut im.problems) {
            self.file_error(code, text);
        }
    }

    /// Files named on the app's command line (an installer's file type starts the app with a
    /// job file): opened on the first frame as files dropped onto the window are, so a job file
    /// opens and parts are imported, and a path that cannot be used (`Err`, with why) is said.
    /// The paths are absolute; the caller makes a relative one so.
    pub fn with_files_to_open(mut self, paths: Vec<Result<String, String>>) -> Self {
        self.dropped.extend(paths);
        self
    }

    /// Files dropped onto the window this frame: a job file opens the job, parts are imported
    /// into it (or into a new job, as [`Shell::import_into_job_in`]). At most one job file opens
    /// at a time; every file that is not used is said, with why.
    pub(crate) fn drop_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        // Files dropped while a long command ran are opened once it is done (M2e.8), and the
        // command line's once the recovery prompt is answered (M2i.10).
        let hold = self.busy() || self.recovery_offer().is_some();
        if !hold && !self.dropped.is_empty() {
            let waited = std::mem::take(&mut self.dropped);
            self.open_dropped(waited);
            self.repaint = true;
        }
        if dropped.is_empty() {
            return;
        }
        let paths: Vec<Result<String, String>> = dropped
            .iter()
            .map(|f| {
                let p = f.path();
                match p.to_str() {
                    Some(s) if p.is_absolute() => Ok(s.to_owned()),
                    Some(s) => Err(format!(
                        "{s}: the dropped file came without its absolute path; open it with \
                         Open… or Import part…"
                    )),
                    None => Err(format!(
                        "{}: the path is not valid text; rename the file or its directory",
                        p.display()
                    )),
                }
            })
            .collect();
        if hold {
            // At most one drop's worth waits; more is left out, never dropped unsaid.
            let room = MAX_DROPPED.saturating_sub(self.dropped.len());
            let left_out = paths.len().saturating_sub(room);
            self.dropped.extend(paths.into_iter().take(room));
            if left_out > 0 {
                self.msgs.push(
                    pathcraft_engine::Severity::Warning,
                    code::DROP_LEFT_OUT,
                    format!(
                        "{left_out} dropped files were left out: at most {MAX_DROPPED} wait \
                         while a command runs"
                    ),
                    None,
                    None,
                );
            }
            self.repaint = true;
            return;
        }
        self.open_dropped(paths);
        self.repaint = true;
    }

    /// The work of [`Shell::drop_files`] on the dropped paths (or why one has none): one
    /// action of [`Scope::Drop`], so every message of what it opened and imported stays, in
    /// order, followed by the files it did not use.
    pub(crate) fn open_dropped(&mut self, paths: Vec<Result<String, String>>) {
        // A job file among them would replace unsaved edits: the whole drop waits on the
        // prompt (M2b.14).
        let opens_job = paths.iter().any(|p| {
            p.as_deref()
                .is_ok_and(|p| kind_of(p) == Some(FileKind::Job))
        });
        if opens_job && self.ask_first(crate::basics::Replace::Drop(paths.clone())) {
            return;
        }
        self.begin(Scope::Drop);
        let mut problems: Vec<(&'static str, String)> = Vec::new();
        let mut job: Option<String> = None;
        let mut parts: Vec<String> = Vec::new();
        let total = paths.len();
        if total > MAX_DROPPED {
            problems.push((
                code::DROP_LEFT_OUT,
                format!(
                    "{} of the {total} dropped files were left out: one drop takes at most \
                     {MAX_DROPPED}",
                    total - MAX_DROPPED
                ),
            ));
        }
        for p in paths.into_iter().take(MAX_DROPPED) {
            match p {
                Err(e) => problems.push((code::DROPPED_PATH_UNUSABLE, e)),
                Ok(p) => match kind_of(&p) {
                    Some(FileKind::Job) if job.is_none() => job = Some(p),
                    Some(FileKind::Job) => problems.push((
                        code::DROP_LEFT_OUT,
                        format!("{p}: only one job opens at a time; it was not opened"),
                    )),
                    Some(FileKind::Part) => parts.push(p),
                    None => problems.push((code::UNKNOWN_FILE_TYPE, not_read(&p))),
                },
            }
        }
        let job_failed = match &job {
            Some(j) => !self.open_job_file_in(j),
            None => false,
        };
        if job_failed && !parts.is_empty() {
            // Into whichever job happens to be open instead would surprise.
            problems.push((
                code::DROP_LEFT_OUT,
                format!(
                    "{}: not imported, because the job dropped with them did not open",
                    parts.join(", ")
                ),
            ));
            parts.clear();
        }
        // The parts are read off the UI thread, one after another; the problems are said
        // after them (M2e.9).
        self.import_parts(parts, problems);
    }

    /// While files are dragged over the window: what dropping them does.
    pub(crate) fn drop_hint(&self, ctx: &egui::Context) {
        let hovered = ctx.input(|i| i.raw.hovered_files.len());
        if hovered == 0 {
            return;
        }
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("drop_hint"),
        ));
        painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(170));
        let text = if self.ws.job.is_some() {
            "Drop to open a job file (.json) or import STL, 3MF, STEP, DXF or SVG parts into this job"
        } else {
            "Drop to open a job file (.json) or start a new job from STL, 3MF, STEP, DXF or SVG parts"
        };
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(theme::size::HEADING),
            theme::color::HEADING,
        );
    }

    /// The rows of the recent files: a click opens or imports it; a file that is gone is
    /// shown as missing and cannot be clicked.
    fn recent_rows(&mut self, ui: &mut Ui, in_menu: bool) {
        let entries = self.files.recent.entries().to_vec();
        let mut chosen = None;
        for e in &entries {
            let label = recent_label(e);
            let there = self.exists(&e.path);
            let icon = match e.kind {
                FileKind::Job => Icon::Open,
                FileKind::Part => Icon::Part,
            };
            ui.horizontal(|ui| {
                let r = ui.add_enabled(there, ActionButton::new(&label).icon(icon).small());
                let r = if there {
                    r.on_hover_text(match e.kind {
                        FileKind::Job => "Runs job.open",
                        FileKind::Part if self.ws.job.is_some() => {
                            "Runs part.import, then job.edit (into the open job)"
                        }
                        FileKind::Part => {
                            "Runs part.import, job.new, then job.edit (a new job for it)"
                        }
                    })
                } else {
                    r.on_disabled_hover_text("The file is not there any more")
                };
                if r.clicked() {
                    chosen = Some(e.clone());
                }
                if !there {
                    theme::status(ui, theme::Severity::Warning, "missing");
                }
            });
        }
        if let Some(e) = chosen {
            if in_menu {
                ui.close();
            }
            self.open_file(&e.path, e.kind);
        }
    }

    /// The Job tab's *Open recent* menu, its tooltip that of the other ribbon buttons
    /// ([`crate::ribbon::hover_ui`]).
    pub(crate) fn recent_menu(&mut self, ui: &mut Ui) {
        let none = self.files.recent.entries().is_empty();
        ui.add_enabled_ui(!none, |ui| {
            let r = ui
                .menu_button("Open recent", |ui| self.recent_rows(ui, true))
                .response;
            if none {
                r.on_disabled_hover_ui(|ui| {
                    crate::ribbon::hover_ui(ui, "Open recent", Some("No recent files yet"));
                });
            } else {
                r.on_hover_ui(|ui| crate::ribbon::hover_ui(ui, "Open recent", None));
            }
        });
    }

    /// The start screen, in the 3D view's place while no job is open: New, Open, Import, the
    /// recent files and the examples.
    pub(crate) fn start_screen(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical()
            .id_salt("start_screen")
            .show(ui, |ui| {
                ui.set_max_width(560.0f32.min(ui.available_width()));
                ui.add_space(theme::space::L);
                theme::heading(ui, "Start");
                theme::hint(
                    ui,
                    "Start a job, open one, or drop job and part files onto the window (on X11, \
                     Windows and macOS; the Wayland backend does not pass drops on yet).",
                );
                ui.add_space(theme::space::S);
                theme::group_with(ui, Some(Icon::NewJob), "New", |ui| {
                    let machine = if self.ws.new_machine.is_empty() {
                        Err("The machine library is empty")
                    } else {
                        Ok(())
                    };
                    let dialog = self.dialog_ready();
                    ui.horizontal_wrapped(|ui| {
                        if start_button(ui, "Start a new job", Icon::NewJob, machine) {
                            self.new_job();
                        }
                        if start_button(ui, "Open a job…", Icon::Open, dialog) {
                            self.open_dialog();
                        }
                        if start_button(ui, "Import a part…", Icon::Import, dialog.and(machine)) {
                            self.import_dialog();
                        }
                    });
                    let m = if self.ws.new_machine.is_empty() {
                        "no machine".to_owned()
                    } else {
                        self.ws.new_machine.clone()
                    };
                    theme::hint(
                        ui,
                        format!(
                            "A new job is for the first machine of the library ({m}), changed \
                             on the job tree's Machine node; an imported part starts a job \
                             named after its file."
                        ),
                    );
                });
                theme::group_with(ui, Some(Icon::Open), "Recent files", |ui| {
                    if self.files.settings.is_none() {
                        theme::hint(ui, "Recent files are not kept here (no settings store).");
                    } else if self.files.recent.entries().is_empty() {
                        theme::hint(ui, "Nothing opened yet.");
                    } else {
                        self.recent_rows(ui, false);
                        if ui
                            .add(ActionButton::new("Clear recent files").small())
                            .clicked()
                        {
                            self.begin(Scope::Job);
                            self.files.recent.clear();
                            self.store_recent();
                        }
                    }
                });
                theme::group_with(ui, Some(Icon::Part), "Examples", |ui| {
                    if self.files.examples.is_empty() {
                        let note = self
                            .files
                            .examples_note
                            .clone()
                            .unwrap_or_else(|| "No examples here.".to_owned());
                        theme::hint(ui, note);
                    } else {
                        theme::hint(
                            ui,
                            "The corpus jobs, with parts generated in code. Save as… keeps your \
                             changes outside the examples.",
                        );
                    }
                    let mut chosen = None;
                    let mut group: Option<&str> = None;
                    for ex in &self.files.examples {
                        if !ex.group.is_empty() && group != Some(ex.group.as_str()) {
                            ui.add_space(theme::space::S);
                            theme::title(ui, &ex.group);
                        }
                        group = Some(ex.group.as_str());
                        let label = format!("{EXAMPLE}{}", ex.name);
                        let mut r = ui.add(ActionButton::new(&label).icon(Icon::Open).small());
                        if !ex.notes.is_empty() {
                            r = r.on_hover_text(format!("{} (runs job.open)", ex.notes));
                        }
                        if r.clicked() {
                            chosen = Some(ex.job.clone());
                        }
                        let summary = notes_summary(&ex.notes);
                        if !summary.is_empty() {
                            theme::hint(ui, summary);
                        }
                        for font in &ex.missing_fonts {
                            theme::status(ui, theme::Severity::Warning, font_needed(font));
                        }
                    }
                    if let Some(job) = chosen {
                        self.open_job_file(&job);
                    }
                });
            });
    }
}

/// The path a save for `for_` writes: `path` with the extension a bare name gets (`.pcjob.json`
/// for a job, `.nc` for G-code, `.json` for a tool library); other paths as they are.
pub(crate) fn save_path(for_: PathFor, path: &str) -> String {
    let add = match for_ {
        PathFor::SaveAs => ".pcjob.json",
        PathFor::Export => ".nc",
        PathFor::LibraryExport => ".json",
        PathFor::Open | PathFor::Import | PathFor::LibraryImport | PathFor::Replace => "",
    };
    if extension(path).is_empty() {
        format!("{path}{add}")
    } else {
        path.to_owned()
    }
}

/// What the start screen says of an example whose font is not there (D153).
pub fn font_needed(font: &str) -> String {
    format!(
        "Needs the single-line font {font}, which is not part of PathCraft: set \
         PATHCRAFT_FONTS_DIR to a folder holding {font}.svg or {font}.jhf before starting \
         PathCraft."
    )
}

/// A start screen button: disabled with its reason, its commands as the tooltip.
fn start_button(ui: &mut Ui, label: &str, icon: Icon, enabled: Result<(), &str>) -> bool {
    let r = ui.add_enabled(enabled.is_ok(), ActionButton::new(label).icon(icon).large());
    // The ribbon's tooltip: what it does in plain words first, the command last (M2b.19).
    let r = match enabled {
        Ok(()) => r.on_hover_ui(|ui| crate::ribbon::hover_ui(ui, label, None)),
        Err(why) => r.on_disabled_hover_ui(|ui| crate::ribbon::hover_ui(ui, label, Some(why))),
    };
    r.clicked()
}
