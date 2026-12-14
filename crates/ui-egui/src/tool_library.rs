//! The user's tool library (M2b.25, D58; architecture §9.1): the tools kept from job to job,
//! in the front end's settings store ([`crate::files::Settings`], the desktop app's
//! configuration directory) as `tools.json`, a `pathcraft.tools/1` file.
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
//! Job tab's *Tool library…* ([`OPEN`]) and the new tool editor's *From your tool library…*: modal like the Preferences dialog, its tools listed
//! with the one shown beside them (*Add to job*, *Remove from library*, the T number) under
//! *Import library…* and *Export library…*. A job keeps copies of its tools (D58), so "linked"
//! is a status, not a live link ([`Link`], [`link_status`]): a job tool is **linked** while
//! the library has a tool with its id and the same values, its T number aside; **changed**
//! while the library's tool with its id has other values; or **not in the library**. A changed
//! tool's inspector offers *Update library tool* (its values saved over the library tool's,
//! which keeps its T number and notes, after one prompt since the library is outside the job's
//! undo: [`update_entry`]) and *Reset from library* (the library's values copied into the job
//! tool, which keeps its id and T number: [`reset_entry`], one `job.edit`, undoable).
//!
//! What can go wrong is reported, never a panic: a stored library that is not one (not text,
//! larger than [`MAX_LIBRARY_BYTES`], not JSON, another schema, a bad tool) is a start-up
//! notice in the Messages tab and the library starts empty; the unreadable file stays where it
//! is until a tool is next saved to the library, which first keeps it as
//! [`UNREADABLE_NAME`]. A store that cannot be written is an error of the action
//! (`library_not_saved`), and the library stays as it was.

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

/// The settings name of the library.
pub const LIBRARY_NAME: &str = "tools.json";

/// Where an unreadable library is kept before a new one replaces it.
pub const UNREADABLE_NAME: &str = "tools-unreadable.json";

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
/// A changed job tool's buttons (M2d.8): *Update library tool* asks first, since the library
/// is outside the job's undo; the prompt's *Update the library tool* saves, *Cancel update*
/// saves nothing. *Reset from library* copies the library's values into the job tool.
pub const UPDATE: &str = "Update library tool";
pub const CONFIRM_UPDATE: &str = "Update the library tool";
pub const CANCEL_UPDATE: &str = "Cancel update";
pub const RESET: &str = "Reset from library";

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
fn free_id(base: &str, taken: &BTreeSet<String>) -> String {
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
    /// The stored library could not be read: the library starts empty and the file is kept
    /// as [`UNREADABLE_NAME`] when a tool is next saved.
    Unreadable,
}

/// The library as the shell shows it: its tools as `tools.load` and `tools.check` hand them
/// out (`{ id, tool, presets, demo, notes }`).
#[derive(Debug, Clone, Default)]
pub struct ToolLibrary {
    pub tools: Vec<Value>,
    /// The library's laser heads (`{ id, laser, demo, notes }`, M5.10). Nothing edits them
    /// yet: they are read, counted in the library window and written back with every change
    /// to the tools, so a library that holds lasers keeps them.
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
    /// The job tool whose values wait on the prompt before they replace its library tool's.
    pub update: Option<String>,
    /// An operation's feeds waiting on the prompt before they become a library preset (M2d.9).
    pub feeds: Option<PendingFeeds>,
}

/// An operation's feeds as *Save to library* saves them (M2d.9), waiting on the prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingFeeds {
    /// The library tool.
    pub tool: String,
    /// The preset: `{ material, rpm, cut, plunge, step_down, step_over }`.
    pub preset: Value,
}

impl ToolLibrary {
    pub fn tool(&self, id: &str) -> Option<&Value> {
        self.tools.iter().find(|t| t["id"] == id)
    }

    /// The library file's JSON with `tools` in place of the tools shown, and the lasers it
    /// holds (left out when there are none, as the file format does).
    fn file(&self, tools: &[Value]) -> Value {
        let mut library = json!({ "schema": TOOLS_SCHEMA, "tools": tools });
        if !self.lasers.is_empty() {
            library["lasers"] = json!(self.lasers);
        }
        library
    }

    /// Takes the tools and lasers of a library as `tools.load` and `tools.check` return it.
    fn take(&mut self, library: &Value) {
        let list = |key: &str| library[key].as_array().cloned().unwrap_or_default();
        self.tools = list("tools");
        self.views = vec![window::LibraryView {
            name: edit::MY_TOOLS.to_owned(),
            tools: self.tools.clone(),
        }];
        self.revision = self.revision.wrapping_add(1);
        self.lasers = list("lasers");
    }
}

/// Whether a library tool or a preset is demo data.
pub fn is_demo(v: &Value) -> bool {
    v["demo"] == json!(true)
}

/// How a job's tool stands to the user's library (M2d.8): a status, not a live link, since a
/// job keeps its own copy of every tool (D58).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// The library has a tool with its id and the same values, the T number aside (a library
    /// tool's number is optional and a copy may get another one, M2d.7).
    Linked,
    /// The library has a tool with its id but other values: one of the two was changed since
    /// the copy.
    Changed,
    /// The library has no tool with its id.
    NotInLibrary,
}

impl Link {
    /// The word its row in the job tree shows, also its accessibility text there.
    pub fn text(self) -> &'static str {
        match self {
            Link::Linked => "linked",
            Link::Changed => "changed",
            Link::NotInLibrary => "not in the library",
        }
    }

    /// What it means, for the row's tooltip and the tool's inspector.
    pub fn meaning(self, id: &str) -> String {
        match self {
            Link::Linked => format!(
                "Linked: your tool library has {id} with the same values (the T number \
                 aside). The job keeps its own copy."
            ),
            Link::Changed => format!(
                "Changed: your tool library has {id} with other values. The tool's inspector \
                 updates the library tool from the job's, or resets the job's from the library."
            ),
            Link::NotInLibrary => format!(
                "Not in the library: your tool library has no tool {id}; the tool is this \
                 job's alone. Save to library in its inspector keeps it for other jobs."
            ),
        }
    }

    pub(crate) fn icon(self) -> crate::icons::Icon {
        match self {
            Link::Linked => crate::icons::Icon::Linked,
            Link::Changed => crate::icons::Icon::LinkChanged,
            Link::NotInLibrary => crate::icons::Icon::Unlinked,
        }
    }

    pub(crate) fn color(self) -> egui::Color32 {
        match self {
            Link::Linked | Link::NotInLibrary => theme::color::HINT,
            Link::Changed => theme::color::INFO,
        }
    }
}

/// What a tool's link status compares (M2d.8): its physical data without the T number, and
/// its presets' numbers and materials without their demo marks, in any order.
fn linked_values(t: &Value) -> (Value, Vec<Value>) {
    let mut tool = t["tool"].clone();
    if let Some(m) = tool.as_object_mut() {
        m.remove("number");
    }
    // A preset is one material's: their order says nothing (a preset saved back goes last).
    let mut presets: Vec<Value> = t["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(preset_values)
        .collect();
    presets.sort_by_cached_key(Value::to_string);
    (tool, presets)
}

/// How the job tool `entry` stands to the library's `tools` ([`Link`]).
pub fn link_status(tools: &[Value], entry: &Value) -> Link {
    match tools.iter().find(|t| t["id"] == entry["id"]) {
        None => Link::NotInLibrary,
        Some(t) if linked_values(t) == linked_values(entry) => Link::Linked,
        Some(_) => Link::Changed,
    }
}

/// The job tool `entry` with the values of the library tool `lib` (*Reset from library*,
/// M2d.8): its id and T number stay the job's, its tool data and presets (with their demo
/// marks) are the library's.
pub fn reset_entry(entry: &Value, lib: &Value) -> Value {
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
    let mut out = json!({ "id": entry["id"], "tool": physical });
    if let Some(p) = lib["presets"].as_array().filter(|p| !p.is_empty()) {
        out["presets"] = Value::Array(p.clone());
    }
    out
}

/// The job tool `entry` as *Update library tool* saves it over the library tool `lib`
/// (M2d.8): the job's values with the library tool's own T number (or none), which the
/// library window manages.
pub fn update_entry(entry: &Value, lib: &Value) -> Value {
    let mut out = entry.clone();
    if let Some(m) = out.get_mut("tool").and_then(Value::as_object_mut) {
        match lib["tool"]["number"].as_u64() {
            Some(n) => {
                m.insert("number".to_owned(), json!(n));
            }
            None => {
                m.remove("number");
            }
        }
    }
    out
}

/// The tool `tool` of the library as a new entry of `job`'s tool list: its id, or the first of
/// `<id>-2`, `<id>-3`, … the job does not use; its T number where no job tool has it, else the
/// next one after the job's highest, as for a tool without one ([`job_number`]); its presets
/// with their demo marks. The library's notes and the tool's own demo mark stay in the library.
pub fn entry_for_job(job: &Value, tool: &Value) -> Value {
    let tools = job["tools"].as_array().map_or(&[][..], Vec::as_slice);
    let ids: BTreeSet<String> = tools
        .iter()
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect();
    let numbers: BTreeSet<u64> = tools
        .iter()
        .filter_map(|t| t["tool"]["number"].as_u64())
        .collect();
    let id = free_id(tool["id"].as_str().unwrap_or("tool"), &ids);
    let mut physical = tool["tool"].clone();
    let number = job_number(physical["number"].as_u64(), &numbers);
    physical["number"] = json!(number);
    let mut entry = json!({ "id": id, "tool": physical });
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
fn scope() -> Scope {
    Scope::Edit("tool-library".to_owned())
}

impl Shell {
    /// The tool library as shown.
    pub fn tool_library(&self) -> &ToolLibrary {
        &self.library
    }

    /// Reads the library on the first frame: the stored one (`tools.load` with its text), or,
    /// with none stored yet or no settings store, the demo tools (`tools.load` without one).
    /// A library that cannot be read is a start-up notice and the library starts empty.
    pub(crate) fn load_tool_library(&mut self) {
        // The library is there, empty, whatever the store holds.
        self.library.take(&json!({}));
        let stored = match &self.files.settings {
            None => Ok(None),
            Some(s) => s.load(LIBRARY_NAME),
        };
        let unreadable = |why: String| {
            format!(
                "the tool library ({LIBRARY_NAME}) cannot be read: {why}; the library starts \
                 empty, and the file is kept as {UNREADABLE_NAME} when a tool is next saved to \
                 the library"
            )
        };
        let text = match stored {
            Ok(None) => None,
            Ok(Some(bytes)) if bytes.len() > MAX_LIBRARY_BYTES => {
                self.library.origin = Origin::Unreadable;
                self.notice(unreadable(format!(
                    "it is larger than {MAX_LIBRARY_BYTES} bytes ({} bytes)",
                    bytes.len()
                )));
                return;
            }
            Ok(Some(bytes)) => match String::from_utf8(bytes) {
                Ok(t) => Some(t),
                Err(_) => {
                    self.library.origin = Origin::Unreadable;
                    self.notice(unreadable("it is not text".to_owned()));
                    return;
                }
            },
            Err(e) => {
                self.library.origin = Origin::Unreadable;
                self.notice(unreadable(e));
                return;
            }
        };
        let params = match &text {
            Some(t) => json!({ "text": t, "name": LIBRARY_NAME }),
            None => json!({}),
        };
        match self.call("tools.load", params) {
            Ok(v) => {
                self.library.take(&v["value"]["library"]);
                self.library.origin = if text.is_some() {
                    Origin::Stored
                } else {
                    Origin::Demo
                };
            }
            Err(e) => {
                self.library.origin = Origin::Unreadable;
                let mut why = e.message.clone();
                for d in e.diagnostics.iter().take(5) {
                    let at = d
                        .location
                        .as_ref()
                        .map(crate::workspace::location_text)
                        .unwrap_or_default();
                    why.push_str(&format!("; {}: {} ({at})", d.code, d.message));
                }
                self.notice(unreadable(why));
            }
        }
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

    /// *Add to job*: the library tool `id` copied into the job's tool list (`job.edit`), so
    /// the job stays complete on its own; the copy is selected in the job tree.
    pub(crate) fn add_library_tool(&mut self, id: &str) {
        let (Some(tool), Some(j)) = (self.library.tool(id).cloned(), &self.ws.job) else {
            return;
        };
        let entry = entry_for_job(&j.job, &tool);
        let new_id = entry["id"].as_str().unwrap_or_default().to_owned();
        self.begin(scope());
        let summary = if new_id == id {
            format!("add tool {id} from the tool library")
        } else {
            format!("add tool {id} from the tool library as {new_id}")
        };
        if self
            .edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "add", "path": "/tools/-", "value": entry }],
                    "summary": summary,
                }),
            )
            .is_some()
        {
            self.select(crate::workspace::Selection::Tool(new_id));
        }
    }

    /// The job tool `id` as the job holds it.
    fn job_tool(&self, id: &str) -> Option<Value> {
        let j = self.ws.job.as_ref()?;
        j.job["tools"]
            .as_array()?
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
    }

    /// *Save to library*: the job tool `id`, as applied in the job, saved to the library in
    /// place of the library tool with its id, or added.
    pub(crate) fn save_tool_to_library(&mut self, id: &str) {
        let Some(entry) = self.job_tool(id) else {
            return;
        };
        self.begin(scope());
        match with_tool_saved(&self.library.tools, &entry) {
            None => self.nothing_to_save(format!("the library holds tool {id} as it is")),
            Some(tools) => {
                self.store_library(tools, format!("tool {id} saved to the tool library"));
            }
        }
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
        match with_library_preset(&self.library.tools, id, &pending.preset) {
            None => self.nothing_to_save(format!(
                "the library holds tool {id}'s preset for {what} as it is"
            )),
            Some(tools) => {
                self.store_library(
                    tools,
                    format!("the feeds saved as library tool {id}'s preset for {what}"),
                );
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
            let first = self.libraries().first();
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

    /// How the job tool `id` stands to the library ([`Link`]); `None` without such a tool.
    pub fn tool_link(&self, id: &str) -> Option<Link> {
        self.job_tool(id)
            .map(|t| link_status(&self.library.tools, &t))
    }

    /// *Update library tool*: the prompt asks before the job tool `id`'s values replace its
    /// library tool's.
    pub(crate) fn ask_update_library_tool(&mut self, id: &str) {
        self.library.update = Some(id.to_owned());
        self.repaint = true;
    }

    /// The update prompt's answer: the library tool updated (`true`), or nothing.
    pub(crate) fn answer_update(&mut self, update: bool) {
        let Some(id) = self.library.update.take() else {
            return;
        };
        self.repaint = true;
        if update {
            self.update_library_tool(&id);
        }
    }

    /// The job tool `id`'s values saved over its library tool's, which keeps its own T number
    /// (or none) and notes; outside the job's undo.
    pub(crate) fn update_library_tool(&mut self, id: &str) {
        let (Some(entry), Some(lib)) = (self.job_tool(id), self.library.tool(id).cloned()) else {
            return;
        };
        self.begin(scope());
        match with_tool_saved(&self.library.tools, &update_entry(&entry, &lib)) {
            None => self.nothing_to_save(format!("the library holds tool {id} as it is")),
            Some(tools) => {
                self.store_library(tools, format!("library tool {id} updated from the job"));
            }
        }
    }

    /// *Reset from library*: the job tool `id` takes its library tool's values, keeping its id
    /// and T number; one `job.edit`, which Undo takes back.
    pub(crate) fn reset_from_library(&mut self, id: &str) {
        let Some(lib) = self.library.tool(id).cloned() else {
            return;
        };
        let Some((i, entry)) = self.ws.job.as_ref().and_then(|j| {
            let i = j.position("tools", id)?;
            Some((i, j.job["tools"].get(i)?.clone()))
        }) else {
            return;
        };
        let key = format!("tool:{id}");
        self.begin(crate::messages::Scope::Edit(key.clone()));
        let new = reset_entry(&entry, &lib);
        if new == entry {
            self.nothing_to_save(format!("tool {id} has its library tool's values"));
            return;
        }
        if self
            .edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "replace", "path": format!("/tools/{i}"), "value": new }],
                    "summary": format!("reset tool {id} from the tool library"),
                }),
            )
            .is_some()
        {
            // The editor shows the tool as the job holds it now.
            self.ws.forms.remove(&key);
        }
    }

    /// The update's prompt, while it waits: modal, over the whole window.
    pub(crate) fn update_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.library.update.clone() else {
            return;
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("update_library_tool_prompt"))
            .frame(prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, format!("Update library tool {id}?"));
                ui.add_space(theme::space::S);
                ui.label(format!(
                    "Your tool library's {id} takes this job's values: its cutter, sizes and \
                     presets. Its T number and notes stay."
                ));
                theme::hint(
                    ui,
                    "Your library is outside the job's undo: Undo does not take this back. \
                     Other jobs keep their own copies.",
                );
                ui.add_space(theme::space::M);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(ActionButton::new(CONFIRM_UPDATE).icon(crate::icons::Icon::Save))
                        .on_hover_text("Saves the job's values to your library (runs tools.check)")
                        .clicked()
                    {
                        answer = Some(true);
                    }
                    if theme::button(ui, CANCEL_UPDATE)
                        .on_hover_text("Your library stays as it is; nothing runs")
                        .clicked()
                    {
                        answer = Some(false);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        if let Some(a) = answer {
            self.answer_update(a);
        }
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
        if let Some(path) = self.pick(false, request) {
            self.import_library_from(&path);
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
        let Some(mut path) = self.pick(true, request) else {
            return;
        };
        if crate::files::extension(&path).is_empty() {
            path.push_str(".json");
        }
        self.export_library_to(&path);
    }

    /// `tools.save` of the library shown to `path`.
    pub(crate) fn export_library_to(&mut self, path: &str) {
        self.begin(scope());
        let library = self.library.file(&self.library.tools);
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

    fn nothing_to_save(&mut self, why: String) {
        self.msgs.push(
            Severity::Info,
            code::NOTHING_CHANGED,
            format!("Nothing to save: {why}"),
            None,
            None,
        );
    }

    /// Checks `tools` as a library (`tools.check`) and stores it; the library shown changes
    /// only when it is stored. An unreadable library is kept as [`UNREADABLE_NAME`] first.
    fn store_library(&mut self, tools: Vec<Value>, done: String) -> bool {
        if let Err(why) = self.library_kept() {
            self.msgs
                .push(Severity::Error, code::LIBRARY_NOT_SAVED, why, None, None);
            return false;
        }
        let library = self.library.file(&tools);
        let Some(v) = self.act("tools.check", json!({ "library": library })) else {
            return false;
        };
        let text = v["value"]["text"].as_str().unwrap_or_default().to_owned();
        let Some(settings) = self.files.settings.as_mut() else {
            return false;
        };
        let mut kept = None;
        if self.library.origin == Origin::Unreadable {
            let backup = match settings.load(LIBRARY_NAME) {
                Ok(None) => Ok(()),
                Ok(Some(old)) => settings.store(UNREADABLE_NAME, &old).map(|()| {
                    kept = Some(format!(
                        "; the unreadable library was kept as {UNREADABLE_NAME}"
                    ));
                }),
                Err(e) => Err(e),
            };
            if let Err(e) = backup {
                self.msgs.push(
                    Severity::Error,
                    code::LIBRARY_NOT_SAVED,
                    format!(
                        "the tool library was not saved: the unreadable {LIBRARY_NAME} could \
                         not be kept as {UNREADABLE_NAME} first ({e})"
                    ),
                    None,
                    None,
                );
                return false;
            }
        }
        if let Err(e) = settings.store(LIBRARY_NAME, text.as_bytes()) {
            self.msgs.push(
                Severity::Error,
                code::LIBRARY_NOT_SAVED,
                format!("the tool library was not saved: {e}"),
                None,
                None,
            );
            return false;
        }
        self.library.take(&v["value"]["library"]);
        self.library.origin = Origin::Stored;
        self.msgs.push(
            Severity::Info,
            code::LIBRARY_SAVED,
            format!("{done}{}", kept.unwrap_or_default()),
            None,
            None,
        );
        true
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
