//! The user's tool library (M2b.25, D58; architecture §9.1): the tools kept from job to job,
//! in the front end's settings store ([`crate::files::Settings`], the desktop app's
//! configuration directory) as `pathcraft.tools/1` files. The files, their names and the old
//! `tools.json` are `libraries.rs`' (M2i.6); the actions here work on the first library.
//!
//! The library logic lives here, apart from the window and the inspector that show it
//! (`editors::library_ui`): what a library tool becomes in a job ([`entry_for_job`]), what a
//! job tool does to the library when it is saved back ([`with_tool_saved`]), what an
//! operation's feeds do to it ([`with_library_preset`], M2d.9: `editors::library_feeds`), and
//! the shell's actions over them. The file is
//! read and checked by the engine (`tools.load`, which also hands out the demo tools of a fresh
//! installation) and checked again before every store (`tools.check`), so every front end reads
//! it with the one parser; adding a tool to the job is `job.edit`.
//!
//! Library files (M2d.7, the owner's UI review 3): *Import library…* reads a
//! `pathcraft.tools/1` file the dialog picks (`tools.load` with its `path`: the format's caps
//! and checks; a file that is not a library is an error and nothing changes) and merges it
//! into the user's library ([`merged`]): a tool with a new id is added, one the library holds
//! as it is is left alone. When tools of the file have ids of the user's tools but other
//! values, one modal prompt per import asks what to do with all of them (*Keep mine*, *Take
//! theirs*, *Keep both*: the file's copy under a free id such as `flat6-2`; *Cancel* imports
//! nothing); the new tools are added whatever the answer. The merged library is checked and
//! stored as every change is. *Export library…* writes the library shown to the file the
//! dialog picks (`tools.save`, written atomically through the engine's host; a name without
//! an extension gets `.json`).
//!
//! A library tool's T number is optional (`pathcraft.tools/1`, M2d.7) and may repeat: only a
//! job's tools need unique numbers (the job validator's `duplicate_id`). A copy into a job
//! keeps its number where no job tool has it and gets the next one after the job's highest
//! otherwise, as does a tool without one ([`entry_for_job`]). The window shows a library tool's number
//! or "no T number", and sets or clears it (*Apply T number*).
//!
//! Library tools beside the job's (M2d.8, the owner's UI review 3): the library is no node of
//! the job tree, since a library gets long. It is browsed where a tool is chosen (an
//! operation's Tool choice, M2b.18) and managed in the **tool library window**, opened from the
//! Job tab's *Tool library…* ([`OPEN`]) and the new tool editor's *From your tool library…*
//! (M2i.5: not modal; `editors::library_ui`, `tool_library::edit`). A job keeps a copy of each of its tools and the
//! library it came from (D119): how a job tool stands to the libraries is its [`Link`]
//! ([`link_status`]), and what follows from it (the refresh, editing the library tool through
//! the job's, *Detach from library*) is `library_link.rs`.
//!
//! What can go wrong is reported, never a panic: a stored library that is not one (not text,
//! larger than [`MAX_LIBRARY_BYTES`], not JSON, another schema, a bad tool) is a start-up
//! notice in the Messages tab and is not used; the file stays as it is, and a tool saved to
//! the library goes to a file of its own. A store that cannot be written is an error of the
//! action (`library_not_saved`), and the library stays as it was.

use crate::Shell;
use crate::messages::Scope;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;

pub mod edit;
pub mod window;

/// The settings name of the first library of an installation: where the old `tools.json` is
/// copied to, and where the demo tools are stored with their first change (`libraries.rs`).
pub const LIBRARY_NAME: &str = "tool-libraries/my-tools.json";

/// The library's schema id.
pub const TOOLS_SCHEMA: &str = "pathcraft.tools/1";

/// The largest library read; a larger file is refused unread (`pathcraft_job`'s limit, which
/// a test keeps equal).
pub const MAX_LIBRARY_BYTES: usize = 1024 * 1024;

/// The library files the import and export dialogs show.
pub const LIBRARY_FILTERS: &[crate::files::Filter] = &[crate::files::Filter {
    name: "PathCraft tool library (.json)",
    extensions: &["json"],
}];

/// The library window's file buttons (M2d.7).
pub const IMPORT: &str = "Import library…";
pub const EXPORT: &str = "Export library…";

/// The answers of the import's prompt when tools of the file clash with the user's.
pub const KEEP_MINE: &str = "Keep mine";
pub const TAKE_THEIRS: &str = "Take theirs";
pub const KEEP_BOTH: &str = "Keep both";

/// The most clashing ids the import's prompt names.
pub const MAX_NAMED: usize = 8;

/// The buttons that open the tool library window (M2d.8): the Job tab's and the new tool
/// editor's.
pub const OPEN: &str = "Tool library…";
pub const FROM_LIBRARY: &str = "From your tool library…";
/// The window's button that closes it (Escape and a click beside it do too).
pub const CLOSE: &str = "Close tool library";
/// The start of the label of a library tool's row in the window: "Library tool flat6.35".
pub const TOOL_ROW: &str = "Library tool ";
/// The start of the label of the title of the tool shown beside the window's list: "Shown in
/// the tool library: flat6.35".
pub const SHOWN: &str = "Shown in the tool library: ";
/// A library tool's job copy made the job's alone (M2i.7).
pub const DETACH: &str = "Detach from library";

/// What an import does with the tools of the file whose ids are the user's but whose values
/// are not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clash {
    /// The user's tools stay; the file's are left out.
    KeepMine,
    /// The file's tools replace the user's, in their places.
    TakeTheirs,
    /// The file's tools are added under free ids (`flat6-2`).
    KeepBoth,
}

/// A library file read and checked, waiting on the prompt because some of its tools clash.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingImport {
    /// The file, as the dialog picked it.
    pub path: String,
    /// Its tools, as `tools.load` handed them out.
    pub tools: Vec<Value>,
}

/// How the tools of a file compare with the library's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sorted {
    /// Ids the library does not have.
    pub new: Vec<String>,
    /// Ids it holds with the same values.
    pub same: Vec<String>,
    /// Ids it holds with other values.
    pub clashing: Vec<String>,
}

/// How the tools `theirs` of a file compare with the library's `mine`, in the file's order.
pub fn sort_import(mine: &[Value], theirs: &[Value]) -> Sorted {
    let mut out = Sorted::default();
    for t in theirs {
        let id = t["id"].as_str().unwrap_or_default().to_owned();
        match mine.iter().find(|m| m["id"] == t["id"]) {
            None => out.new.push(id),
            Some(m) if m == t => out.same.push(id),
            Some(_) => out.clashing.push(id),
        }
    }
    out
}

/// The library `mine` with the file's tools `theirs` merged in: the same tools left alone,
/// clashing ones as `clash` says (kept, replaced in place, or copied under a free id), and
/// new ids and copies added at the end in the file's order.
pub fn merged(mine: &[Value], theirs: &[Value], clash: Clash) -> Vec<Value> {
    let mut out = mine.to_vec();
    let mut taken: BTreeSet<String> = mine
        .iter()
        .chain(theirs)
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect();
    for t in theirs {
        let at = out.iter().position(|m| m["id"] == t["id"]);
        match (at, clash) {
            (None, _) => out.push(t.clone()),
            (Some(i), _) if out.get(i) == Some(t) => {}
            (Some(_), Clash::KeepMine) => {}
            (Some(i), Clash::TakeTheirs) => {
                if let Some(slot) = out.get_mut(i) {
                    *slot = t.clone();
                }
            }
            (Some(_), Clash::KeepBoth) => {
                let id = free_id(t["id"].as_str().unwrap_or("tool"), &taken);
                taken.insert(id.clone());
                let mut copy = t.clone();
                copy["id"] = json!(id);
                out.push(copy);
            }
        }
    }
    out
}

/// `base`, or the first of `<base>-2`, `<base>-3`, … not in `taken`. An id has at most 64
/// characters (job and library formats): the stem is cut to leave room for the suffix.
pub(crate) fn free_id(base: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(base) {
        return base.to_owned();
    }
    let stem: String = base.chars().take(56).collect();
    (2..=taken.len().saturating_add(2))
        .map(|n| format!("{stem}-{n}"))
        .find(|c| !taken.contains(c))
        .unwrap_or(stem)
}

/// The largest T number (the job format's `u32`).
const MAX_NUMBER: u64 = u32::MAX as u64;

/// The T number a tool numbered `own` (a library tool's, if it has one) gets in a job whose
/// tools use `used`: its own when no job tool has it, else the next one after the job's
/// highest (the lowest free one when that is past the largest), as `pathcraft_job::job_number`.
pub fn job_number(own: Option<u64>, used: &BTreeSet<u64>) -> u64 {
    if let Some(n) = own.filter(|n| (1..=MAX_NUMBER).contains(n) && !used.contains(n)) {
        return n;
    }
    match used.last() {
        None => 1,
        Some(n) if *n < MAX_NUMBER => n.saturating_add(1),
        Some(_) => (1..=MAX_NUMBER).find(|n| !used.contains(n)).unwrap_or(1),
    }
}

/// A T number as typed for a library tool: empty for none, else a whole number from 1.
pub fn parse_number(text: &str) -> Result<Option<u64>, &'static str> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    match t.parse::<u64>() {
        Ok(n) if (1..=MAX_NUMBER).contains(&n) => Ok(Some(n)),
        _ => Err("A T number is a whole number from 1; leave it empty for none"),
    }
}

/// What every demo tool and preset says about itself.
pub const DEMO_NOTE: &str = "demo values: check against your tool maker's figures";

/// Where the library shown came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    /// Not loaded yet (before the first frame).
    #[default]
    NotLoaded,
    /// Nothing stored yet: the demo tools of a fresh installation (`tools.load` without a
    /// library). They are stored with the first change.
    Demo,
    /// Read from the settings store.
    Stored,
    /// No stored library could be read: the library starts empty, and the files are left as
    /// they are.
    Unreadable,
}

/// The library as the shell shows it: its tools as `tools.load` and `tools.check` hand them
/// out (`{ id, tool, presets, demo, notes }`).
#[derive(Debug, Clone, Default)]
pub struct ToolLibrary {
    pub tools: Vec<Value>,
    /// The library's laser heads (`{ id, laser, demo, notes }`, M5.10). The library window
    /// does not edit them: they are read, counted in it and written back with every change to
    /// the tools, so a library that holds lasers keeps them; the new laser editor copies one
    /// into a job (M2m.3).
    pub lasers: Vec<Value>,
    pub origin: Origin,
    /// An import waiting on the prompt (M2d.7).
    pub import: Option<PendingImport>,
    /// The libraries as the window shows them ([`Shell::libraries`]): this one, under its
    /// name. Made when the tools change, not every frame.
    pub(crate) views: Vec<window::LibraryView>,
    /// Counts the changes of the tools: what the window worked out from them is kept until it
    /// moves on.
    pub(crate) revision: u64,
    /// The window's tree and the order of its list, kept while the tools, the node, the search
    /// and the sort stay ([`edit::Listing`]).
    pub(crate) listing: Option<edit::Listing>,
    /// How often the listing was worked out (for tests: not every frame).
    pub listings: u64,
    /// The tool library window (M2i.5), while it is open.
    pub window: Option<edit::WindowState>,
    /// The forms of the library tools edited in the window, by [`edit::form_key`]; they stay
    /// while the window is closed.
    pub(crate) forms: std::collections::BTreeMap<String, crate::form::Form>,
    /// The new tool the window shows, in no library until it is applied.
    pub draft: Option<Value>,
    /// The tool waiting on the delete prompt: its library and its id.
    pub delete: Option<(String, String)>,
    /// The prompt before PathCraft closes with unapplied library edits is open.
    pub leaving: bool,
    /// That prompt answered this close.
    pub left: bool,
    /// An operation's feeds waiting on the prompt before they become a library preset (M2d.9).
    pub feeds: Option<PendingFeeds>,
}

/// An operation's feeds as *Save to library* saves them (M2d.9), waiting on the prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingFeeds {
    /// The library the tool is in; `None` for the library the window shows.
    pub library: Option<String>,
    /// The library tool.
    pub tool: String,
    /// The preset: `{ material, rpm, cut, plunge, step_down, step_over }`.
    pub preset: Value,
}

impl ToolLibrary {
    pub fn tool(&self, id: &str) -> Option<&Value> {
        self.tools.iter().find(|t| t["id"] == id)
    }
}

/// Whether a library tool or a preset is demo data.
pub fn is_demo(v: &Value) -> bool {
    v["demo"] == json!(true)
}

/// How a job tool stands to the user's libraries (M2i.7, D119). The job plans from its own
/// copy either way; a tool from a library is refreshed from it when the job is opened and
/// when the library changes (`library_link.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// From `library`, with its library tool's values (the T number is the job's own).
    From { library: String },
    /// From `library`, whose tool has other values: the refresh was undone, or the job would
    /// not be valid with the library tool.
    NotRefreshed { library: String },
    /// From `library`, which is not among this computer's libraries.
    LibraryMissing { library: String },
    /// From `library`, which has no tool `library_id` any more.
    ToolMissing { library: String, library_id: String },
    /// The job's alone.
    NotInLibrary,
}

impl Link {
    /// The words its row in the job tree shows, also its accessibility text there.
    pub fn text(&self) -> String {
        match self {
            Link::From { library } => format!("from {library}"),
            Link::NotRefreshed { .. } => "not refreshed".to_owned(),
            Link::LibraryMissing { library } => format!("library {library} missing"),
            Link::ToolMissing { library, .. } => format!("not in {library} any more"),
            Link::NotInLibrary => "not in a library".to_owned(),
        }
    }

    /// What it means, for the row's tooltip and the tool's inspector.
    pub fn meaning(&self, id: &str) -> String {
        match self {
            Link::From { library } => format!(
                "From your tool library {library}: applying a change here changes the                  library tool, for every job that uses it. The T number is this job's own.                  The job keeps a copy, which it plans from."
            ),
            Link::NotRefreshed { library } => format!(
                "Not refreshed: the tool library {library} has other values for {id} than                  this job's copy (a refresh was undone, or the job would not be valid with                  the library tool; the Messages tab says which). The job plans from its copy."
            ),
            Link::LibraryMissing { library } => format!(
                "The tool library {library} is not on this computer: {id} is edited as this                  job's own copy, and the job plans from it as before."
            ),
            Link::ToolMissing {
                library,
                library_id,
            } => format!(
                "The tool library {library} has no tool {library_id} any more: {id} is                  edited as this job's own copy. Save to library puts it back."
            ),
            Link::NotInLibrary => format!(
                "Not in a library: {id} is this job's alone. Save to library in its                  inspector keeps it for other jobs."
            ),
        }
    }

    /// Whether the tool has a library tool at hand: an edit of it edits the library tool.
    pub fn at_hand(&self) -> bool {
        matches!(self, Link::From { .. } | Link::NotRefreshed { .. })
    }

    pub(crate) fn icon(&self) -> crate::icons::Icon {
        match self {
            Link::From { .. } => crate::icons::Icon::Linked,
            Link::NotRefreshed { .. } => crate::icons::Icon::LinkChanged,
            Link::LibraryMissing { .. } | Link::ToolMissing { .. } | Link::NotInLibrary => {
                crate::icons::Icon::Unlinked
            }
        }
    }

    pub(crate) fn color(&self) -> egui::Color32 {
        match self {
            Link::From { .. } | Link::NotInLibrary => theme::color::HINT,
            Link::NotRefreshed { .. } | Link::LibraryMissing { .. } | Link::ToolMissing { .. } => {
                theme::color::INFO
            }
        }
    }
}

/// The id of the library tool the job tool `entry` is linked to: its `library_id`, or its own
/// id without one.
pub fn library_tool_id(entry: &Value) -> &str {
    entry["library_id"]
        .as_str()
        .or_else(|| entry["id"].as_str())
        .unwrap_or_default()
}

/// The job tool `entry` as a refresh from the library tool `lib` leaves it (`tools.sync`):
/// the library's tool data with the job's T number, and the library's presets; its id and its
/// link stay.
pub fn refreshed_entry(entry: &Value, lib: &Value) -> Value {
    let mut out = entry.clone();
    let mut physical = lib["tool"].clone();
    if let Some(m) = physical.as_object_mut() {
        match entry["tool"]["number"].as_u64() {
            Some(n) => {
                m.insert("number".to_owned(), json!(n));
            }
            None => {
                m.remove("number");
            }
        }
    }
    out["tool"] = physical;
    if let Some(m) = out.as_object_mut() {
        match lib["presets"].as_array().filter(|p| !p.is_empty()) {
            Some(p) => {
                m.insert("presets".to_owned(), Value::Array(p.clone()));
            }
            None => {
                m.remove("presets");
            }
        }
    }
    out
}

/// How the job tool `entry` stands to `libraries` ([`Link`]).
pub fn link_status(libraries: &[crate::libraries::LibraryView], entry: &Value) -> Link {
    let Some(name) = entry["library"].as_str() else {
        return Link::NotInLibrary;
    };
    let library = name.to_owned();
    let Some(lib) = libraries.iter().find(|l| l.name == name) else {
        return Link::LibraryMissing { library };
    };
    let id = library_tool_id(entry);
    match lib.tools.iter().find(|t| t["id"] == id) {
        None => Link::ToolMissing {
            library,
            library_id: id.to_owned(),
        },
        Some(t) if refreshed_entry(entry, t) == *entry => Link::From { library },
        Some(_) => Link::NotRefreshed { library },
    }
}

/// The job tool of `job` that is the copy of the tool `id` of the library `library`.
pub fn job_copy<'a>(job: &'a Value, library: &str, id: &str) -> Option<&'a Value> {
    job["tools"]
        .as_array()?
        .iter()
        .find(|t| t["library"] == library && library_tool_id(t) == id)
}

/// The job tool `new`, as applied in the job, as the library tool `lib` it is linked to takes
/// it (M2i.7): the job's tool data and presets under the library tool's own id, T number (or
/// none), notes and group. A tool the user changed is no demo tool any more, and loses a demo
/// tool's notes.
pub fn library_tool_from(new: &Value, lib: &Value) -> Value {
    let mut physical = new["tool"].clone();
    if let Some(m) = physical.as_object_mut() {
        match lib["tool"]["number"].as_u64() {
            Some(n) => {
                m.insert("number".to_owned(), json!(n));
            }
            None => {
                m.remove("number");
            }
        }
    }
    let mut out = json!({ "id": lib["id"], "tool": physical });
    if let Some(p) = new["presets"].as_array().filter(|p| !p.is_empty()) {
        out["presets"] = Value::Array(p.clone());
    }
    // A demo tool's notes cite the sources of its demo values; the user's tool keeps its own.
    if !is_demo(lib)
        && let Some(n) = lib["notes"].as_str().filter(|n| !n.is_empty())
    {
        out["notes"] = json!(n);
    }
    if let Some(g) = lib.get("group").filter(|g| !g.is_null()) {
        out["group"] = g.clone();
    }
    out
}

/// The tool `tool` of the library `library` as a new entry of `job`'s tool list, linked to it
/// (D119): its id, or the first of `<id>-2`, `<id>-3`, … the job does not use, with the
/// library tool's id as its `library_id` then; its T number where no job tool has it, else
/// the next one after the job's highest, as for a tool without one ([`job_number`]); its
/// presets with their demo marks. The library's notes and the tool's own demo mark stay in
/// the library.
pub fn entry_for_job(job: &Value, library: &str, tool: &Value) -> Value {
    let tools = job["tools"].as_array().map_or(&[][..], Vec::as_slice);
    let ids: BTreeSet<String> = tools
        .iter()
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect();
    let numbers: BTreeSet<u64> = tools
        .iter()
        .filter_map(|t| t["tool"]["number"].as_u64())
        .collect();
    let own = tool["id"].as_str().unwrap_or("tool");
    let id = free_id(own, &ids);
    let mut physical = tool["tool"].clone();
    let number = job_number(physical["number"].as_u64(), &numbers);
    physical["number"] = json!(number);
    let mut entry = json!({ "id": id, "tool": physical });
    // A tool that names no library gives a copy of the job's own.
    if !library.is_empty() {
        entry["library"] = json!(library);
        if id != own {
            entry["library_id"] = json!(own);
        }
    }
    if let Some(p) = tool["presets"].as_array().filter(|p| !p.is_empty()) {
        entry["presets"] = Value::Array(p.clone());
    }
    entry
}

/// A preset's numbers and material, without its demo mark.
fn preset_values(p: &Value) -> Value {
    let mut p = p.clone();
    if let Some(m) = p.as_object_mut() {
        m.remove("demo");
    }
    p
}

/// A job tool `new` as the user applies it over `old`: a preset whose numbers or material
/// changed is the user's now and loses its demo mark; one left as it was keeps it.
pub fn presets_changed_lose_demo(old: &Value, new: &Value) -> Value {
    let mut out = new.clone();
    let olds = old["presets"].as_array().map_or(&[][..], Vec::as_slice);
    // `get_mut`, not indexing, which would add `"presets": null` to a tool without any.
    if let Some(presets) = out.get_mut("presets").and_then(Value::as_array_mut) {
        for (i, p) in presets.iter_mut().enumerate() {
            let same = olds
                .get(i)
                .is_some_and(|o| preset_values(o) == preset_values(p));
            if !same && let Some(m) = p.as_object_mut() {
                m.remove("demo");
            }
        }
    }
    out
}

/// The library tool a job's tool `entry` becomes: its id, tool and presets, the user's (no
/// demo mark of its own), keeping the notes of a library tool of the user's it replaces.
fn from_entry(entry: &Value, replaced: Option<&Value>) -> Value {
    let mut t = json!({ "id": entry["id"], "tool": entry["tool"] });
    if let Some(p) = entry["presets"].as_array().filter(|p| !p.is_empty()) {
        t["presets"] = Value::Array(p.clone());
    }
    if let Some(r) = replaced.filter(|r| !is_demo(r))
        && let Some(n) = r["notes"].as_str().filter(|n| !n.is_empty())
    {
        t["notes"] = json!(n);
    }
    t
}

/// `tools` with the job's tool `entry` saved: in place of the library tool with its id, or
/// added at the end. `None` when the library holds it already as it is.
pub fn with_tool_saved(tools: &[Value], entry: &Value) -> Option<Vec<Value>> {
    let mut out = tools.to_vec();
    match out.iter().position(|t| t["id"] == entry["id"]) {
        Some(i) => {
            let old = out.get(i)?;
            let same = old["tool"] == entry["tool"]
                && old["presets"].as_array().map_or(&[][..], Vec::as_slice)
                    == entry["presets"].as_array().map_or(&[][..], Vec::as_slice);
            if same {
                return None;
            }
            let new = from_entry(entry, Some(old));
            if let Some(slot) = out.get_mut(i) {
                *slot = new;
            }
        }
        None => out.push(from_entry(entry, None)),
    }
    Some(out)
}

/// `tools` with `preset` as the library tool `id`'s preset for its material (*Save to
/// library* of an operation's feeds, M2d.9): in place of the one it has for the material, or
/// added after its others. `None` when the library has no tool `id`, or holds the preset as it
/// is.
pub fn with_library_preset(tools: &[Value], id: &str, preset: &Value) -> Option<Vec<Value>> {
    let mut out = tools.to_vec();
    let t = out.iter_mut().find(|t| t["id"] == id)?;
    let mut list = t["presets"].as_array().cloned().unwrap_or_default();
    match list
        .iter()
        .position(|p| crate::editors::same_material(&p["material"], &preset["material"]))
    {
        Some(i) if list.get(i) == Some(preset) => return None,
        Some(i) => {
            if let Some(slot) = list.get_mut(i) {
                *slot = preset.clone();
            }
        }
        None => list.push(preset.clone()),
    }
    t["presets"] = Value::Array(list);
    Some(out)
}

/// The frame of the library's prompts and window, as the Preferences dialog's.
pub(crate) fn prompt_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::color::PANEL)
        .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
        .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
        .inner_margin(egui::Margin::same(theme::space::L as i8))
}

/// The scope of the library's actions in the Messages tab ("tool library").
pub(crate) fn scope() -> Scope {
    Scope::Edit("tool-library".to_owned())
}

impl Shell {
    /// The tool library as shown.
    pub fn tool_library(&self) -> &ToolLibrary {
        &self.library
    }

    /// Whether the library can be kept: `Err` says why not (no settings store).
    pub(crate) fn library_kept(&self) -> Result<(), &'static str> {
        if self.files.settings.is_some() {
            Ok(())
        } else {
            Err(
                "No settings store here (no configuration directory): the tool library \
                 cannot be kept",
            )
        }
    }

    /// The job tool `id` as the job holds it.
    pub(crate) fn job_tool(&self, id: &str) -> Option<Value> {
        let j = self.ws.job.as_ref()?;
        j.job["tools"]
            .as_array()?
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
    }

    /// The feeds prompt's answer (M2d.9): the operation's values saved as the library tool's
    /// preset for their material (`true`), or nothing. The job does not change.
    pub(crate) fn answer_feeds(&mut self, save: bool) {
        let Some(pending) = self.library.feeds.take() else {
            return;
        };
        self.repaint = true;
        if !save {
            return;
        }
        self.begin(scope());
        let id = &pending.tool;
        let what = crate::editors::material_text(&pending.preset["material"]);
        // The tool's own library (M2i.8); a preset that names none goes to the one the window
        // shows. A named library that is gone gets nothing written anywhere else.
        let (library, tools) = match &pending.library {
            Some(name) => match self.library(name) {
                Some(l) => (Some(name.clone()), l.tools.clone()),
                None => {
                    self.msgs.push(
                        Severity::Error,
                        code::LIBRARY_NOT_SAVED,
                        format!(
                            "the feeds were not saved: the tool library {name} is not there \
                             any more"
                        ),
                        None,
                        None,
                    );
                    return;
                }
            },
            None => (None, self.library.tools.clone()),
        };
        match with_library_preset(&tools, id, &pending.preset) {
            None => self.nothing_to_save(format!(
                "the library holds tool {id}'s preset for {what} as it is"
            )),
            Some(tools) => {
                let done = match &library {
                    Some(name) => format!(
                        "the feeds saved as tool {id}'s preset for {what} in the library {name}"
                    ),
                    None => format!("the feeds saved as library tool {id}'s preset for {what}"),
                };
                match library {
                    Some(name) => self.store_library_tools(&name, tools, done),
                    None => self.store_library(tools, done),
                };
            }
        }
    }

    /// Whether the tool library window is open (M2d.8).
    pub fn library_window_open(&self) -> bool {
        self.library.window.is_some()
    }

    /// The library tool the window shows beside its list.
    pub fn library_window_tool(&self) -> Option<&str> {
        self.library.window.as_ref()?.shown.as_deref()
    }

    /// *Tool library…* (the Job tab, the Tools node, the new tool editor): the window, at the
    /// first library, showing its first tool.
    pub(crate) fn open_library_window(&mut self) {
        if self.library.window.is_none() {
            // The library shown so far, else the first.
            let first = self
                .library(&self.first_library_name())
                .or_else(|| self.libraries().first());
            let shown = first
                .and_then(|l| l.tools.first())
                .and_then(|t| t["id"].as_str())
                .map(str::to_owned);
            let name = first.map(|l| l.name.clone()).unwrap_or_default();
            self.library.window = Some(edit::WindowState {
                node: window::Node::library(&name),
                shown,
                ..edit::WindowState::default()
            });
        }
        self.repaint = true;
    }

    /// A library's row of the job tree, clicked (M2i.8): the window, at that library's node,
    /// with its first tool shown. A library that is not on this computer has no window to
    /// open: a message says so, and nothing else changes.
    pub(crate) fn open_library_at(&mut self, library: &str) {
        let Some(first) = self.library(library).map(|l| {
            l.tools
                .first()
                .and_then(|t| t["id"].as_str())
                .map(str::to_owned)
        }) else {
            self.begin(scope());
            self.msgs.push(
                Severity::Info,
                code::NOTHING_CHANGED,
                format!(
                    "The tool library {library} is not on this computer, so there is nothing \
                     to open: the job plans from its own copies of the tools from it. Put the \
                     library's file into the tool-libraries folder to use it here"
                ),
                None,
                None,
            );
            return;
        };
        self.open_library_window();
        if let Some(w) = self.library.window.as_mut() {
            w.node = window::Node::library(library);
            w.shown = first;
        }
        self.show_library(library);
    }

    /// *Close tool library* or the window's own close button. Edits that are not applied stay
    /// with their tools, and the Messages tab says so.
    pub(crate) fn close_library_window(&mut self) {
        if self.library.window.take().is_none() {
            return;
        }
        self.repaint = true;
        self.prune_library_forms(None);
        let edits = self.library_unapplied();
        if !edits.is_empty() {
            let names: Vec<&str> = edits
                .iter()
                .take(MAX_NAMED)
                .map(|(_, id)| {
                    if id == edit::NEW_TOOL {
                        "a new tool"
                    } else {
                        id.as_str()
                    }
                })
                .collect();
            self.msgs.push(
                Severity::Info,
                code::NOTHING_CHANGED,
                format!(
                    "Edits of library tools are not applied yet ({}{}): they are kept until you \
                     apply or reset them in the tool library, and PathCraft asks before it \
                     closes",
                    names.join(", "),
                    match edits.len().saturating_sub(names.len()) {
                        0 => String::new(),
                        more => format!(" and {more} more"),
                    }
                ),
                None,
                None,
            );
        }
    }

    /// How the job tool `id` stands to the libraries ([`Link`]); `None` without such a tool.
    pub fn tool_link(&self, id: &str) -> Option<Link> {
        self.job_tool(id).map(|t| link_status(&self.libraries, &t))
    }

    /// *Import library…*: the dialog picks a library file, which is merged into the library
    /// ([`Shell::import_library_from`]).
    pub(crate) fn import_library_dialog(&mut self) {
        self.begin(scope());
        if let Err(why) = self.library_kept() {
            self.msgs
                .push(Severity::Error, code::LIBRARY_NOT_SAVED, why, None, None);
            return;
        }
        let request = crate::files::DialogRequest {
            title: "Import a tool library",
            filters: LIBRARY_FILTERS,
            directory: self.save_dir(),
            file_name: None,
        };
        if let Some(path) = self.pick(crate::path_prompt::PathFor::LibraryImport, request) {
            self.picked(crate::path_prompt::PathFor::LibraryImport, path);
        }
    }

    /// Reads the library file `path` (`tools.load`) and merges it into the library: at once
    /// when none of its tools clash with the user's, else after the prompt's answer. A file
    /// that is not a library is an error, and nothing changes.
    pub(crate) fn import_library_from(&mut self, path: &str) {
        self.begin(scope());
        let Some(v) = self.act("tools.load", json!({ "path": path })) else {
            return;
        };
        let theirs = v["value"]["library"]["tools"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        // An import takes cutting tools; the file's lasers are left out, and said to be.
        let lasers = v["value"]["library"]["lasers"]
            .as_array()
            .map_or(0, Vec::len);
        if lasers > 0 {
            self.msgs.push(
                Severity::Warning,
                code::LASERS_NOT_IMPORTED,
                format!(
                    "{} holds {lasers} laser head{}, which the import leaves out",
                    crate::files::file_name(path),
                    if lasers == 1 { "" } else { "s" }
                ),
                None,
                None,
            );
        }
        let sorted = sort_import(&self.library.tools, &theirs);
        if sorted.clashing.is_empty() {
            self.finish_import(path, &theirs, Clash::KeepMine);
        } else {
            self.library.import = Some(PendingImport {
                path: path.to_owned(),
                tools: theirs,
            });
            self.repaint = true;
        }
    }

    /// The prompt's answer: the pending import merged as `clash` says, or nothing (`None`,
    /// *Cancel*).
    pub(crate) fn answer_import(&mut self, clash: Option<Clash>) {
        let Some(pending) = self.library.import.take() else {
            return;
        };
        self.repaint = true;
        if let Some(c) = clash {
            self.begin(scope());
            self.finish_import(&pending.path, &pending.tools, c);
        }
    }

    /// The import's prompt, while an import waits on it: modal, over the whole window. It
    /// names the clashing tools (the first [`MAX_NAMED`]) and asks once for all of them.
    pub(crate) fn import_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.library.import.clone() else {
            return;
        };
        let sorted = sort_import(&self.library.tools, &pending.tools);
        let file = crate::files::file_name(&pending.path).to_owned();
        let mut named: Vec<String> = sorted.clashing.iter().take(MAX_NAMED).cloned().collect();
        if sorted.clashing.len() > MAX_NAMED {
            named.push(format!("and {} more", sorted.clashing.len() - MAX_NAMED));
        }
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("import_library_prompt"))
            .frame(prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, format!("Tools of {file} differ from yours"));
                ui.add_space(theme::space::S);
                ui.label(match sorted.clashing.as_slice() {
                    [one] => {
                        format!("Its tool {one} has the id of one of your tools but other values.")
                    }
                    all => format!(
                        "{} of its tools have the ids of tools in your library but other \
                         values: {}.",
                        all.len(),
                        named.join(", ")
                    ),
                });
                let new = match sorted.new.len() {
                    0 => None,
                    1 => Some("Its 1 new tool is added whatever you choose.".to_owned()),
                    n => Some(format!("Its {n} new tools are added whatever you choose.")),
                };
                if let Some(new) = new {
                    theme::hint(ui, new);
                }
                ui.add_space(theme::space::M);
                ui.horizontal_wrapped(|ui| {
                    for (label, clash, tip) in [
                        (
                            KEEP_MINE,
                            Clash::KeepMine,
                            "Your tools stay as they are; the file's copies are left out",
                        ),
                        (
                            TAKE_THEIRS,
                            Clash::TakeTheirs,
                            "The file's tools replace yours with the same ids",
                        ),
                        (
                            KEEP_BOTH,
                            Clash::KeepBoth,
                            "Yours stay, and the file's are added under free ids (flat6-2)",
                        ),
                    ] {
                        if ui
                            .add(ActionButton::new(label))
                            .on_hover_text(format!("{tip}; runs tools.check, then stores it"))
                            .clicked()
                        {
                            answer = Some(Some(clash));
                        }
                    }
                    if theme::button(ui, crate::basics::CANCEL)
                        .on_hover_text("Imports nothing; nothing runs")
                        .clicked()
                    {
                        answer = Some(None);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(None);
        }
        if let Some(a) = answer {
            self.answer_import(a);
        }
    }

    /// Stores the library with the tools `theirs` of the file `path` merged in as `clash`
    /// says, naming what changed.
    fn finish_import(&mut self, path: &str, theirs: &[Value], clash: Clash) {
        let file = crate::files::file_name(path).to_owned();
        let sorted = sort_import(&self.library.tools, theirs);
        let tools = merged(&self.library.tools, theirs, clash);
        if tools == self.library.tools {
            self.nothing_to_save(format!(
                "your library holds the tools of {file} already ({} the same{})",
                sorted.same.len(),
                if sorted.clashing.is_empty() {
                    String::new()
                } else {
                    format!(", {} of yours kept", sorted.clashing.len())
                }
            ));
            return;
        }
        let mut done = vec![format!("{} new", sorted.new.len())];
        if !sorted.clashing.is_empty() {
            done.push(format!(
                "{} {}",
                sorted.clashing.len(),
                match clash {
                    Clash::KeepMine => "of yours kept",
                    Clash::TakeTheirs => "of yours replaced",
                    Clash::KeepBoth => "added beside yours under new ids",
                }
            ));
        }
        self.store_library(
            tools,
            format!("tool library {file} imported: {}", done.join(", ")),
        );
    }

    /// *Export library…*: the dialog picks the file, `tools.save` writes the library shown
    /// there. A name without an extension gets `.json`.
    pub(crate) fn export_library_dialog(&mut self) {
        self.begin(scope());
        let request = crate::files::DialogRequest {
            title: "Export the tool library to",
            filters: LIBRARY_FILTERS,
            directory: self.save_dir(),
            file_name: Some("tools.json".to_owned()),
        };
        if let Some(path) = self.pick(crate::path_prompt::PathFor::LibraryExport, request) {
            self.picked(crate::path_prompt::PathFor::LibraryExport, path);
        }
    }

    /// `tools.save` of the library shown to `path`.
    pub(crate) fn export_library_to(&mut self, path: &str) {
        self.begin(scope());
        let library = self.first_library_document();
        if let Some(v) = self.act("tools.save", json!({ "library": library, "path": path })) {
            self.msgs.push(
                Severity::Info,
                code::LIBRARY_SAVED,
                format!(
                    "tool library exported to {path} ({} tools)",
                    v["value"]["tools"].as_u64().unwrap_or_default()
                ),
                None,
                None,
            );
        }
    }

    pub(crate) fn nothing_to_save(&mut self, why: String) {
        self.msgs.push(
            Severity::Info,
            code::NOTHING_CHANGED,
            format!("Nothing to save: {why}"),
            None,
            None,
        );
    }

    /// Checks `tools` as the first library's (`tools.check`) and stores it in its file
    /// (`libraries.rs`); the library shown changes only when it is stored.
    fn store_library(&mut self, tools: Vec<Value>, done: String) -> bool {
        self.store_first_library(tools, done)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod files_tests;

#[cfg(test)]
mod window_tests;

#[cfg(test)]
mod link_tests;
