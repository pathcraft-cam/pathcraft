//! The machine editor (M2n.1): a job's inline machine in the Machine node's inspector, and the
//! machines of the machine library in a window of their own, edited with one field table
//! (`editors::machine_fields`).
//!
//! **A job's machine.** A job names a library machine or carries its machine inside it
//! (`machine.inline`). The inspector's *Edit machine in the job* puts the library machine's
//! definition into the job (`machine.get`, one `job.edit`, one undo step); from then on the
//! inspector shows every value of it as a field, checked by the job's validator when a field is
//! left and before *Apply machine* sends its one `job.edit`, as every editor of the job is
//! (`crate::editors`). Choosing a machine of the library in the *Machine* choice goes back to a
//! reference. *Save machine to library* stores the job's machine as a library machine.
//!
//! **The library's machines.** *Machine library…* opens the window: the machines the engine
//! has (`machine.list`) on the left, the one shown as a form on the right. A machine is the
//! user's own when the session has it from a file of the store's `machines/` (its `source`
//! names that file): a file there that another directory's machine hides, or that the library
//! did not take, makes nothing the user's. A machine of the
//! user's own is applied in place. A built-in machine, or one of a directory given at start,
//! is not the user's to change: *Duplicate machine* starts a machine of the user's own from
//! it, under an id of its own, and *New machine* one with nothing filled in. Leaving a field
//! checks the definition (`machine.check`: the format's validator, the one a job's inline
//! machine gets, and the dialects of this build) and marks each problem beside its field;
//! *Apply library machine* checks it again, stores the text the engine returns as
//! `machines/<file>.json` of the settings store (the configuration directory, where every
//! front end looks machines up) and hands the machine to the session (`machine.add`), so a job
//! can name it at once. A job open on a machine that changed is calculated again: its
//! programs were written for the machine as it was.
//!
//! **Axes.** The form has a group of fields per axis. *Add rotary axis A* (B, C) and *Remove
//! axis A* change which axes the definition has; they change the form only, as typing does,
//! and reach the job or the library with the apply. A new axis turns without limit and stands
//! on the part side of the kinematic chain; its other values start empty. Every other field
//! keeps the text typed into it across the change, one that does not read as its value too.
//!
//! **One machine per id.** A machine is stored under an id only when no other machine has it:
//! the user's own machine the form was opened on is stored in place; an id of a machine that
//! is not the user's, or of another machine of the user's own, is refused at the id field, so
//! no machine is replaced by one that was given its id.
//!
//! **Replacing and removing.** *Save machine to library* under the id of a machine of the
//! user's own asks first: the prompt names the machine and the fields that would change, and
//! *Replace library machine* stores the job's machine over it; a machine that is not the
//! user's is never replaced. *Remove machine* takes the user's own machine shown out of the
//! library after a prompt: its file is set aside as `<file>.removed` (never deleted, so it can
//! be put back by hand) and the session forgets the machine (`machine.remove`). A machine the
//! open job is on is not removed.
//!
//! **Nothing typed is dropped unseen.** While a library machine has edits that are not
//! applied, the window shows no other machine and does not close, and PathCraft does not
//! close: *Apply* or *Reset* comes first, and a message says so.
//!
//! What can go wrong is a message, never a panic: a definition the validator refuses stays in
//! the form with its problems marked; a store that cannot be written (`machine_not_saved`)
//! leaves the library as it was.

use crate::Shell;
use crate::editors::Place;
use crate::editors::machine_fields::blank_machine;
use crate::editors::machine_fields::free_rotary_letters;
use crate::editors::machine_fields::machine_fields;
use crate::editors::machine_fields::rotary_axes;
use crate::editors::machine_fields::with_rotary;
use crate::editors::machine_fields::without_axis;
use crate::form::Form;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use crate::units::Units;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

/// The folder of the user's machines in the settings store (the configuration directory's
/// `machines/`, where the front ends look machines up).
pub const MACHINES_DIR: &str = "machines";

/// The most machine files of the folder looked at.
pub const MAX_MACHINE_FILES: usize = 1024;

/// The button that opens the machine library's window, in the Machine node's inspector.
pub const OPEN: &str = "Machine library…";
/// The window's button that closes it.
pub const CLOSE: &str = "Close machine library";
/// The start of the label of a machine's row in the window: "Library machine my-router".
pub const ROW: &str = "Library machine ";
/// The start of the label of the title of the machine shown in the window.
pub const SHOWN: &str = "Shown in the machine library: ";
/// The window's buttons that start a machine of the user's own.
pub const NEW: &str = "New machine";
pub const DUPLICATE: &str = "Duplicate machine";
/// The window's buttons for the machine shown.
pub const APPLY: &str = "Apply library machine";
pub const RESET: &str = "Reset library machine";
/// The inspector's buttons for the job's machine.
pub const EDIT_IN_JOB: &str = "Edit machine in the job";
pub const APPLY_INLINE: &str = "Apply machine";
pub const SAVE_TO_LIBRARY: &str = "Save machine to library";
/// The answers of the prompt *Save machine to library* opens over a machine of the user's own.
pub const REPLACE: &str = "Replace library machine";
pub const KEEP_LIBRARY: &str = "Keep library machine";
/// The window's button that removes the user's own machine shown, and its prompt's answers.
pub const REMOVE: &str = "Remove machine";
pub const CONFIRM_REMOVE: &str = "Remove the machine";
pub const KEEP: &str = "Keep the machine";

/// The most names a removed machine's file is tried under (`<file>.removed`, then
/// `.removed.1` and on) before the removal is refused.
pub const MAX_SET_ASIDE: usize = 100;

/// The most changed fields a replace prompt names.
pub const MAX_NAMED: usize = 12;
/// The start of the labels of the axis buttons: "Add rotary axis A", "Remove axis A".
pub const ADD_ROTARY: &str = "Add rotary axis ";
pub const REMOVE_AXIS: &str = "Remove axis ";

/// What the machine editors read besides their actions' commands, changing nothing: the
/// dialects on offer (once), a library machine's definition when it is shown or put into a
/// job, and the check of a definition when a field of the window's form is left.
pub const DIALECTS: &str = "machine.dialects";
pub const GET: &str = "machine.get";
pub const CHECK: &str = "machine.check";
/// What *Remove the machine* runs once the machine's file is set aside.
pub const REMOVE_COMMAND: &str = "machine.remove";

/// The key of the form of the job's inline machine, and its scope in the Messages tab.
pub(crate) const INLINE_KEY: &str = "machine";
/// The salt of the window's form.
const LIBRARY_KEY: &str = "machine-library";

/// The scope of the library's actions in the Messages tab.
fn scope() -> Scope {
    Scope::Edit(LIBRARY_KEY.to_owned())
}

/// A machine of the library open in the window's form.
#[derive(Debug, Clone)]
pub struct Editing {
    /// The library machine it edits; `None` for one that is not in the library yet.
    pub id: Option<String>,
    /// The definition as the library holds it, or as a new machine started.
    saved: Value,
    /// The definition the form is over: `saved`, or with axes added or taken away.
    source: Value,
    form: Form,
}

impl Editing {
    /// Whether something was typed, chosen, added or removed that is not applied.
    pub fn changed(&self) -> bool {
        self.form.changed()
    }
}

/// The machine library's window.
#[derive(Debug, Clone, Default)]
pub struct Window {
    pub editing: Option<Editing>,
}

/// The machine editors' state in the shell.
#[derive(Debug, Default)]
pub(crate) struct MachineLibrary {
    /// The dialect ids of this build, once read.
    dialects: Option<Vec<String>>,
    /// The user's own machines: id to settings name (`machines/<file>.json`), once looked at.
    files: Option<BTreeMap<String, Vec<String>>>,
    pub window: Option<Window>,
    /// The job's inline machine with axes added or taken away, not applied yet: the job's
    /// machine it was made from, and the definition its form is over.
    draft: Option<(Value, Value)>,
    /// The user's own machine waiting on the remove prompt.
    removing: Option<String>,
    /// The job's machine waiting on the replace prompt.
    replacing: Option<Replacing>,
}

/// A job's machine that *Save machine to library* would store over the user's own machine of
/// its id, waiting on the prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct Replacing {
    pub id: String,
    /// The job's machine, as it would be stored.
    definition: Value,
    /// What would change in the library's machine: its fields by their labels, and the axes
    /// added or taken away.
    pub changes: Vec<String>,
}

/// What storing `new` over `old` changes: the labels of the fields whose values differ, in
/// form order, and the axes the two do not share.
fn changes(old: &Value, new: &Value, dialects: &[String], units: Units) -> Vec<String> {
    let names = |m: &Value| -> Vec<String> {
        m["axes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["name"].as_str().map(str::to_owned))
            .collect()
    };
    let (was, now) = (names(old), names(new));
    let mut out: Vec<String> = Vec::new();
    for a in now.iter().filter(|a| !was.contains(a)) {
        out.push(format!("axis {a} (added)"));
    }
    for a in was.iter().filter(|a| !now.contains(a)) {
        out.push(format!("axis {a} (removed)"));
    }
    let fields = machine_fields(new, dialects);
    let mut form = Form::load_in(&fields, new, units);
    form.loaded = Form::load_in(&machine_fields(old, dialects), old, units).values;
    out.extend(form.changed_fields(&fields));
    out
}

/// What a click on an axis button asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AxisAsk {
    Add(&'static str),
    Remove(String),
}

/// The axis buttons for the definition `machine`: a rotary axis for each free letter, and each
/// rotary axis it has taken away.
fn axis_buttons(ui: &mut Ui, machine: &Value) -> Option<AxisAsk> {
    let mut ask = None;
    ui.horizontal_wrapped(|ui| {
        for letter in free_rotary_letters(machine) {
            let label = format!("{ADD_ROTARY}{letter}");
            if ui
                .add(ActionButton::new(&label).icon(Icon::Add))
                .on_hover_text(
                    "Adds a rotary axis to the form: on the part side of the chain, turning \
                     without limit, its other values to fill in. Runs nothing; the apply \
                     sends it",
                )
                .clicked()
            {
                ask = Some(AxisAsk::Add(letter));
            }
        }
        for name in rotary_axes(machine) {
            let label = format!("{REMOVE_AXIS}{name}");
            if ui
                .add(ActionButton::new(&label).icon(Icon::Remove))
                .on_hover_text(
                    "Takes the axis out of the form, and out of the kinematic chain. Runs \
                     nothing; the apply sends it",
                )
                .clicked()
            {
                ask = Some(AxisAsk::Remove(name));
            }
        }
    });
    ask
}

/// The key a value of the form has after `ask`: its own, but for the axes after one taken
/// away, which move up, and that axis's own, which are gone (`None`). `removed` is the index
/// of the axis taken away.
fn key_after(key: &str, removed: Option<usize>) -> Option<String> {
    let Some(gone) = removed else {
        return Some(key.to_owned());
    };
    let Some(rest) = key.strip_prefix("/axes/") else {
        return Some(key.to_owned());
    };
    let end = rest.find(['/', '#']).unwrap_or(rest.len());
    let (index, tail) = rest.split_at(end);
    match index.parse::<usize>() {
        Ok(i) if i == gone => None,
        Ok(i) if i > gone => Some(format!("/axes/{}{tail}", i - 1)),
        _ => Some(key.to_owned()),
    }
}

/// Whether two `source`s name the same file. The front end that read the library at start and
/// this module each put a path together from the store's folder, and not with the same
/// separators (on Windows the loader's is `C:\…\pathcraft\machines/a.json`, this module's
/// `C:\…\pathcraft/machines/a.json`; a folder given with a trailing separator doubles one), so
/// the two are compared part by part: `/` and `\` both separate, and an empty part is none.
/// Nothing else is folded: another folder or another name is another file.
fn same_file(a: &str, b: &str) -> bool {
    let parts = |s: &str| -> Vec<String> {
        s.split(['/', '\\'])
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let rooted = |s: &str| s.starts_with(['/', '\\']);
    rooted(a) == rooted(b) && parts(a) == parts(b)
}

/// The definition and its form after `ask`: what `form` (over `source`) holds, with the axis
/// added or taken away, and marked as changed against `saved`. Every field keeps the text
/// typed into it, one that does not read as its value too, with its mark: the definition
/// under the form holds the values that read, and the form the texts. Only the kinematic chain
/// is written anew, with the axis in it or out of it. `None` when the definition has no axes
/// to change.
fn restructured(
    form: &Form,
    source: &Value,
    saved: &Value,
    dialects: &[String],
    units: Units,
    ask: &AxisAsk,
) -> Option<(Value, Form)> {
    let typed = form.clone().build_all(&machine_fields(source, dialects));
    let (next, removed) = match ask {
        AxisAsk::Add(letter) => (with_rotary(&typed, letter)?, None),
        AxisAsk::Remove(name) => {
            let at = typed["axes"]
                .as_array()?
                .iter()
                .position(|a| a["name"] == name.as_str())?;
            (without_axis(&typed, name)?, Some(at))
        }
    };
    let mut new = Form::load_in(&machine_fields(&next, dialects), &next, units);
    for (key, text) in &form.values {
        if key.starts_with("/kinematics/") {
            continue;
        }
        if let Some(k) = key_after(key, removed)
            && new.values.contains_key(&k)
        {
            new.values.insert(k, text.clone());
        }
    }
    for (key, problem) in &form.errors {
        if let Some(k) = key_after(key, removed)
            && new.values.contains_key(&k)
        {
            new.errors.insert(k, problem.clone());
        }
    }
    new.checked = new.values.clone();
    new.loaded = Form::load_in(&machine_fields(saved, dialects), saved, units).values;
    Some((next, new))
}

/// The pointer below `/machine` a problem of `machine.check` or `machine.add` names.
fn in_machine(location: Option<&Location>) -> Option<&str> {
    match location {
        Some(Location::Param { pointer }) => pointer.strip_prefix("/machine"),
        _ => None,
    }
}

/// `definition` without the reference to its schema file, which is a path beside the machine's
/// own file and means nothing elsewhere.
fn without_schema_path(definition: &Value) -> Value {
    let mut m = definition.clone();
    if let Some(o) = m.as_object_mut() {
        o.remove("$schema");
    }
    m
}

impl Shell {
    /// The machine library's window, while it is open.
    pub fn machine_window(&self) -> Option<&Window> {
        self.machines.window.as_ref()
    }

    /// The id of the library machine the window shows; `None` for none or a new one.
    pub fn machine_window_shown(&self) -> Option<&str> {
        self.machines
            .window
            .as_ref()?
            .editing
            .as_ref()?
            .id
            .as_deref()
    }

    /// Whether the window's machine has edits that are not applied.
    pub fn machine_edits_unapplied(&self) -> bool {
        self.machines
            .window
            .as_ref()
            .and_then(|w| w.editing.as_ref())
            .is_some_and(Editing::changed)
    }

    /// The problems marked beside the fields of the window's form: (field key, problem).
    pub fn machine_window_problems(&self) -> Vec<(String, String)> {
        self.machines
            .window
            .as_ref()
            .and_then(|w| w.editing.as_ref())
            .map(|e| {
                e.form
                    .errors
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The dialect ids of this build (`machine.dialects`), read once.
    pub(crate) fn machine_dialects(&mut self) -> Vec<String> {
        if let Some(d) = &self.machines.dialects {
            return d.clone();
        }
        let ids: Vec<String> = match self.call(DIALECTS, json!({})) {
            Ok(v) => v["value"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|d| d["id"].as_str().map(str::to_owned))
                .collect(),
            Err(e) => {
                self.notice(format!("{DIALECTS} failed: {}: {}", e.code, e.message));
                Vec::new()
            }
        };
        self.machines.dialects = Some(ids.clone());
        ids
    }

    /// The `.json` files of the store's `machines/` that hold an `id`, id to settings names in
    /// name order, looked at once. A file is listed whether the library took it or not (a file
    /// the front end rejected at start, or one hidden by another of its id, is here too): which
    /// of them is a machine of the user's own is [`Shell::own_machines`]'s to say.
    fn machine_files(&mut self) -> BTreeMap<String, Vec<String>> {
        if let Some(f) = &self.machines.files {
            return f.clone();
        }
        let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Some(settings) = &self.files.settings {
            let mut names = settings
                .names(MACHINES_DIR)
                .ok()
                .flatten()
                .unwrap_or_default();
            names.retain(|n| {
                n.rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("json"))
            });
            names.sort();
            for name in names.into_iter().take(MAX_MACHINE_FILES) {
                let file = format!("{MACHINES_DIR}/{name}");
                let id = settings
                    .load(&file)
                    .ok()
                    .flatten()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .and_then(|v| v["id"].as_str().map(str::to_owned));
                if let Some(id) = id {
                    files.entry(id).or_default().push(file);
                }
            }
        }
        self.machines.files = Some(files.clone());
        files
    }

    /// How the library names the stored `file` as a machine's `source`: the store's folder,
    /// then the settings name (as the front end names a file of that folder at start).
    fn machine_source(&self, file: &str) -> String {
        match self.files.settings.as_ref().and_then(|s| s.folder()) {
            Some(folder) => format!("{}/{file}", folder.trim_end_matches(['/', '\\'])),
            None => file.to_owned(),
        }
    }

    /// The user's own machines, id to settings name: a machine of the session's library whose
    /// `source` (`machine.list`) is a file of the store's `machines/` that holds its id. A
    /// machine the session has from elsewhere (the built-in library, the start directory) is
    /// not the user's own, whatever files of its id the store holds: such a file is hidden or
    /// was rejected, and is neither written over nor set aside here.
    fn own_machines(&mut self) -> BTreeMap<String, String> {
        let files = self.machine_files();
        let mut own = BTreeMap::new();
        for m in &self.ws.machines {
            let (Some(id), Some(source)) = (m["id"].as_str(), m["source"].as_str()) else {
                continue;
            };
            let file = files.get(id).and_then(|names| {
                names
                    .iter()
                    .find(|f| same_file(&self.machine_source(f), source))
            });
            if let Some(file) = file {
                own.insert(id.to_owned(), file.clone());
            }
        }
        own
    }

    /// Reads the machine library again (`machine.list`).
    fn reload_machines(&mut self) {
        if let Some(v) = self.act("machine.list", json!({})) {
            self.ws.machines = v["value"].as_array().cloned().unwrap_or_default();
        }
    }

    /// Why a machine cannot be stored under `id`: the library has a machine of that id that
    /// is not the one being changed. `editing` is the user's own machine the form was opened
    /// on, which alone may be stored over; a machine of another file is never the user's to
    /// change, and another of the user's own is changed in its own form, never replaced by one
    /// that was given its id.
    fn id_taken(&mut self, id: &str, editing: Option<&str>) -> Option<String> {
        let own = self.own_machines().contains_key(id);
        if own && editing == Some(id) {
            return None;
        }
        if own {
            return Some(format!(
                "a machine {id} is in your machine library already: choose another id, or \
                 show that machine to change it"
            ));
        }
        let m = self.ws.machines.iter().find(|m| m["id"] == id)?;
        let whose = match m["source"].as_str() {
            Some(s) if s.starts_with("builtin:") => "a built-in machine".to_owned(),
            Some(s) => format!("the machine of {s}"),
            None => "a machine of the library".to_owned(),
        };
        Some(format!(
            "{id} is {whose}, which is not yours to change: give your machine an id of its own"
        ))
    }

    fn machine_error(&mut self, text: String) {
        self.msgs
            .push(Severity::Error, code::MACHINE_NOT_SAVED, text, None, None);
    }

    /// Checks `definition` (`machine.check`), stores it as the user's machine of its id and
    /// hands it to the session (`machine.add`). `Ok` with its id; `Err` with the engine's
    /// refusal for the caller to mark (`Some`), or with the error already shown (`None`).
    /// The library stays as it was unless everything went through.
    fn store_machine(
        &mut self,
        definition: &Value,
        editing: Option<&str>,
    ) -> Result<String, Option<CommandError>> {
        let checked = self
            .call(CHECK, json!({ "machine": definition }))
            .map_err(Some)?;
        let machine = checked["value"]["machine"].clone();
        let text = checked["value"]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let id = machine["id"].as_str().unwrap_or_default().to_owned();
        if let Some(why) = self.id_taken(&id, editing) {
            self.machine_error(format!("The machine was not saved: {why}"));
            return Err(None);
        }
        let files = self.own_machines();
        let Some(settings) = self.files.settings.as_mut() else {
            self.machine_error(
                "The machine was not saved: PathCraft has no settings store to keep it in"
                    .to_owned(),
            );
            return Err(None);
        };
        let file = match files.get(&id) {
            Some(f) => Ok(f.clone()),
            None => {
                let there: Vec<String> = settings
                    .names(MACHINES_DIR)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let taken = |stem: &str| {
                    let name = format!("{stem}.json");
                    there.iter().any(|n| n.eq_ignore_ascii_case(&name))
                };
                pathcraft_engine::libraries::file_stem(&id, &taken)
                    .map(|stem| format!("{MACHINES_DIR}/{stem}.json"))
                    .ok_or_else(|| format!("no free file name in {MACHINES_DIR}"))
            }
        };
        let stored = file.and_then(|f| settings.store(&f, text.as_bytes()).map(|()| f));
        let file = match stored {
            Ok(f) => f,
            Err(e) => {
                self.machine_error(format!("The machine was not saved: {e}"));
                return Err(None);
            }
        };
        let source = self.machine_source(&file);
        self.call(
            "machine.add",
            json!({ "machine": machine, "source": source }),
        )
        .map_err(Some)?;
        if let Some(f) = self.machines.files.as_mut() {
            let names = f.entry(id.clone()).or_default();
            if !names.contains(&file) {
                names.push(file);
                names.sort();
            }
        }
        self.reload_machines();
        // A job open on this machine was calculated for it as it was.
        let used = self
            .ws
            .job
            .as_ref()
            .is_some_and(|j| j.job["machine"]["ref"]["id"].as_str() == Some(id.as_str()));
        if used {
            self.ws.calcs.clear();
            self.ws.plans.clear();
            self.view_stale = true;
        }
        self.repaint = true;
        Ok(id)
    }

    // -----------------------------------------------------------------------------------------
    // The job's machine, in the inspector.

    /// *Edit machine in the job*: the job's library machine becomes its inline machine, one
    /// `job.edit`.
    pub(crate) fn edit_machine_in_job(&mut self) {
        let Some(id) = self
            .ws
            .job
            .as_ref()
            .and_then(|j| j.job["machine"]["ref"]["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.begin(Scope::Edit(INLINE_KEY.to_owned()));
        let Some(v) = self.act(GET, json!({ "id": id })) else {
            return;
        };
        let definition = without_schema_path(&v["value"]["machine"]);
        self.edit(
            "job.edit",
            json!({
                "patch": [{ "op": "replace", "path": "/machine", "value": { "inline": definition } }],
                "summary": format!("machine {id} edited in the job"),
            }),
        );
    }

    /// *Save machine to library*: the job's inline machine stored as the user's machine of
    /// its id. The job keeps its own.
    pub(crate) fn save_machine_to_library(&mut self) {
        let Some(definition) = self
            .ws
            .job
            .as_ref()
            .map(|j| j.job["machine"]["inline"].clone())
            .filter(Value::is_object)
        else {
            return;
        };
        self.begin(scope());
        // Over a machine of the user's own: asked first, with what would change.
        let id = definition["id"].as_str().unwrap_or_default().to_owned();
        if self.own_machines().contains_key(&id) {
            let Some(v) = self.act(GET, json!({ "id": id })) else {
                return;
            };
            let dialects = self.machine_dialects();
            let units = self.units();
            let changes = changes(&v["value"]["machine"], &definition, &dialects, units);
            if changes.is_empty() {
                self.msgs.push(
                    Severity::Info,
                    code::NOTHING_CHANGED,
                    format!(
                        "Nothing changed; machine {id} of your machine library is as the job's"
                    ),
                    None,
                    None,
                );
                return;
            }
            self.machines.replacing = Some(Replacing {
                id,
                definition,
                changes,
            });
            self.repaint = true;
            return;
        }
        match self.store_machine(&definition, None) {
            Ok(id) => {
                self.msgs.push(
                    Severity::Info,
                    code::MACHINE_SAVED,
                    format!("machine {id} saved to the machine library; the job keeps its own"),
                    None,
                    None,
                );
            }
            Err(Some(e)) => self.msgs.error(&e, CHECK),
            Err(None) => {}
        }
    }

    /// The job's machine waiting on the replace prompt.
    pub fn machine_replace_prompt(&self) -> Option<&Replacing> {
        self.machines.replacing.as_ref()
    }

    /// The replace prompt's answer: *Replace library machine* stores the job's machine over
    /// the user's own machine of its id; *Keep library machine* (or Escape) does nothing.
    pub(crate) fn answer_replace(&mut self, replace: bool) {
        let Some(r) = self.machines.replacing.take() else {
            return;
        };
        self.repaint = true;
        if !replace {
            return;
        }
        self.begin(scope());
        match self.store_machine(&r.definition, Some(&r.id)) {
            Ok(id) => {
                self.msgs.push(
                    Severity::Info,
                    code::MACHINE_SAVED,
                    format!(
                        "machine {id} of the machine library replaced by the job's; the job \
                         keeps its own"
                    ),
                    None,
                    None,
                );
            }
            Err(Some(e)) => self.msgs.error(&e, CHECK),
            Err(None) => {}
        }
    }

    /// Why library machine `id` cannot be removed: it is not the user's own, the open job is
    /// on it, the window has edits that are not applied, or there is no store.
    pub fn machine_remove_blocked(&mut self, id: &str) -> Result<(), String> {
        if !self.own_machines().contains_key(id) {
            return Err(
                "Not yours to remove: only a machine of your own machine library can be removed"
                    .to_owned(),
            );
        }
        let used = self
            .ws
            .job
            .as_ref()
            .is_some_and(|j| j.job["machine"]["ref"]["id"].as_str() == Some(id));
        if used {
            return Err(format!(
                "The open job is on machine {id}: choose another machine for it, or edit the \
                 machine in the job, first"
            ));
        }
        if self.files.settings.is_none() {
            return Err("PathCraft has no settings store: nothing can be removed".to_owned());
        }
        self.machine_held().map_err(str::to_owned)
    }

    /// *Remove machine*: asks first.
    pub(crate) fn ask_remove_machine(&mut self, id: &str) {
        if self.machine_remove_blocked(id).is_ok() {
            self.machines.removing = Some(id.to_owned());
        }
        self.repaint = true;
    }

    /// The files of the same id that library machine `id` hides (`machine.list`'s `shadows`).
    pub fn machine_hides(&self, id: &str) -> Vec<String> {
        self.ws
            .machines
            .iter()
            .find(|m| m["id"] == id)
            .and_then(|m| m["shadows"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect()
    }

    /// The machine waiting on the remove prompt.
    pub fn machine_remove_prompt(&self) -> Option<&str> {
        self.machines.removing.as_deref()
    }

    /// The remove prompt's answer: *Remove the machine* sets its file aside and takes the
    /// machine out of the session's library; *Keep the machine* (or Escape) does nothing.
    pub(crate) fn answer_remove(&mut self, remove: bool) {
        let Some(id) = self.machines.removing.take() else {
            return;
        };
        self.repaint = true;
        if !remove {
            return;
        }
        self.begin(scope());
        if let Err(why) = self.machine_remove_blocked(&id) {
            self.machine_error(format!("Machine {id} was not removed: {why}"));
            return;
        }
        let Some(file) = self.own_machines().get(&id).cloned() else {
            return;
        };
        let Some(settings) = self.files.settings.as_mut() else {
            return;
        };
        // The folder's names, listed once; the rename itself still refuses a name that is
        // there by then.
        let taken: Vec<String> = match settings.names(MACHINES_DIR) {
            Ok(names) => names
                .unwrap_or_default()
                .iter()
                .map(|n| format!("{MACHINES_DIR}/{n}"))
                .collect(),
            Err(e) => {
                self.machine_error(format!("Machine {id} was not removed: {e}"));
                return;
            }
        };
        let free = (0..MAX_SET_ASIDE)
            .map(|i| match i {
                0 => format!("{file}.removed"),
                n => format!("{file}.removed.{n}"),
            })
            .find(|to| !taken.contains(to));
        let Some(to) = free else {
            self.machine_error(format!(
                "Machine {id} was not removed: no free name to set {file} aside under"
            ));
            return;
        };
        if let Err(e) = settings.rename(&file, &to) {
            self.machine_error(format!("Machine {id} was not removed: {e}"));
            return;
        }
        let removed = match self.call(REMOVE_COMMAND, json!({ "id": id })) {
            Ok(v) => v,
            Err(e) => {
                // The session keeps the machine: its file goes back where it was.
                let back = match self.files.settings.as_mut() {
                    Some(s) => s.rename(&to, &file),
                    None => Ok(()),
                };
                self.msgs.error(&e, REMOVE_COMMAND);
                if let Err(why) = back {
                    self.machine_error(format!(
                        "Machine {id} was not removed, and its file is now {to}: {why}"
                    ));
                }
                return;
            }
        };
        if let Some(names) = self.machines.files.as_mut().and_then(|f| f.get_mut(&id)) {
            names.retain(|n| *n != file);
        }
        self.reload_machines();
        if let Some(w) = self.machines.window.as_mut()
            && w.editing
                .as_ref()
                .is_some_and(|e| e.id.as_deref() == Some(id.as_str()))
        {
            w.editing = None;
        }
        let hidden: Vec<&str> = removed["value"]["shadows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let after = if hidden.is_empty() {
            String::new()
        } else {
            format!(
                "; the machine it hid ({}) is back when PathCraft next starts",
                hidden.join(", ")
            )
        };
        self.msgs.push(
            Severity::Info,
            code::MACHINE_REMOVED,
            format!(
                "machine {id} removed from your machine library; its file is kept as {to}{after}"
            ),
            None,
            None,
        );
    }

    /// The remove prompt and the replace prompt (module docs): modal.
    pub(crate) fn machine_prompts_ui(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.machines.removing.clone() {
            let hidden = self.machine_hides(&id);
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::unique("machine_remove_prompt"))
                .frame(crate::tool_library::prompt_frame())
                .show(ctx, |ui| {
                    ui.set_max_width(440.0);
                    theme::heading(ui, format!("Remove machine {id}?"));
                    ui.add_space(theme::space::S);
                    if hidden.is_empty() {
                        ui.label(
                            "It goes out of your machine library, and jobs that name it can no \
                             longer be calculated here. Its file is set aside, not deleted.",
                        );
                    } else {
                        ui.label(format!(
                            "It goes out of your machine library. Its file is set aside, not \
                             deleted. It hides another machine {id} ({}): that one returns when \
                             PathCraft next starts, and jobs that name {id} are then \
                             calculated again, on it.",
                            hidden.join(", ")
                        ));
                    }
                    ui.add_space(theme::space::M);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(ActionButton::new(CONFIRM_REMOVE).icon(Icon::Remove))
                            .on_hover_text("Sets the machine's file aside and removes the machine")
                            .clicked()
                        {
                            answer = Some(true);
                        }
                        if theme::button(ui, KEEP)
                            .on_hover_text("Removes nothing (Escape does too)")
                            .clicked()
                        {
                            answer = Some(false);
                        }
                    });
                });
            if modal.should_close() && answer.is_none() {
                answer = Some(false);
            }
            if let Some(a) = answer {
                self.answer_remove(a);
            }
        }
        if let Some(r) = self.machines.replacing.clone() {
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::unique("machine_replace_prompt"))
                .frame(crate::tool_library::prompt_frame())
                .show(ctx, |ui| {
                    ui.set_max_width(480.0);
                    theme::heading(ui, format!("Replace machine {} in your library?", r.id));
                    ui.add_space(theme::space::S);
                    let named: Vec<&str> = r
                        .changes
                        .iter()
                        .take(MAX_NAMED)
                        .map(String::as_str)
                        .collect();
                    let more = r.changes.len().saturating_sub(named.len());
                    ui.label(format!(
                        "Your machine library has a machine {} already. The job's machine \
                         would change it in: {}{}.",
                        r.id,
                        named.join(", "),
                        if more > 0 {
                            format!(" and {more} more")
                        } else {
                            String::new()
                        }
                    ));
                    ui.add_space(theme::space::M);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(ActionButton::new(REPLACE).icon(Icon::Save))
                            .on_hover_text(
                                "Stores the job's machine as the library's machine of this id",
                            )
                            .clicked()
                        {
                            answer = Some(true);
                        }
                        if theme::button(ui, KEEP_LIBRARY)
                            .on_hover_text("Changes nothing (Escape does too)")
                            .clicked()
                        {
                            answer = Some(false);
                        }
                    });
                });
            if modal.should_close() && answer.is_none() {
                answer = Some(false);
            }
            if let Some(a) = answer {
                self.answer_replace(a);
            }
        }
    }

    /// The job's inline machine as a form (module docs), with the axis buttons over it.
    pub(crate) fn inline_machine_ui(&mut self, ui: &mut Ui) {
        let Some(saved) = self
            .ws
            .job
            .as_ref()
            .map(|j| j.job["machine"]["inline"].clone())
            .filter(Value::is_object)
        else {
            return;
        };
        // One machine form at a time: the window's fields carry the same names.
        if self.machines.window.is_some() {
            theme::hint(
                ui,
                "The machine library is open: close it to edit the job's machine here.",
            );
            return;
        }
        // A draft of the machine as it was before an edit or an undo goes, as does one whose
        // form holds nothing that is not applied (*Reset all*, or the form closed).
        let keep = self.machines.draft.as_ref().is_some_and(|(base, _)| {
            *base == saved && self.ws.forms.get(INLINE_KEY).is_some_and(Form::changed)
        });
        if !keep {
            self.machines.draft = None;
        }
        let source = match &self.machines.draft {
            Some((_, draft)) => draft.clone(),
            None => saved.clone(),
        };
        let dialects = self.machine_dialects();
        let fields = machine_fields(&source, &dialects);
        let place = Place::At("/machine/inline".to_owned());
        let changed = self.ws.forms.get(INLINE_KEY).is_some_and(Form::changed);
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            let r = ui.add_enabled(
                !changed,
                ActionButton::new(SAVE_TO_LIBRARY).icon(Icon::Save),
            );
            save = if changed {
                r.on_disabled_hover_text("Apply or reset the machine's edits first")
            } else {
                r.on_hover_text(
                    "Stores the job's machine as a machine of your library, under its id; \
                     the job keeps its own",
                )
            }
            .clicked();
        });
        let ask = axis_buttons(ui, &source);
        ui.add_space(theme::space::XS);
        if let Some(new) = self.form_ui(ui, INLINE_KEY, &source, &fields, &place, APPLY_INLINE) {
            self.patch_checked(INLINE_KEY, &fields, &place, &saved, &new, "machine");
        }
        if let Some(ask) = ask {
            let units = self.units();
            let next = self
                .ws
                .forms
                .get(INLINE_KEY)
                .and_then(|f| restructured(f, &source, &saved, &dialects, units, &ask));
            if let Some((draft, form)) = next {
                self.ws.forms.insert(INLINE_KEY.to_owned(), form);
                self.machines.draft = Some((saved, draft));
                self.repaint = true;
            }
        } else if save {
            self.save_machine_to_library();
        }
    }

    // -----------------------------------------------------------------------------------------
    // The library's machines, in the window.

    /// *Machine library…*: opens the window, on the job's machine when the library has it.
    pub(crate) fn open_machine_library(&mut self) {
        if self.machines.window.is_some() {
            return;
        }
        self.machines.window = Some(Window::default());
        let job = self
            .ws
            .job
            .as_ref()
            .and_then(|j| j.job["machine"]["ref"]["id"].as_str())
            .map(str::to_owned);
        if let Some(id) = job
            && self.ws.machines.iter().any(|m| m["id"] == id.as_str())
        {
            self.show_library_machine(&id);
        }
        self.repaint = true;
    }

    /// Why the window cannot leave the machine it shows: it has edits that are not applied.
    fn machine_held(&self) -> Result<(), &'static str> {
        if self.machine_edits_unapplied() {
            Err("Apply or reset the machine's edits first")
        } else {
            Ok(())
        }
    }

    /// *Close machine library*; not while the machine shown has edits that are not applied.
    pub(crate) fn close_machine_library(&mut self) {
        if self.machine_held().is_ok() {
            self.machines.window = None;
            self.repaint = true;
        }
    }

    /// Whether closing PathCraft must wait for the machine library: its machine has edits
    /// that are not applied. A message says what to do.
    pub(crate) fn machine_library_holds_close(&mut self) -> bool {
        if !self.machine_edits_unapplied() {
            return false;
        }
        self.begin(scope());
        self.msgs.push(
            Severity::Warning,
            code::MACHINE_EDITS_OPEN,
            "PathCraft stays open: the machine library has edits that are not applied. Apply \
             or reset them in its window, then close",
            None,
            None,
        );
        self.repaint = true;
        true
    }

    fn edit_definition(&mut self, id: Option<String>, saved: Value) {
        let dialects = self.machine_dialects();
        let units = self.units();
        let form = Form::load_in(&machine_fields(&saved, &dialects), &saved, units);
        if let Some(w) = self.machines.window.as_mut() {
            w.editing = Some(Editing {
                id,
                source: saved.clone(),
                saved,
                form,
            });
        }
        self.repaint = true;
    }

    /// Shows library machine `id` in the window's form (`machine.get`).
    pub(crate) fn show_library_machine(&mut self, id: &str) {
        if self.machines.window.is_none() || self.machine_held().is_err() {
            return;
        }
        let Some(v) = self.act(GET, json!({ "id": id })) else {
            return;
        };
        self.edit_definition(Some(id.to_owned()), v["value"]["machine"].clone());
    }

    /// *New machine*: a definition with nothing filled in but the three linear axes' letters.
    pub(crate) fn new_library_machine(&mut self) {
        if self.machines.window.is_none() || self.machine_held().is_err() {
            return;
        }
        self.edit_definition(None, blank_machine());
    }

    /// *Duplicate machine*: a machine of the user's own that starts as the one shown, under
    /// a free id (`my-router-2`).
    pub(crate) fn duplicate_library_machine(&mut self) {
        if self.machine_held().is_err() {
            return;
        }
        let Some(mut copy) = self
            .machines
            .window
            .as_ref()
            .and_then(|w| w.editing.as_ref())
            .filter(|e| e.id.is_some())
            .map(|e| without_schema_path(&e.saved))
        else {
            return;
        };
        let taken: BTreeSet<String> = self
            .ws
            .machines
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        let id = crate::tool_library::free_id(copy["id"].as_str().unwrap_or_default(), &taken);
        copy["id"] = json!(id);
        self.edit_definition(None, copy);
    }

    /// *Reset library machine*: the form back to the machine as the library holds it; a new
    /// machine is dropped. It runs nothing.
    pub(crate) fn reset_library_machine(&mut self) {
        let Some(e) = self
            .machines
            .window
            .as_ref()
            .and_then(|w| w.editing.clone())
        else {
            return;
        };
        match e.id {
            Some(id) => self.edit_definition(Some(id), e.saved),
            None => {
                if let Some(w) = self.machines.window.as_mut() {
                    w.editing = None;
                }
            }
        }
        self.repaint = true;
    }

    /// The window's form checked as it stands (a field was left): each field that does not
    /// read as its value is marked once the user changed it, and once every field reads, the
    /// definition is checked (`machine.check`) and each problem marked beside its field.
    /// Nothing is stored and no message is written.
    fn check_library_machine(&mut self) {
        let dialects = self.machine_dialects();
        let Some(e) = self
            .machines
            .window
            .as_ref()
            .and_then(|w| w.editing.as_ref())
        else {
            return;
        };
        let fields = machine_fields(&e.source, &dialects);
        let editing = e.id.clone();
        let mut probe = e.form.clone();
        let value = probe.build_all(&fields);
        let unreadable = std::mem::take(&mut probe.errors);
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let mut elsewhere = 0;
        let validated = unreadable.is_empty();
        if validated {
            let id = value["id"].as_str().unwrap_or_default().to_owned();
            if let Err(err) = self.call(CHECK, json!({ "machine": value })) {
                for d in &err.diagnostics {
                    match in_machine(d.location.as_ref()).and_then(|r| probe.field_key(r)) {
                        Some(k) => {
                            let text = match found.remove(&k) {
                                Some(was) if was != d.message => format!("{was}; {}", d.message),
                                _ => d.message.clone(),
                            };
                            found.insert(k, text);
                        }
                        None => elsewhere += 1,
                    }
                }
            }
            // An id another machine has is not this machine's to take.
            if let Some(why) = self.id_taken(&id, editing.as_deref()) {
                found.insert("/id".to_owned(), why);
            }
        }
        let Some(e) = self
            .machines
            .window
            .as_mut()
            .and_then(|w| w.editing.as_mut())
        else {
            return;
        };
        for (k, problem) in unreadable {
            if e.form.touched(&k) || e.form.errors.contains_key(&k) {
                found.insert(k, problem);
            }
        }
        if !validated {
            // The validator could not run: its marks stay on the fields not changed since.
            for (k, problem) in &e.form.errors {
                if e.form.values.get(k) == e.form.checked.get(k) && !found.contains_key(k) {
                    found.insert(k.clone(), problem.clone());
                }
            }
            elsewhere = e.form.elsewhere;
        }
        e.form.errors = found;
        e.form.elsewhere = elsewhere;
        e.form.checked = e.form.values.clone();
        self.repaint = true;
    }

    /// *Apply library machine*: the form built, checked and stored (module docs). Returns
    /// whether the machine is in the library as the form has it.
    pub(crate) fn apply_library_machine(&mut self) -> bool {
        let dialects = self.machine_dialects();
        self.begin(scope());
        let Some(e) = self
            .machines
            .window
            .as_mut()
            .and_then(|w| w.editing.as_mut())
        else {
            return false;
        };
        let fields = machine_fields(&e.source, &dialects);
        e.form.checked = e.form.values.clone();
        let Some(definition) = e.form.build(&fields) else {
            let n = e.form.errors.len();
            self.msgs.push(
                Severity::Error,
                pathcraft_engine::code::INVALID_VALUE,
                format!(
                    "The machine was not applied: {n} of its fields {} not read (see the \
                     marked fields)",
                    if n == 1 { "does" } else { "do" }
                ),
                None,
                None,
            );
            return false;
        };
        let was = e.id.clone();
        if was.is_some() && definition == e.saved {
            self.msgs.push(
                Severity::Info,
                code::NOTHING_CHANGED,
                "Nothing changed; the machine library is as it was",
                None,
                None,
            );
            return true;
        }
        let new_id = definition["id"].as_str().unwrap_or_default().to_owned();
        // An id another machine has is not this machine's to take: a machine that is not the
        // user's, or another of the user's own, which would be replaced unseen.
        if let Some(why) = self.id_taken(&new_id, was.as_deref()) {
            if let Some(e) = self
                .machines
                .window
                .as_mut()
                .and_then(|w| w.editing.as_mut())
            {
                e.form.mark(&fields, "/id", &why);
            }
            self.machine_error(format!("The machine was not applied: {why}"));
            return false;
        }
        match self.store_machine(&definition, was.as_deref()) {
            Ok(id) => {
                let done = match was {
                    None => format!("machine {id} added to the machine library"),
                    Some(was) if was == id => format!("library machine {id} applied"),
                    Some(was) => format!(
                        "library machine {was} applied as the new machine {id}; {was} is as it was"
                    ),
                };
                self.msgs
                    .push(Severity::Info, code::MACHINE_SAVED, done, None, None);
                if let Some(w) = self.machines.window.as_mut() {
                    w.editing = None;
                }
                self.show_library_machine(&id);
                true
            }
            Err(Some(err)) => {
                if let Some(e) = self
                    .machines
                    .window
                    .as_mut()
                    .and_then(|w| w.editing.as_mut())
                {
                    for d in &err.diagnostics {
                        if let Some(rel) = in_machine(d.location.as_ref()) {
                            e.form.mark(&fields, rel, &d.message);
                        }
                    }
                }
                self.msgs.error(&err, CHECK);
                false
            }
            Err(None) => false,
        }
    }

    /// Adds or takes away an axis of the window's machine: the form only.
    fn restructure_library_machine(&mut self, ask: &AxisAsk) {
        let dialects = self.machine_dialects();
        let units = self.units();
        let Some(e) = self
            .machines
            .window
            .as_mut()
            .and_then(|w| w.editing.as_mut())
        else {
            return;
        };
        if let Some((source, form)) =
            restructured(&e.form, &e.source, &e.saved, &dialects, units, ask)
        {
            e.source = source;
            e.form = form;
        }
        self.repaint = true;
    }

    /// The machine library's window (module docs): not modal.
    pub(crate) fn machine_window_ui(&mut self, ctx: &egui::Context) {
        if self.machines.window.is_none() {
            return;
        }
        enum Ask {
            Close,
            Show(String),
            New,
            Duplicate,
            Remove,
            Apply,
            Reset,
            Axis(AxisAsk),
        }
        let mut asks: Vec<Ask> = Vec::new();
        let held = self.machine_held();
        let machines = self.ws.machines.clone();
        let own = self.own_machines();
        let dialects = self.machine_dialects();
        let can_store = self.files.settings.is_some();
        let shown = self.machine_window_shown().map(str::to_owned);
        let remove_ok = match &shown {
            Some(id) => self.machine_remove_blocked(id),
            None => Ok(()),
        };
        let mut left = false;
        let screen = ctx.content_rect();
        let size = egui::vec2(
            (screen.width() - 80.0).clamp(480.0, 900.0),
            (screen.height() - 120.0).clamp(320.0, 680.0),
        );
        let button = |ui: &mut Ui, b: ActionButton<'_>, ok: Result<(), &str>, tip: &str| {
            let r = ui.add_enabled(ok.is_ok(), b);
            match ok {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text(tip),
            }
            .clicked()
        };
        egui::Window::new("Machine library")
            .id(egui::Id::unique("machine_library_window"))
            .collapsible(false)
            .resizable(true)
            .default_size(size)
            .min_size([440.0, 280.0])
            .default_pos(screen.center() - size / 2.0)
            .frame(crate::tool_library::prompt_frame())
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if button(
                        ui,
                        ActionButton::new(NEW).icon(Icon::Add),
                        held,
                        "Starts a machine of your own with nothing filled in; runs nothing",
                    ) {
                        asks.push(Ask::New);
                    }
                    let source = match (held, &shown) {
                        (Err(why), _) => Err(why),
                        (Ok(()), None) => Err("Select a machine in the list first"),
                        (Ok(()), Some(_)) => Ok(()),
                    };
                    if button(
                        ui,
                        ActionButton::new(DUPLICATE).icon(Icon::Add),
                        source,
                        "Starts a machine of your own from the one shown, under an id of its \
                         own; runs nothing",
                    ) {
                        asks.push(Ask::Duplicate);
                    }
                    let removable = match (&shown, &remove_ok) {
                        (None, _) => Err("Select a machine of your own in the list first"),
                        (Some(_), Err(why)) => Err(why.as_str()),
                        (Some(_), Ok(())) => Ok(()),
                    };
                    if button(
                        ui,
                        ActionButton::new(REMOVE).icon(Icon::Remove),
                        removable,
                        "Asks, then takes the machine out of your machine library; its file \
                         is set aside, not deleted",
                    ) {
                        asks.push(Ask::Remove);
                    }
                    if button(
                        ui,
                        ActionButton::new(CLOSE),
                        held,
                        "Closes the machine library",
                    ) {
                        asks.push(Ask::Close);
                    }
                });
                if !can_store {
                    theme::status(
                        ui,
                        theme::Severity::Warning,
                        "PathCraft has no settings store: machines cannot be saved",
                    );
                }
                ui.separator();
                egui::Panel::left("machine_library_list")
                    .resizable(true)
                    .default_size(240.0)
                    .size_range(160.0..=380.0)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("machine_library_rows")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for m in &machines {
                                    let id = m["id"].as_str().unwrap_or_default();
                                    let on = shown.as_deref() == Some(id);
                                    let whose = if own.contains_key(id) {
                                        "yours"
                                    } else if m["source"]
                                        .as_str()
                                        .is_some_and(|s| s.starts_with("builtin:"))
                                    {
                                        "built-in"
                                    } else {
                                        "read-only"
                                    };
                                    let label = format!("{ROW}{id}");
                                    let r = ui.add_enabled(
                                        on || held.is_ok(),
                                        egui::Button::selectable(on, format!("{id} ({whose})")),
                                    );
                                    r.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            on || held.is_ok(),
                                            on,
                                            &label,
                                        )
                                    });
                                    let tip = format!(
                                        "{}\n{}",
                                        m["name"].as_str().unwrap_or_default(),
                                        m["dialect"].as_str().unwrap_or_default()
                                    );
                                    let r = match held {
                                        Err(why) if !on => r.on_disabled_hover_text(why),
                                        _ => r.on_hover_text(tip),
                                    };
                                    if r.clicked() && !on {
                                        asks.push(Ask::Show(id.to_owned()));
                                    }
                                }
                            });
                    });
                egui::ScrollArea::vertical()
                    .id_salt("machine_library_machine")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let Some(e) = self
                            .machines
                            .window
                            .as_mut()
                            .and_then(|w| w.editing.as_mut())
                        else {
                            theme::hint(
                                ui,
                                "Select a machine in the list to see it here, or start a \
                                 machine of your own.",
                            );
                            return;
                        };
                        let (title, label) = match &e.id {
                            Some(id) => (id.clone(), format!("{SHOWN}{id}")),
                            None => (NEW.to_owned(), format!("{SHOWN}a new machine")),
                        };
                        theme::title(ui, title).widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Label, true, label.clone())
                        });
                        let mine = e.id.as_ref().is_none_or(|id| own.contains_key(id));
                        match &e.id {
                            None => {
                                theme::hint(ui, "Not in the machine library yet: Apply adds it.");
                            }
                            Some(_) if !mine => {
                                theme::hint(
                                    ui,
                                    "Not yours to change: Duplicate starts a machine of your \
                                     own from it.",
                                );
                            }
                            Some(_) => {}
                        }
                        if let Some(a) = axis_buttons(ui, &e.source) {
                            asks.push(Ask::Axis(a));
                        }
                        ui.add_space(theme::space::XS);
                        let fields = machine_fields(&e.source, &dialects);
                        e.form.ui(ui, LIBRARY_KEY, &fields);
                        left = std::mem::take(&mut e.form.left) && e.form.values != e.form.checked;
                        let changed = e.form.changed();
                        ui.add_space(theme::space::S);
                        ui.horizontal_wrapped(|ui| {
                            let ok = match (changed || e.id.is_none(), can_store) {
                                (false, _) => {
                                    Err("Nothing to apply: the machine is as the library holds it")
                                }
                                (true, false) => {
                                    Err("PathCraft has no settings store to keep machines in")
                                }
                                (true, true) => Ok(()),
                            };
                            if button(
                                ui,
                                ActionButton::new(APPLY).icon(Icon::Save).primary(),
                                ok,
                                "Checks the machine (machine.check), stores it in your \
                                 machine library and hands it to this session (machine.add)",
                            ) {
                                asks.push(Ask::Apply);
                            }
                            let ok = if changed || e.id.is_none() {
                                Ok(())
                            } else {
                                Err("Nothing to reset")
                            };
                            if button(
                                ui,
                                ActionButton::new(RESET),
                                ok,
                                "Puts every field back to the machine as the library holds \
                                 it; a new machine is dropped. Runs nothing",
                            ) {
                                asks.push(Ask::Reset);
                            }
                        });
                    });
            });
        let applying = asks.iter().any(|a| matches!(a, Ask::Apply | Ask::Reset));
        if left && !applying && !self.busy() {
            self.check_library_machine();
        }
        for ask in asks {
            match ask {
                Ask::Close => self.close_machine_library(),
                Ask::Show(id) => self.show_library_machine(&id),
                Ask::New => self.new_library_machine(),
                Ask::Duplicate => self.duplicate_library_machine(),
                Ask::Remove => {
                    if let Some(id) = &shown {
                        self.ask_remove_machine(id);
                    }
                }
                Ask::Apply => {
                    self.apply_library_machine();
                }
                Ask::Reset => self.reset_library_machine(),
                Ask::Axis(a) => self.restructure_library_machine(&a),
            }
        }
    }
}
