//! The editors (architecture §9.1): operations (facing, profile, pocket, adaptive, drill,
//! vcarve, zlevel, dropcutter, waterline), setup, part and tool library. Each is a [`Form`] over a value of the
//! open job; applying it sends one command (`op.update`, `op.add` or `job.edit`), so each apply
//! is one undo step. An operation applied with a tool of the user's library sends one
//! `job.edit` that copies the tool into the job and adds or changes the operation
//! ([`tool_choice`], M2b.18), one undo step too.
//!
//! Before an edit is sent, the editor checks the job as the edit would leave it with
//! `job.validate`, the job validator the engine runs on every edit, and marks each problem
//! beside its field; nothing is sent while there is one (M2b.4). So the editor and the engine
//! never disagree about a value: there is one set of rules, the validator's.
//!
//! **One name per item** (M2c.1). An item's id is its one name: each editor shows it as its
//! Name ("Tool name", "Part name", "Setup name", "Operation name"), checked by the validator
//! (unique per kind, A-Z a-z 0-9 - _ . only, which every file system takes). The format's
//! free-text `name` of setups and operations is not shown; a tool's `tool.name`, which the
//! program writes as a comment, is its Description, the Name when left empty. A new Name renames
//! the item wherever the job names it: `job.references` lists those fields and the rename goes
//! into the editor's one `job.edit` (an operation's into its `op.update` while nothing names
//! it; a carving's pockets and plug do, D79), one undo step; the selection, the active setup and its last calculation follow
//! the new Name (`Shell::edit_renaming`).

pub(crate) mod chip_load;
pub(crate) mod fields;
pub(crate) mod floor_clearing;

#[cfg(test)]
pub(crate) use fields::ADAPTIVE_ENTRY_NOTE;
#[cfg(test)]
pub(crate) use fields::ENGRAVE_WIDTH_NOTE;
pub(crate) use fields::OpContext;
#[cfg(test)]
pub(crate) use fields::is_planar;
pub(crate) use fields::library_tool_fields_in;
pub(crate) use fields::op_fields;
pub(crate) use fields::part_fields;
#[cfg(test)]
pub(crate) use fields::setup_fields;
pub(crate) use fields::setup_fields_in;
#[cfg(test)]
pub(crate) use fields::tool_fields;
pub(crate) use fields::tool_fields_in;
#[cfg(test)]
pub(crate) use fields::{OVERRUN_PAST_RADIUS, STEP_DOWN_OF_D};
pub(crate) use library_ui::MATERIAL_OF_PRESET;
#[cfg(test)]
pub(crate) use library_ui::cell_label as preset_cell_label;

use crate::Shell;
use crate::form::Field;
use crate::form::Form;
use crate::form::json_patch;
use crate::form::merge_diff;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
use crate::units::Units;
use crate::view3d::ViewState;
use crate::view3d::scene::Frame;
use crate::workspace::Selection;
use egui::Ui;
use pathcraft_engine::Diagnostic;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

/// The operation kind: the tag of `kind`.
pub(crate) fn op_kind(op: &Value) -> String {
    op["kind"]
        .as_object()
        .and_then(|m| m.keys().next().cloned())
        .or_else(|| op["kind"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The body a new operation of `kind` starts from: the format's defaults where a field shows
/// them (a switch shows false where its value is absent).
pub(crate) fn new_kind(kind: &str) -> Value {
    match kind {
        "waterline" => json!({ "flat_levels": true }),
        "adaptive" => json!({ "feed_modulation": true }),
        // A laser's power has no format default; half power is a starting value to adjust.
        "laser_line" | "laser_fill" => json!({ "power": 0.5 }),
        _ => json!({}),
    }
}

/// The linking a new operation of `kind` starts from where it differs from the format's
/// default: drop-cutter and waterline finishing stay down between nearby cuts, and a profile
/// between the levels of a closed loop (`keep_down`, D77), while the format's default stays
/// `full`: an operation that states no retract, in a job or added by `op.add`, keeps it.
pub(crate) fn new_linking(kind: &str) -> Option<Value> {
    matches!(kind, "dropcutter" | "waterline" | "profile")
        .then(|| json!({ "retract": "keep_down" }))
}

/// Whether an operation kind burns with a laser (`laser_line`, `laser_fill`, M5.13).
pub(crate) fn is_laser_kind(kind: &str) -> bool {
    matches!(kind, "laser_line" | "laser_fill")
}

/// The icon of an operation kind.
pub(crate) fn kind_icon(kind: &str) -> Icon {
    match kind {
        "facing" => Icon::Facing,
        "profile" => Icon::Profile,
        "pocket" => Icon::Pocket,
        "adaptive" => Icon::Adaptive,
        "chamfer" => Icon::Chamfer,
        "drill" => Icon::Drill,
        "thread" => Icon::Thread,
        "engrave" => Icon::Engrave,
        "zlevel" => Icon::ZLevel,
        "dropcutter" => Icon::Raster,
        "waterline" => Icon::Waterline,
        "vcarve" => Icon::Vcarve,
        "laser_line" => Icon::LaserLine,
        "laser_fill" => Icon::LaserFill,
        _ => Icon::Operation,
    }
}

/// The title of an operation kind's own group of fields: `pocket` gives "Pocket",
/// `dropcutter` "Raster finishing" (the label table, [`crate::labels::OP_KIND`]).
pub(crate) fn kind_title(kind: &str) -> String {
    crate::labels::op_kind(kind)
}

/// What engraved text is verified against, or why it cannot be, in a sentence (M2n.2, D75).
pub(crate) fn text_verified(v: pathcraft_engine::text::VerifiedAgainst) -> String {
    use pathcraft_engine::text::VerifiedAgainst;
    match v {
        VerifiedAgainst::VerifyPart(id) => {
            format!("Verified against part {id}, this setup's Verify against part")
        }
        VerifiedAgainst::OperationsPart(id) => {
            format!("Verified against part {id}, the 3D part this setup's operations machine")
        }
        VerifiedAgainst::Nothing => TEXT_NOT_VERIFIED.to_owned(),
    }
}

/// Why a setup's engraved text cannot be verified (D75): said in the editor, before Calculate
/// refuses the setup with the same reason.
pub(crate) const TEXT_NOT_VERIFIED: &str = "Cannot be verified yet, so Calculate writes no \
    G-code: engraved text is verified against a 3D model (STL, STEP or 3MF) of the engraved \
    shape. Import one and choose it as Verify against part in this setup's editor (Advanced \
    setup fields)";

/// Where an edit puts the value an editor edits, for checking the job as the edit would leave
/// it.
#[derive(Debug, Clone)]
pub(crate) enum Place {
    /// Replaces the value at this pointer.
    At(String),
    /// Appended to the array at this pointer (a new tool or setup).
    Append(String),
    /// A new operation appended to setup `n`; the engine names it by its kind when it has no
    /// id (`drill`, `drill-2`).
    NewOp(usize),
    /// No value of the job: the parameters of a command (the *Nest* editor's, M5.20,
    /// `crate::nest`), which the command checks itself. Leaving a field checks nothing against
    /// the job validator.
    Params,
}

/// A rename of an item by its editor (M2c.1): its kind as `job.references` and `job.rename`
/// name it, its old Name (id) and its new one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rename {
    pub kind: &'static str,
    pub from: String,
    pub to: String,
}

/// The kind of the item at `ptr` in the job (`/tools/0`, `/setups/1/operations/2`), as
/// `job.references` names it; `None` for any other place.
fn item_kind(ptr: &str) -> Option<&'static str> {
    let tokens: Vec<&str> = ptr.split('/').skip(1).collect();
    match tokens.as_slice() {
        ["tools", _] => Some("tool"),
        ["lasers", _] => Some("laser"),
        ["parts", _] => Some("part"),
        ["setups", _] => Some("setup"),
        ["setups", _, "operations", _] => Some("operation"),
        _ => None,
    }
}

/// How a material reads in a sentence: `aluminium`, `wood (oak)`.
pub(crate) fn material_text(m: &Value) -> String {
    match m {
        Value::String(s) => s.clone(),
        Value::Object(o) => o
            .iter()
            .next()
            .map(|(k, v)| match v {
                Value::Object(b) => match b.get("kind").and_then(Value::as_str) {
                    Some(kind) => format!("{k} ({kind})"),
                    None => k.clone(),
                },
                Value::String(s) => format!("{k} ({s})"),
                _ => k.clone(),
            })
            .unwrap_or_default(),
        // A feed preset without a material: the tool's default (M2h.1).
        Value::Null => fields::DEFAULT_PRESET.to_owned(),
        _ => String::new(),
    }
}

/// How a tool's feed preset was found for the stock's material (M2h.2), closest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MaterialMatch {
    /// The preset names the stock's material itself.
    Exact,
    /// The stock is a plastic or a wood of some kind, and the preset is one of the same class
    /// without a kind (any plastic, any wood).
    AnyKind,
    /// The preset is a plastic or a wood of another kind (or the stock has none): the closest
    /// the tool has, which the editor says.
    OtherKind,
}

/// Whether two materials, as JSON, are the same once read: a plastic's or a wood's absent
/// kind and a `null` one are the same, none (M2h.1; the lead's N1 on M2h.2).
pub(crate) fn same_material(a: &Value, b: &Value) -> bool {
    match (class_and_kind(a), class_and_kind(b)) {
        (Some(x), Some(y)) => x == y,
        (None, None) => a == b,
        _ => false,
    }
}

/// The class (`plastic`, `wood`) and the kind of a material that has a kind in the format.
fn class_and_kind(m: &Value) -> Option<(&str, Option<&str>)> {
    let o = m.as_object().filter(|o| o.len() == 1)?;
    let (class, inner) = o.iter().next()?;
    // An empty kind, as older files may hold, is no kind (the lead's N1 on #559).
    let kind = inner
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| !k.trim().is_empty());
    matches!(class.as_str(), "plastic" | "wood").then(|| (class.as_str(), kind))
}

/// A tool's feed preset for the stock's `material` (M2h.2), found by the closest material: the
/// preset for the material itself, else one of the same class (a plastic, a wood) without a
/// kind, else the first of the same class with any kind; never one of another class, and never
/// the tool's default (a preset without a material, M2h.3). One function serves the new
/// operation's defaults ([`tool_defaults`]) and the tool library's feeds (`library_feeds`).
pub(crate) fn preset_for_material<'a>(
    tool: &'a Value,
    material: &Value,
) -> Option<(&'a Value, MaterialMatch)> {
    let presets = tool["presets"].as_array()?;
    if material.is_null() {
        return None;
    }
    if let Some(p) = presets
        .iter()
        .find(|p| same_material(&p["material"], material))
    {
        return Some((p, MaterialMatch::Exact));
    }
    let (class, _) = class_and_kind(material)?;
    let same = |p: &&Value| class_and_kind(&p["material"]).is_some_and(|(c, _)| c == class);
    if let Some(p) = presets
        .iter()
        .filter(same)
        .find(|p| class_and_kind(&p["material"]).is_some_and(|(_, k)| k.is_none()))
    {
        return Some((p, MaterialMatch::AnyKind));
    }
    presets
        .iter()
        .find(same)
        .map(|p| (p, MaterialMatch::OtherKind))
}

/// What a new operation's empty fields are filled with from its tool's feed preset for the
/// stock's material (architecture §3: a tool library entry's `presets`): field key → value
/// text, and where they came from. Nothing when the tool has no preset for the material; no
/// value is ever made up.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Defaults {
    pub values: BTreeMap<String, String>,
    /// "from flat6's preset for aluminium".
    pub source: String,
    /// Why there are none, for a note over the editor.
    pub missing: Option<String>,
    /// Which preset was taken when it is not the stock material's own nor its class's
    /// (M2h.2), for a note over the editor.
    pub info: Option<String>,
    /// The keys among `values` that the preferences gave (M2i.11): what the tool's preset
    /// leaves empty, named [`crate::prefs::new_op::SOURCE`].
    pub from_prefs: std::collections::BTreeSet<String>,
}

/// The defaults for a new operation of `kind` with tool `tool` in setup `setup` of `job`.
#[cfg(test)]
pub(crate) fn preset_defaults(job: &Value, setup: usize, kind: &str, tool: &str) -> Defaults {
    tool_defaults(job, &[], setup, kind, tool)
}

/// [`preset_defaults`] for a tool choice (M2b.18): a tool of the job, or of the user's tool
/// `library` as the job would hold its copy.
pub(crate) fn tool_defaults(
    job: &Value,
    library: &[Value],
    setup: usize,
    kind: &str,
    tool: &str,
) -> Defaults {
    let material = &job["setups"][setup]["stock"]["material"];
    let Some(entry) = tool_choice::chosen_tool(job, library, tool) else {
        return Defaults::default();
    };
    let what = material_text(material);
    // A library tool by its name, not its choice value.
    let (tool, title) = match tool_choice::library_id(tool) {
        Some(id) => (format!("library tool {id}"), format!("Library tool {id}")),
        None => (tool.to_owned(), format!("Tool {tool}")),
    };
    // The preset by the closest material (M2h.2), else the tool's default (M2h.3).
    let found = preset_for_material(&entry, material)
        .map(|(p, how)| (p, Some(how)))
        .or_else(|| default_preset(&entry).map(|p| (p, None)));
    let Some((p, how)) = found else {
        return Defaults {
            missing: Some(format!(
                "{title} has no feed preset for {what}: type the feeds, or add a preset \
                 to the tool (tool library, Advanced) to have them filled in"
            )),
            ..Defaults::default()
        };
    };
    let values = preset_texts(p, kind, effective_d(&entry));
    // A demo preset (M2b.25) says so wherever its values are shown.
    let demo = if crate::tool_library::is_demo(p) {
        format!(" ({})", crate::tool_library::DEMO_NOTE)
    } else {
        String::new()
    };
    // The preset taken, by its own material: the stock's, the closest the tool has, or the
    // tool's default.
    let taken = material_text(&p["material"]);
    let info = (how == Some(MaterialMatch::OtherKind)).then(|| {
        let (class, kind) = class_and_kind(material).unwrap_or(("", None));
        let lacks = match kind {
            Some(_) => format!("for {what} nor for {class} of any kind"),
            None => format!("for {class} of any kind"),
        };
        format!(
            "{title} has no feed preset {lacks}: its preset for {taken} is taken, the closest \
             it has. Check the feeds, or add a preset for {what} to the tool"
        )
    });
    let source = match how {
        Some(_) => format!("from {tool}'s preset for {taken}{demo}"),
        None => format!("from {tool}'s default{demo}"),
    };
    Defaults {
        values,
        source,
        missing: None,
        info,
        ..Defaults::default()
    }
}

/// A tool entry's effective diameter: its measured one, else its cutter's.
fn effective_d(entry: &Value) -> Option<f64> {
    entry["tool"]["measured_d"]
        .as_f64()
        .or_else(|| entry["tool"]["cutter"]["d"].as_f64())
}

/// A tool's default preset: the one without a material (M2h.1; at most one, `Job::validate`).
pub(crate) fn default_preset(tool: &Value) -> Option<&Value> {
    tool["presets"]
        .as_array()?
        .iter()
        .find(|p| p.get("material").is_none_or(Value::is_null))
}

/// The form's keys a feed preset fills for an operation of `kind`, each with the preset's
/// member it comes from: the speed and feeds always; the step down for the clearing cuts
/// (facing, profile, pocket, adaptive clearing, Z-level roughing), the stepover for those that
/// take it as a fraction of the diameter (facing, pocket, Z-level roughing). Adaptive clearing's
/// stepover is bound to its engagement target (a straight pass must engage less than it), which
/// a preset's slotting or pocketing stepover does not know, so it keeps its own.
///
/// A preset's step down and stepover are a clearing cut's: how deep and how wide the tool
/// engages. A drill has neither and a raster no levels; the finishing operations (raster and
/// waterline) choose theirs for the scallop they leave (architecture §3), which a preset does
/// not give, so they take only its speed and feeds.
pub(crate) fn preset_keys(kind: &str) -> Vec<(String, &'static str)> {
    let mut keys: Vec<(String, &'static str)> = vec![
        ("/feeds/rpm".to_owned(), "rpm"),
        ("/feeds/cut".to_owned(), "cut"),
        ("/feeds/plunge".to_owned(), "plunge"),
    ];
    if matches!(
        kind,
        "facing" | "profile" | "pocket" | "adaptive" | "zlevel"
    ) {
        keys.push(("/heights/step_down".to_owned(), "step_down"));
    }
    if matches!(kind, "facing" | "pocket" | "zlevel") {
        keys.push((format!("/kind/{kind}/stepover"), "step_over"));
    }
    keys
}

/// The texts the feed preset `p` gives the form of an operation of `kind` whose tool has the
/// effective diameter `d` ([`preset_keys`]): field key → value text, as the form shows a
/// number ([`mm`]). The preset's stepover is in mm; facing, pocket and Z-level roughing take
/// a fraction of the diameter, so without a diameter there is none.
pub(crate) fn preset_texts(p: &Value, kind: &str, d: Option<f64>) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for (key, member) in preset_keys(kind) {
        let Some(v) = p[member].as_f64().filter(|v| v.is_finite()) else {
            continue;
        };
        let text = if member == "step_over" {
            match d.filter(|d| *d > 0.0) {
                Some(d) => mm(v / d),
                None => continue,
            }
        } else {
            mm(v)
        };
        values.insert(key, text);
    }
    values
}

/// Fills a new operation's form from the preset of the tool chosen in it, again whenever the
/// user picks another tool: a field still empty or still holding the previous tool's value
/// takes the new one (or is emptied when the new tool has none); a value the user typed stays.
/// `prefs` gives the preferences' values for that tool (M2i.11), taken where the preset gives
/// none: the preset is the more particular, for the stock's material.
pub(crate) fn follow_tool(
    form: &mut Form,
    job: &Value,
    library: &[Value],
    setup: usize,
    kind: &str,
    prefs: &dyn Fn(&str) -> BTreeMap<String, String>,
) -> Defaults {
    let tool = form.values.get("/tool").cloned().unwrap_or_default();
    let mut new = tool_defaults(job, library, setup, kind, &tool);
    for (key, value) in prefs(&tool) {
        if !new.values.contains_key(&key) {
            new.values.insert(key.clone(), value);
            new.from_prefs.insert(key);
        }
    }
    if form.sources_for.as_deref() == Some(tool.as_str()) {
        return new;
    }
    let mut keys: Vec<String> = form.sources.keys().cloned().collect();
    keys.extend(new.values.keys().cloned());
    for key in keys {
        let current = form.values.get(&key).map(|s| s.trim().to_owned());
        let previous = form.sources.get(&key).map(|(v, _)| v.clone());
        // The entry loads as the format's first variant (plunge), never empty: as loaded, it is
        // as untouched as an empty field, so the helix a new operation starts with replaces it.
        let as_loaded = key.starts_with("/linking/entry")
            && current.as_deref() == form.loaded.get(&key).map(|s| s.trim());
        let untouched = as_loaded
            || current
                .as_deref()
                .is_none_or(|c| c.is_empty() || Some(c) == previous.as_deref());
        if untouched {
            // A preset's value is the form's starting value, no unsaved change (M2b.20), shown
            // in the form's units and written exactly as the preset's text reads (M2c.5).
            let value = new.values.get(&key).cloned().unwrap_or_default();
            form.set_loaded_mm(&key, &value);
        }
    }
    // The values as the fields show them.
    form.sources = new
        .values
        .iter()
        .map(|(k, v)| {
            let shown = form.shown_of(k, v).unwrap_or_else(|| v.clone());
            // The entry the closure gives is the helix a new pocket or roughing starts with
            // (the preferences' entry goes into the template, never through it).
            let source = if new.from_prefs.contains(k) && k.starts_with("/linking/entry") {
                crate::prefs::new_op::HELIX_SOURCE.to_owned()
            } else if new.from_prefs.contains(k) {
                crate::prefs::new_op::SOURCE.to_owned()
            } else {
                new.source.clone()
            };
            (k.clone(), (shown, source))
        })
        .collect();
    form.sources_for = Some(tool);
    new
}

/// Whether `form`'s entry is the helix a new operation starts with, untouched: every entry field
/// the default filled ([`crate::prefs::new_op::HELIX_SOURCE`]) still holds its value.
fn holds_default_helix(form: &Form) -> bool {
    let filled: Vec<(&String, &String)> = form
        .sources
        .iter()
        .filter(|(k, (_, s))| {
            k.starts_with("/linking/entry") && s == crate::prefs::new_op::HELIX_SOURCE
        })
        .map(|(k, (v, _))| (k, v))
        .collect();
    !filled.is_empty()
        && filled
            .iter()
            .all(|(k, v)| form.values.get(*k).map(|x| x.trim()) == Some(v.trim()))
}

/// [`Shell::form_mut`] over the forms alone, so the rest of the shell stays free to borrow.
/// A form loads again when its source changed, and in the display units `units` when it was
/// loaded in others and has no edits (the units do not change while it has some, M2c.5).
fn form_in<'a>(
    forms: &'a mut BTreeMap<String, Form>,
    key: &str,
    source: &Value,
    fields: &[Field],
    units: Units,
) -> &'a mut Form {
    let form = forms
        .entry(key.to_owned())
        .or_insert_with(|| Form::load_in(fields, source, units));
    if form.source != *source || (form.units != units && !form.changed()) {
        *form = Form::load_in(fields, source, units);
    }
    form
}

impl Shell {
    /// Form `key` over `source`: the one kept, or a new one loaded from `source` when there is
    /// none or the source changed (an undo, another command).
    pub(crate) fn form_mut(&mut self, key: &str, source: &Value, fields: &[Field]) -> &mut Form {
        let units = self.units();
        form_in(&mut self.ws.forms, key, source, fields, units)
    }

    /// Draws the editor of an existing item: form `key` over `source` (the value at `place` in
    /// the job) and its footer with the apply button, *Reset all* and *Close* (M2g.5). Returns
    /// the edited value when the user applied it and every field read as its type; otherwise
    /// the problems are shown beside the fields.
    pub(crate) fn form_ui(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
        place: &Place,
        apply: &str,
    ) -> Option<Value> {
        self.form_ui_with(ui, key, source, fields, place, apply, None)
            .0
    }

    /// [`Shell::form_ui`], or with `close` the editor of a new item: its *Close* is named
    /// `close` and the second value says whether it closed (the caller drops its form and
    /// closes the editor).
    ///
    /// The footer (M2b.20, M2g.5) holds *Apply* (a new item's *Add*), *Reset all* and *Close*
    /// under a line that says whether the form has unsaved changes; an existing item is deleted
    /// by the bin on its row in the job tree (D62, M2f.2), never here. It stays at the bottom of
    /// the panel's view while the form runs on below it ([`footer_ui`]).
    ///
    /// * *Reset all* puts every field back to its last applied value (a new item's to the
    ///   values it starts with) and keeps the editor open; it runs no command. Each changed
    ///   field also has a reset arrow of its own ([`crate::form`]).
    /// * *Close* closes the editor: an existing item's selects nothing, a new item's drops it.
    ///   With changes not applied yet it asks first ([`close_prompt_ui`]): *Apply* (*Add*)
    ///   applies them and closes the editor once the apply went through (a refused one keeps
    ///   it open, the problems beside the fields), *Discard* drops them and closes it, *Keep
    ///   editing* (or Escape, or a click beside the prompt) goes back to the fields. The
    ///   prompt's *Apply* is the footer's own action under the same name, so it runs the same
    ///   commands. The job's own editor, shown while nothing is selected, has nothing to close
    ///   to and no *Close*.
    ///
    /// Leaving a field (a text field losing its focus, a choice or a switch changed) checks the
    /// values once per change ([`Shell::check_on_leave`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn form_ui_with(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
        place: &Place,
        apply: &str,
        close: Option<&str>,
    ) -> (Option<Value>, bool) {
        let new = close.is_some();
        let close_name = close.map_or_else(|| close_label(apply), str::to_owned);
        // An editor closes after its prompt's Apply once the apply went through: an existing
        // item's form loaded again from the job as applied, a new item's dropped by its caller
        // once it was added (the editor now shows the item added).
        let pass = ui.ctx().cumulative_pass_nr();
        if let Some((after, at)) = self.ws.close_after.clone() {
            let units = self.units();
            if pass > at.saturating_add(3) {
                self.ws.close_after = None;
            } else if after == key {
                self.ws.close_after = None;
                let form = form_in(&mut self.ws.forms, key, source, fields, units);
                if !form.changed() {
                    return self.close_editor(key, new);
                }
            } else if !self.ws.forms.contains_key(&after) {
                self.ws.close_after = None;
                self.select(Selection::None);
                return (None, false);
            }
        }
        // Click-to-locate from the Messages tab: the field this editor focuses and marks. It is
        // found as the validator's problems are (`Form::locate`, `Form::mark`), and a collapsed
        // "Advanced" section holding it opens as for them.
        let focus = self.ws.focus.take_if(|f| f.editor == key);
        let choosing = self.geometry_mode.as_ref().is_some_and(|m| m.form == key);
        let closable = new || self.ws.selection != Selection::None;
        let prompting = self.ws.close_prompt.as_deref() == Some(key);
        let busy = self.busy();
        let units = self.units();
        let form = form_in(&mut self.ws.forms, key, source, fields, units);
        if let Some(f) = focus {
            // A setup's node in the job tree only scrolls to its field (M2b.17).
            if f.reveal {
                form.reveal(&f.pointer);
            } else {
                form.locate(&f.pointer, &f.note);
            }
        }
        let top = ui.cursor().top();
        // A located field is centred in the view by the form itself.
        let locating = form.focus.is_some();
        form.ui(ui, key, fields);
        // *Select geometry* (M2d.1), the one button a form asks its editor for.
        let requested = form.requested.take();
        // Enter in one of the form's fields applies it (M2b.14).
        let drawn = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
        let entered = crate::shortcuts::enter_in(&mut self.basics.enter, ui, drawn);
        let changed = form.changed();
        let state = FooterState {
            changed,
            elsewhere: form.elsewhere,
            locating,
            choosing,
            prompting,
        };
        // An existing item is deleted in the job tree (D62, M2f.2), not in its editor.
        let buttons = FooterButtons {
            apply,
            close: &close_name,
            closable,
            new,
        };
        let mut clicked = footer_ui(ui, key, top, state, &buttons);
        // A field left while a long command runs is checked once it is done (M2e.8).
        let left = !busy && std::mem::take(&mut form.left);
        if requested.is_some() {
            self.start_geometry_mode(key);
            return (None, false);
        }
        if prompting {
            match close_prompt_ui(ui.ctx(), apply, &close_name) {
                Some(CloseAnswer::Apply) => {
                    self.ws.close_prompt = None;
                    self.ws.close_after = Some((key.to_owned(), pass));
                    clicked.apply = true;
                }
                Some(CloseAnswer::Discard) => {
                    self.ws.close_prompt = None;
                    return self.close_editor(key, new);
                }
                Some(CloseAnswer::Keep) => self.ws.close_prompt = None,
                None => {}
            }
        }
        if clicked.reset || clicked.close {
            // Choosing the operation's contours ends as Cancel (M2d.1).
            self.cancel_geometry_mode_of(key);
        }
        if clicked.close {
            if changed {
                self.ws.close_prompt = Some(key.to_owned());
                ui.ctx().request_repaint();
                return (None, false);
            }
            return self.close_editor(key, new);
        }
        let Some(form) = self.ws.forms.get_mut(key) else {
            return (None, false);
        };
        if clicked.reset {
            // Every field back to its last applied value, the editor open.
            form.reset_all();
            ui.ctx().request_repaint();
            return (None, false);
        }
        if !(clicked.apply || entered) {
            if left && form.values != form.checked {
                self.check_on_leave(key, fields, place);
            }
            return (None, false);
        }
        // The apply checks the values itself.
        form.checked = form.values.clone();
        self.msgs.begin(Scope::Edit(key.to_owned()));
        let built = form.build(fields);
        if built.is_none() {
            // One message per apply (E6 of the UI review): several fields are listed under one
            // summary, an empty required one as "Required: <its label>".
            let problems = form.problems.clone();
            let missing = form.missing.clone();
            let parent = if problems.len() > 1 {
                // The fields by name, so the summary says which even when its list is folded.
                let label = |(k, p): &(String, String)| match missing.get(k) {
                    Some(l) => l.clone(),
                    None => p.split_once(": ").map_or(p.as_str(), |(l, _)| l).to_owned(),
                };
                let (empty, unreadable): (Vec<_>, Vec<_>) =
                    problems.iter().partition(|(k, _)| missing.contains_key(k));
                let empty: Vec<String> = empty.into_iter().map(label).collect();
                let unreadable: Vec<String> = unreadable.into_iter().map(label).collect();
                let text = match (empty.len(), unreadable.len()) {
                    (n, 0) => format!(
                        "{n} required fields are empty: {}; nothing was sent",
                        empty.join(", ")
                    ),
                    (0, n) => format!(
                        "{n} fields do not read as their values: {}; nothing was sent",
                        unreadable.join(", ")
                    ),
                    (e, u) => format!(
                        "{e} required fields are empty ({}) and {u} do not read as their values \
                         ({}); nothing was sent",
                        empty.join(", "),
                        unreadable.join(", ")
                    ),
                };
                self.msgs
                    .push(Severity::Error, code::FIELDS_TO_FIX, text, None, None)
            } else {
                None
            };
            for (field, problem) in problems {
                self.msgs.field(
                    key,
                    &field,
                    format!("{problem}; nothing was sent (see the marked field)"),
                    missing.get(&field).map(String::as_str),
                    parent,
                );
            }
        }
        (built, false)
    }

    /// Closes editor `key` (M2g.5): a new item's is closed by its caller, which drops its form
    /// (the second value); an existing item's form is dropped here and nothing is selected.
    fn close_editor(&mut self, key: &str, new: bool) -> (Option<Value>, bool) {
        if self.ws.close_prompt.as_deref() == Some(key) {
            self.ws.close_prompt = None;
        }
        if new {
            return (None, true);
        }
        self.ws.forms.remove(key);
        self.select(Selection::None);
        (None, false)
    }

    /// The job as an edit would leave it, with `value` at `place`, and the pointer of `value`
    /// in it.
    ///
    /// A changed Name renames the item wherever the job names it (M2c.1), as the edit will.
    fn edited_job(&mut self, place: &Place, value: &Value) -> Option<(Value, String)> {
        if matches!(place, Place::Params) {
            return None;
        }
        let rename = self.rename_of(place, value);
        let references = match &rename {
            Some(r) => self.references(r),
            None => Vec::new(),
        };
        let mut job = self.ws.job.as_ref().map(|j| j.job.clone())?;
        if let Some(r) = &rename {
            for p in &references {
                if let Some(slot) = job.pointer_mut(p) {
                    *slot = Value::String(r.to.clone());
                }
            }
        }
        // An operation with a tool of the library (M2b.18): its copy is in the job too, as the
        // edit will add it.
        let resolved = match place {
            Place::NewOp(_) | Place::At(_) => {
                tool_choice::with_library_tool(&job, &self.offered_tools(), value)
                    .ok()
                    .flatten()
            }
            Place::Append(_) | Place::Params => None,
        };
        let value = match resolved {
            Some((op, entry)) => {
                if let Some(tools) = job.get_mut("tools").and_then(Value::as_array_mut) {
                    tools.push(entry);
                }
                op
            }
            None => value.clone(),
        };
        let value = &value;
        let base = match place {
            Place::At(ptr) => {
                if let Some(slot) = job.pointer_mut(ptr) {
                    *slot = value.clone();
                }
                ptr.clone()
            }
            Place::Append(ptr) => {
                // A list of the job that its file leaves out while it is empty (`lasers`).
                if job.pointer(ptr).is_none()
                    && let Some(key) = ptr.strip_prefix('/').filter(|k| !k.contains('/'))
                    && let Some(m) = job.as_object_mut()
                {
                    m.insert(key.to_owned(), Value::Array(Vec::new()));
                }
                match job.pointer_mut(ptr).and_then(Value::as_array_mut) {
                    Some(a) => {
                        a.push(value.clone());
                        format!("{ptr}/{}", a.len() - 1)
                    }
                    None => ptr.clone(),
                }
            }
            Place::NewOp(s) => {
                let mut op = value.clone();
                if op.get("id").is_none()
                    && let Some(m) = op.as_object_mut()
                {
                    // The id the engine picks.
                    let id = free_op_id(&job, value);
                    m.insert("id".into(), Value::String(id));
                }
                let ptr = format!("/setups/{s}/operations");
                // Where *Add* puts it: before the operation of its preset (a floor pocket
                // before its carving, where the format wants it), else at the end.
                let before = self.ws.new_op_preset.as_ref().map(|p| p.before.as_str());
                match job.pointer_mut(&ptr).and_then(Value::as_array_mut) {
                    Some(a) => {
                        let at = before
                            .and_then(|b| a.iter().position(|o| o["id"] == b))
                            .unwrap_or(a.len());
                        a.insert(at, op);
                        format!("{ptr}/{at}")
                    }
                    None => ptr,
                }
            }
            // A command's parameters put nothing into the job (returned above).
            Place::Params => return None,
        };
        Some((job, base))
    }

    /// Checks the values of form `key` when the user left one of its fields (M2b.20, review E4),
    /// before anything is applied, and sends no edit: a field that does not read as its type is
    /// marked once the user changed it (an empty field of a new item is not wrong yet), and once
    /// every field reads, `job.validate` runs on the job as the edit would leave it, the same
    /// check as *Apply*'s ([`Shell::validated`]), and each of its problems is marked beside its
    /// field. A problem elsewhere in the job is counted under the form; *Apply* lists it. The
    /// Messages tab is left to *Apply*; the command is in the Commands tab like every command.
    fn check_on_leave(&mut self, key: &str, fields: &[Field], place: &Place) {
        let Some(form) = self.ws.forms.get(key) else {
            return;
        };
        let mut probe = form.clone();
        let value = probe.build_all(fields);
        let unreadable = std::mem::take(&mut probe.errors);
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let mut elsewhere = 0;
        let validated = unreadable.is_empty();
        let edited = if validated {
            self.edited_job(place, &value)
        } else {
            None
        };
        let checked = match edited {
            Some((job, base)) => {
                self.ws.on_leave.push(self.log.len());
                Some((self.call("job.validate", json!({ "job": job })), base))
            }
            None => None,
        };
        if let Some((Err(e), base)) = checked {
            for (pointer, message) in validator_problems(&e) {
                let rel = pointer.as_deref().and_then(|p| inside(p, &base));
                match rel.and_then(|r| Some((probe.field_key(r)?, r))) {
                    Some((k, r)) => {
                        let message = probe.mark_text(r, &message);
                        let text = match found.remove(&k) {
                            Some(e) if e != message => format!("{e}; {message}"),
                            _ => message,
                        };
                        found.insert(k, text);
                    }
                    None => elsewhere += 1,
                }
            }
        }
        let Some(form) = self.ws.forms.get_mut(key) else {
            return;
        };
        for (k, e) in unreadable {
            if form.touched(&k) || form.errors.contains_key(&k) {
                found.insert(k, e);
            }
        }
        if !validated {
            // The validator could not run: its marks stay on the fields not changed since.
            for (k, e) in &form.errors {
                if form.values.get(k) == form.checked.get(k) && !found.contains_key(k) {
                    found.insert(k.clone(), e.clone());
                }
            }
            elsewhere = form.elsewhere;
        }
        form.errors = found;
        form.elsewhere = elsewhere;
        form.checked = form.values.clone();
    }

    /// Checks the job as an edit of form `key` would leave it, with `value` at `place`, with
    /// `job.validate`: the validator the engine runs on the edit itself. Each problem is marked
    /// beside the field it names and listed in the Messages tab, under one `invalid_job`
    /// message of the apply, with its place in the job; a marked one is linked to its field
    /// (so *Locate* goes to the mark), one the form has no field for is located in the job.
    /// `false` then, and the edit must not be sent.
    pub(crate) fn validated(
        &mut self,
        key: &str,
        fields: &[Field],
        place: &Place,
        value: &Value,
    ) -> bool {
        let Some((job, base)) = self.edited_job(place, value) else {
            return false;
        };
        self.validated_in(key, fields, job, &base)
    }

    /// [`Self::validated`] for the whole job `job` an edit would leave, its form's value at the
    /// pointer `base` (an edit that adds more than the form's item, M5.40's inlay).
    pub(crate) fn validated_in(
        &mut self,
        key: &str,
        fields: &[Field],
        job: Value,
        base: &str,
    ) -> bool {
        let e = match self.call("job.validate", json!({ "job": job })) {
            Ok(_) => return true,
            Err(e) => e,
        };
        let Some(form) = self.ws.forms.get_mut(key) else {
            // No form to mark (never the case for an editor's apply): the problems are listed
            // as the command returned them, never dropped.
            self.msgs.error(&e, "job.validate");
            return false;
        };
        form.elsewhere = 0;
        // Each problem with the field that shows it, if the form has one. A pointer into the
        // inline job (`/job/...`) becomes one into the job, as `job.edit` reports it, so that
        // the Messages tab locates it in the job's editors.
        let mut problems = Vec::new();
        for d in diagnostics(&e) {
            let pointer = job_pointer(&d);
            let message = problem_text(&d);
            let field = match pointer.as_deref().and_then(|p| inside(p, base)) {
                Some(rel) if form.mark(fields, rel, &message) => Some(rel.to_owned()),
                _ => None,
            };
            let mut d = d;
            if let Some(p) = pointer {
                d.location = Some(Location::Job {
                    pointer: p,
                    at: None,
                });
            }
            problems.push((d, field));
        }
        let marked = problems.iter().filter(|(_, f)| f.is_some()).count();
        let summary = Diagnostic::new(
            Severity::Error,
            &e.code,
            // In plain words (M2b.11): the command that found them is in the details.
            format!(
                "The job's validator found {}; nothing was sent{}",
                match problems.len() {
                    1 => "1 problem".to_owned(),
                    n => format!("{n} problems"),
                },
                match marked {
                    0 => "",
                    1 => " (see the marked field)",
                    _ => " (see the marked fields)",
                }
            ),
            None,
        );
        // The summary points nowhere itself: each problem under it locates its own place, and
        // locating the summary would put its text beside a field in place of the problem's.
        let parent = self.msgs.edit_problem(&summary, "job.validate", None, None);
        for (d, field) in &problems {
            let field = field.as_deref().map(|f| (key, f));
            self.msgs.edit_problem(d, "job.validate", parent, field);
        }
        false
    }

    /// The inspector: the properties of the selection.
    pub(crate) fn inspector_ui(&mut self, ui: &mut Ui) {
        // The heading and its collapse button are the panel's (`Shell::side_header`, M2b.9).
        // The Job's inspector (M2f.3) scrolls on its own: it opens at its top, not where the
        // last editor was scrolled to.
        let job = self.ws.selection == Selection::None;
        // Another node's editor opens at its top too (M2l.2: a new operation's opened where the
        // setup's editor had been scrolled to, its main section above the fold).
        let shown_id = egui::Id::unique("pathcraft_inspector_shows");
        let before: Option<Selection> = ui.data(|d| d.get_temp(shown_id));
        let other = before.as_ref() != Some(&self.ws.selection);
        if other {
            let shown = self.ws.selection.clone();
            ui.data_mut(|d| d.insert_temp(shown_id, shown));
        }
        let area = egui::ScrollArea::vertical()
            .id_salt(("inspector_scroll", job))
            .auto_shrink([false, false]);
        let area = if other && before.is_some() {
            area.vertical_scroll_offset(0.0)
        } else {
            area
        };
        area.show(ui, |ui| {
            // The 3D view's picks (M2b.6) first, above the node they point to.
            self.picks_ui(ui);
            // Any node of the job tree (M2b.17), with the editor that edits it.
            match self.ws.selection.clone() {
                // The Job: the job's own editor (M2c.9, M2f.3).
                Selection::None => self.job_inspector(ui),
                Selection::Machine => self.machine_editor(ui),
                Selection::Tools | Selection::ToolGroup(_) => self.tools_overview(ui),
                Selection::Tool(id) => self.tool_editor(ui, &id),
                Selection::NewTool => self.new_tool_editor(ui),
                Selection::Laser(id) => self.laser_editor(ui, &id),
                Selection::NewLaser => self.new_laser_editor(ui),
                Selection::Parts => self.parts_overview(ui),
                Selection::Part(id) => self.part_editor(ui, &id),
                Selection::Setup(id)
                | Selection::SetupItem(id, _)
                | Selection::Group(id, crate::workspace::SetupGroup::Properties) => {
                    self.setup_editor(ui, &id)
                }
                Selection::Group(id, crate::workspace::SetupGroup::Operations) => {
                    self.operations_overview(ui, &id)
                }
                Selection::NewSetup => self.new_setup_editor(ui),
                Selection::Op(id) => self.op_editor(ui, &id),
                Selection::NewOp(kind) => self.new_op_editor(ui, &kind),
                Selection::Nest(setup) => self.nest_editor(ui, &setup),
                Selection::NewInlay(pocket) => self.new_inlay_editor(ui, &pocket),
                Selection::Program(id) => self.program_inspector(ui, &id),
                // A placeholder of the tree (M2b.18): where its step is done.
                Selection::Todo(t) => self.todo_inspector(ui, &t),
            }
        });
    }

    /// What an operation of setup `s` of kind `kind` (as in the job file) with tool `tool` (a
    /// tool choice: the job's, or one of the user's library, M2b.18) shows besides itself.
    fn op_context(&self, s: usize, kind: &Value, tool: &str) -> OpContext {
        let Some(j) = &self.ws.job else {
            return OpContext::default();
        };
        let library = &self.offered_tools();
        let entry = tool_choice::chosen_tool(&j.job, library, tool);
        let tool_d = entry.as_ref().and_then(|t| {
            t["tool"]["measured_d"]
                .as_f64()
                .or_else(|| t["tool"]["cutter"]["d"].as_f64())
        });
        // The stock top in the workpiece frame, from the 3D view's scene of this setup.
        let setup_id = j.setups().get(s).and_then(|x| x["id"].as_str());
        let stock_top = match self.view.state() {
            ViewState::Ready(l)
                if Some(l.setup.as_str()) == setup_id && l.frame == Frame::Workpiece =>
            {
                l.stock.map(|b| b.max[2])
            }
            _ => None,
        };
        let (tools, tool_texts) = tool_choice::tool_choices(&j.job, library, kind, tool);
        // A setup held on a rotary axis: the index angle on its joint (M6.16).
        let index = j
            .setups()
            .get(s)
            .and_then(crate::rotary::setup_joint)
            .map(|name| {
                self.rotary_axes()
                    .joint(name)
                    .cloned()
                    .unwrap_or(crate::rotary::RotaryJoint {
                        name: name.to_owned(),
                        range_deg: None,
                        continuous: false,
                    })
            });
        let chip_load = Some(chip_load::row(chip_load::flutes_of(entry.as_ref())));
        OpContext {
            index,
            chip_load,
            tools,
            tool_texts,
            lasers: j.ids("lasers"),
            parts: j.ids("parts"),
            parts_3d: j.job["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| matches!(p["source"]["format"].as_str(), Some("stl" | "step" | "3mf")))
                .filter_map(|p| p["id"].as_str().map(str::to_owned))
                .collect(),
            tool_d,
            stock_top,
            units: self.units(),
            ..OpContext::default()
        }
    }

    /// The operation of form `key` (`op:<id>`, `new-op`) as its editor would apply it now:
    /// every field that reads written in, one that does not left as in the job (M2d.2, the
    /// cut region while choosing); its setup's id; and, for a tool of the user's library
    /// (M2b.18), the operation naming the tool's copy and that copy for the job's tools.
    /// `None` without the form or its setup.
    pub(crate) fn op_as_edited(&self, key: &str) -> Option<(Value, String, Vec<Value>)> {
        let form = self.ws.forms.get(key)?;
        let j = self.ws.job.as_ref()?;
        let s = match key.strip_prefix("op:") {
            Some(id) => j.find_op(id)?.0,
            None => self.setup_index()?,
        };
        let setup = j.setups().get(s)?["id"].as_str()?.to_owned();
        let kind = op_kind(&form.source);
        let tool = match form.values.get("/tool") {
            Some(t) => t.trim().to_owned(),
            None => form.source["tool"].as_str().unwrap_or_default().to_owned(),
        };
        let mut ctx = self.op_context(s, &form.source["kind"], &tool);
        self.choice_context(&mut ctx, key, &form.source);
        let mut fields = op_fields(&kind, &ctx);
        if key == "new-op" {
            fields::new_op_name(&mut fields);
        }
        let mut probe = form.clone();
        let mut op = probe.build_all(&fields);
        fields::drop_top_when_projected(&mut op);
        Some(
            match tool_choice::with_library_tool(&j.job, &self.offered_tools(), &op) {
                Ok(Some((op, entry))) => (op, setup, vec![entry]),
                // A library tool gone from the library: the engine names the missing tool.
                _ => (op, setup, Vec::new()),
            },
        )
    }

    /// What an operation's geometry selection shows besides the operation (M2d.1): its regions
    /// when it has them, and whether *Select geometry* can start for its form `key` over `op`.
    fn choice_context(&self, ctx: &mut OpContext, key: &str, op: &Value) {
        // A tool axis the index-angle field does not edit is kept as it is (rule 7).
        if ctx
            .index
            .as_ref()
            .is_some_and(|j| !crate::rotary::index_editable(op, &j.name))
        {
            ctx.index = None;
        }
        ctx.regions = op["geometry"]["select"].get("regions").is_some();
        ctx.reads_no_part =
            op["geometry"].get("text").is_some() || op["kind"]["pocket"].get("clears").is_some();
        ctx.choose = self.choose_why_not(key, op);
        // *Project onto* (M2m.4): its switch in the form, or the operation as saved.
        let kind = op_kind(op);
        let onto = format!("/kind/{kind}/onto#");
        ctx.projected = match self.ws.forms.get(key).filter(|f| f.source == *op) {
            Some(f) if f.values.contains_key(&onto) => {
                f.values.get(&onto).is_some_and(|v| v == "true")
            }
            _ => op["kind"][kind.as_str()]["onto"].is_object(),
        };
        ctx.saved_top = op["heights"]["top"].as_f64();
        ctx.solid = self.op_part_is_solid(key, op);
        if op_kind(op) == "engrave" {
            self.text_context(ctx, key, op);
        }
    }

    /// What an engraving's text shows besides the operation (M2n.2): the fonts the engine has
    /// built in, the operation's own font when it is none of them, and what the setup's text
    /// is verified against (D75), read by the engine from the job as it is without this
    /// operation, which as text names no part.
    fn text_context(&self, ctx: &mut OpContext, key: &str, op: &Value) {
        ctx.fonts = pathcraft_engine::bundled_fonts::stems()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if let Some(own) = op["geometry"]["text"]["font"].as_str()
            && !own.is_empty()
            && !ctx.fonts.iter().any(|f| f == own)
        {
            ctx.fonts.push(own.to_owned());
            ctx.font_texts
                .push((own.to_owned(), format!("{own} (not built in)")));
        }
        let Some(j) = &self.ws.job else { return };
        let mut job = j.job.clone();
        let setup = match key.strip_prefix("op:") {
            Some(id) => j.find_op(id).map(|(s, o)| {
                if let Some(ops) = job["setups"][s]["operations"].as_array_mut()
                    && o < ops.len()
                {
                    ops.remove(o);
                }
                s
            }),
            None => self.setup_index(),
        };
        let Some(s) = setup else { return };
        ctx.text_verified = pathcraft_engine::text::verified_against(&job, s).map(text_verified);
    }

    /// Whether the part operation `op` (form `key`) works on is a 3D part (M2m.2): the part
    /// chosen in its form, else the one it names, else the job's only part.
    fn op_part_is_solid(&self, key: &str, op: &Value) -> bool {
        let Some(j) = &self.ws.job else { return false };
        let chosen = self
            .ws
            .forms
            .get(key)
            .and_then(|f| f.values.get("/geometry/part"))
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .or_else(|| op["geometry"]["part"].as_str().map(str::to_owned));
        let parts = j.job["parts"].as_array().map_or(&[][..], Vec::as_slice);
        let part = match chosen {
            Some(id) => parts.iter().find(|p| p["id"] == id.as_str()),
            None => match parts {
                [only] => Some(only),
                _ => None,
            },
        };
        part.and_then(|p| p["source"]["format"].as_str())
            .is_some_and(|f| matches!(f, "stl" | "step" | "3mf"))
    }

    fn op_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some((s, o)) = j.find_op(id) else { return };
        let Some(op) = j.ops(s).get(o).cloned() else {
            return;
        };
        let kind = op_kind(&op);
        let key = format!("op:{id}");
        // On a setup held on a rotary axis the form shows the index angle (M6.16): 0° for an
        // operation without one, which stands at 0° there.
        let joint = j
            .setups()
            .get(s)
            .and_then(crate::rotary::setup_joint)
            .map(str::to_owned);
        let shown = joint
            .as_deref()
            .map_or_else(|| op.clone(), |jn| crate::rotary::shown_op(&op, jn));
        editor_heading(
            ui,
            kind_icon(&kind),
            &format!("Operation {}", crate::labels::op_name(id, &kind)),
        );
        // Switched off by *Replace file…* (D169): why, and what to do, while it stays so.
        if let Some(why) = self.lost_selection_note(id, &op) {
            theme::status(ui, theme::Severity::Warning, why);
        }
        // The *In program* switch and the status are on the operation's row in the job tree,
        // which is always in view (the owner's testing), not here.
        // In words, display only (rule 7: the value is the operation's, never assumed).
        theme::hint(
            ui,
            format!(
                "Tool axis: {}",
                crate::labels::tool_axis(op.get("tool_axis"))
            ),
        )
        .on_hover_text(format!(
            "The direction the tool points along, from the operation's tool_axis: {}",
            serde_json::to_string(&op["tool_axis"]).unwrap_or_default()
        ));
        // The slope range it finishes (M2g.8), as its row in the job tree says it; the
        // switch and the two ends are the Slope limit fields below.
        if let Some(range) = crate::labels::slope_range(&op) {
            theme::hint(ui, format!("{SLOPES}: {range}")).on_hover_text(
                "Finishes only where the part's slope lies in this range (the Slope limit \
                 fields); 0° is a floor, 90° a wall",
            );
        }
        ui.add_space(theme::space::XS);
        let mut ctx = self.op_context(s, &op["kind"], op["tool"].as_str().unwrap_or_default());
        self.choice_context(&mut ctx, &key, &shown);
        // The feeds against the tool's library preset (M2d.9): a row of buttons under them.
        let fields = op_fields(&kind, &ctx);
        let feeds = self.library_feeds_of(&key, s, &kind, &shown, &fields);
        ctx.library_feeds = feeds
            .as_ref()
            .map(|f| library_feeds::feeds_row(f, self.library_kept(), self.units()));
        // A flat-bottom carving's floor pockets (M5.8), from the carving as saved.
        let job = self
            .ws
            .job
            .as_ref()
            .map(|j| j.job.clone())
            .unwrap_or_default();
        let floor = (kind == "vcarve").then(|| floor_clearing::floor_of(&job, &op, ctx.stock_top));
        ctx.floor_clearing = floor
            .as_ref()
            .map(|f| floor_clearing::row(&job, s, o, f, self.units()));
        // An inlay (M5.40): a plug's row of what it shares with its pocket, whose bit is its
        // only tool; else a carving's *Inlay* row, the plug's form behind its button.
        let plug = crate::inlay::plug_of(&job, &op);
        if kind == "vcarve" {
            match &plug {
                Some((of, pocket)) => {
                    let depths = self.plug_depths(&job, of, &op);
                    ctx.plug = Some(crate::inlay::plug_row(of, pocket, depths));
                    if let Some(bit) = pocket["tool"].as_str() {
                        ctx.tools = vec![bit.to_owned()];
                        ctx.tool_texts.clear();
                    }
                }
                None => ctx.inlay = Some(crate::inlay::pocket_row(&job, id)),
            }
        }
        // A pocket linked to its carving (M2n.5): the row of what it takes from it.
        let carving = floor_clearing::clears(&op).map(str::to_owned);
        if let Some(c) = &carving {
            ctx.follows = Some(floor_clearing::follows_row(&job, c, true));
        }
        let fields = op_fields(&kind, &ctx);
        let place = Place::At(format!("/setups/{s}/operations/{o}"));
        let built = self.form_ui(ui, &key, &shown, &fields, &place, "Apply operation");
        let pressed = self.ws.forms.get_mut(&key).and_then(|f| f.pressed.take());
        match (pressed.as_deref(), &floor) {
            (Some(p @ (floor_clearing::CLEARING | floor_clearing::CORNERS)), Some(Ok(_))) => {
                let rest = p == floor_clearing::CORNERS;
                if let Some(preset) = self.floor_pocket(&job, s, o, &op, rest) {
                    self.ws.forms.remove("new-op");
                    self.select(Selection::NewOp(preset.kind.clone()));
                    self.ws.new_op_preset = Some(preset);
                }
                return;
            }
            (Some(crate::inlay::MAKE_PLUG), _) => {
                self.ws.forms.remove(inlay_form::KEY);
                self.select(Selection::NewInlay(id.to_owned()));
                return;
            }
            (Some(floor_clearing::SHOW_CARVING), _) => {
                if let Some(c) = carving {
                    self.select(Selection::Op(c));
                }
                return;
            }
            (Some(crate::inlay::SHOW_POCKET), _) => {
                if let Some((of, _)) = plug {
                    self.select(Selection::Op(of));
                }
                return;
            }
            (Some(chip_load::OPEN), _) => {
                let flutes = self.chip_load_flutes(&key);
                self.chip_load_pressed(&key, flutes);
            }
            (Some(p), _) => self.library_feeds_pressed(&key, p, feeds.as_ref()),
            (None, _) => {}
        }
        let Some(mut new) = built else {
            return;
        };
        fields::drop_top_when_projected(&mut new);
        if let Some(jn) = &joint {
            crate::rotary::keep_axis(&op, &mut new, jn);
        }
        // A pocket's plugs cut with its V-bit (M5.40): a new bit is theirs too, in the same
        // edit.
        let plugs = match plug {
            None if kind == "vcarve" => crate::inlay::plug_tools(&job, id),
            _ => Vec::new(),
        };
        if new["tool"] != op["tool"] && !plugs.is_empty() {
            self.apply_with_plugs(&key, &fields, &place, &op, &new, &plugs);
            return;
        }
        // A tool of the library: copied into the job with the change, in one edit (M2b.18).
        if tool_choice::library_id(new["tool"].as_str().unwrap_or_default()).is_some() {
            if !self.validated(&key, &fields, &place, &new) {
                return;
            }
            let Some((changed, entry, copied)) = self.library_tool_of(&new) else {
                return;
            };
            let ptr = format!("/setups/{s}/operations/{o}");
            let named = self.names_library_of(&entry);
            let mut patch = vec![json!({ "op": "add", "path": "/tools/-", "value": entry })];
            patch.extend(named);
            patch.extend(json_patch(&ptr, &op, &changed));
            let summary = format!("change {id}, with {copied}");
            let rename = self.rename_of(&place, &changed);
            patch.extend(self.renamed_links(rename.as_ref()));
            self.edit_renaming(
                "job.edit",
                json!({ "patch": patch, "summary": summary }),
                rename,
            );
            return;
        }
        // A new Name is one more change of the operation (M2c.1); the selection follows it.
        // Where a pocket clearing its floor or its plug names it (D79), they take the new Name
        // in the same edit.
        match merge_diff(&op, &new) {
            Some(changes) => {
                if self.validated(&key, &fields, &place, &new) {
                    let rename = self.rename_of(&place, &new);
                    let links = self.renamed_links(rename.as_ref());
                    if links.is_empty() {
                        self.edit_renaming(
                            "op.update",
                            json!({ "id": id, "changes": changes }),
                            rename,
                        );
                    } else {
                        let ptr = format!("/setups/{s}/operations/{o}");
                        let mut patch = json_patch(&ptr, &op, &new);
                        patch.extend(links);
                        let summary = format!("change {id}, renamed");
                        self.edit_renaming(
                            "job.edit",
                            json!({ "patch": patch, "summary": summary }),
                            rename,
                        );
                    }
                }
            }
            None => self.nothing_changed(&key, &fields, &shown),
        }
    }

    /// The floor depth of the inlay pocket `of` and the start depth of its plug `plug`, as
    /// text, where the job gives them.
    fn plug_depths(&self, job: &Value, of: &str, plug: &Value) -> Option<(String, String)> {
        let df = crate::inlay::floor_depth(job, of)?;
        let gap = plug["kind"]["vcarve"]["inlay"]["glue_gap"].as_f64()?;
        let units = self.units();
        Some((units.len(df), units.len(df - gap)))
    }

    /// The change of the inlay pocket `op` to `new`, whose V-bit differs, applied with its
    /// plugs' `tool` (the pointers `plugs`) set to the new bit, in one `job.edit`: one undo
    /// step, checked as a whole by `job.validate` first. A tool of the library is copied in
    /// (M2b.18) and a new Name renames what names the pocket, as the other applies do.
    fn apply_with_plugs(
        &mut self,
        key: &str,
        fields: &[Field],
        place: &Place,
        op: &Value,
        new: &Value,
        plugs: &[String],
    ) {
        let Place::At(ptr) = place else { return };
        let Some((mut after, base)) = self.edited_job(place, new) else {
            return;
        };
        let bit = after
            .pointer(&format!("{base}/tool"))
            .cloned()
            .unwrap_or(Value::Null);
        for p in plugs {
            if let Some(slot) = after.pointer_mut(p) {
                *slot = bit.clone();
            }
        }
        if !self.validated_in(key, fields, after, &base) {
            return;
        }
        let mut patch = Vec::new();
        let mut changed = new.clone();
        if tool_choice::library_id(new["tool"].as_str().unwrap_or_default()).is_some() {
            let Some((c, entry, _)) = self.library_tool_of(new) else {
                return;
            };
            changed = c;
            let named = self.names_library_of(&entry);
            patch.push(json!({ "op": "add", "path": "/tools/-", "value": entry }));
            patch.extend(named);
        }
        let rename = self.rename_of(place, &changed);
        if let Some(r) = &rename {
            for p in self.references(r) {
                patch.push(json!({ "op": "replace", "path": p, "value": r.to }));
            }
        }
        patch.extend(json_patch(ptr, op, &changed));
        for p in plugs {
            patch.push(json!({ "op": "replace", "path": p, "value": changed["tool"] }));
        }
        let id = op["id"].as_str().unwrap_or_default();
        let summary = match plugs.len() {
            1 => format!("change {id}, with its plug's V-bit"),
            n => format!("change {id}, with its {n} plugs' V-bit"),
        };
        self.edit_renaming(
            "job.edit",
            json!({ "patch": patch, "summary": summary }),
            rename,
        );
    }

    /// The floor pocket of the carving `op` (operation `o` of setup `s` of `job`: flat-bottom,
    /// or an inlay's plug) whose button was pressed (`rest`: the corners'), linked to it, with
    /// its tool and its place (`floor_clearing`). The clearing pocket takes the largest flat end
    /// mill for which `op.region`, asked for the linked pocket in its place, reports no region
    /// narrower than the tool plus the allowance (a narrow neck inside a region is not checked
    /// here: the carving warns about the floor it leaves when it is calculated). `None` when
    /// nothing opens, each time with a message saying why (rule 2); an engine error is shown as
    /// itself.
    fn floor_pocket(
        &mut self,
        job: &Value,
        s: usize,
        o: usize,
        op: &Value,
        rest: bool,
    ) -> Option<floor_clearing::NewOpPreset> {
        let id = op["id"].as_str().unwrap_or_default().to_owned();
        let ops = job["setups"][s]["operations"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let setup = job["setups"][s]["id"].as_str().map(str::to_owned);
        let (Some(before), Some(setup)) = (floor_clearing::place_before(&ops, o, rest), setup)
        else {
            self.floor_pocket_refused(&format!(
                "the carving {id} is no longer where its editor found it in the job"
            ));
            return None;
        };
        if rest {
            return match floor_clearing::corner_tool(job, &ops, o) {
                Ok(tool) => Some(floor_clearing::pocket_preset(&id, &tool, true, before)),
                Err(why) => {
                    self.floor_pocket_refused(&why);
                    None
                }
            };
        }
        let tools = match floor_clearing::clearing_tools(job) {
            Ok(t) => t,
            Err(why) => {
                self.floor_pocket_refused(&why);
                return None;
            }
        };
        let mut narrow = String::new();
        for tool in tools {
            let preset = floor_clearing::pocket_preset(&id, &tool, false, before.clone());
            // The carving's feeds stand in for the pocket's: the area does not depend on them.
            let mut probe = preset.template.clone();
            probe["feeds"] = op["feeds"].clone();
            let params = json!({
                "session": true, "setup": setup, "op": probe, "before": before
            });
            match self.call(crate::actions::CUT_REGION, params) {
                Ok(v) => {
                    // Only a region the pocket leaves uncut counts; a warning of the part's
                    // import, or any other, says nothing about this tool.
                    match floor_clearing::uncut_region(&v) {
                        None => return Some(preset),
                        Some(w) => narrow = format!("{tool}: {w}"),
                    }
                }
                Err(e) => {
                    self.msgs.error(&e, crate::actions::CUT_REGION);
                    return None;
                }
            }
        }
        self.msgs.push(
            Severity::Error,
            code::NO_FLOOR_TOOL,
            format!(
                "No flat end mill of the job clears the floor of {id}: with the smallest, a \
                 region of the drawing is narrower than the tool plus the allowance ({narrow}); \
                 nothing was opened"
            ),
            None,
            None,
        );
        None
    }

    /// Why a floor pocket button opened nothing, in the Messages tab.
    fn floor_pocket_refused(&mut self, why: &str) {
        self.msgs.push(
            Severity::Error,
            code::NO_FLOOR_TOOL,
            format!("No floor pocket opened: {why}"),
            None,
            None,
        );
    }

    /// A new operation: its form starts from the kind's defaults, the job's first tool the kind
    /// plans with and that tool's preset for the stock's material, if it has one ([`follow_tool`]); feeds are
    /// never made up. A job without tools starts with none chosen: a tool of the user's library
    /// is the user's choice, never taken for granted (M2b.18).
    fn new_op_editor(&mut self, ui: &mut Ui, kind: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(s) = self.setup_index() else {
            ui.weak("Choose the stock and origin first");
            return;
        };
        let setup_id = self.setup.clone().unwrap_or_default();
        let job = j.job.clone();
        // A tool comes from the job or from the user's library (M2b.18); a laser operation's
        // from the job's lasers (M5.13).
        let laser = is_laser_kind(kind);
        let no_tools = if laser {
            j.ids("lasers").is_empty()
        } else {
            j.ids("tools").is_empty() && self.offered_tools().is_empty()
        };
        // A preset's operation (M5.8, `floor_clearing`) starts from its own value and goes
        // before the operation it was made for.
        let preset = self
            .ws
            .new_op_preset
            .clone()
            .filter(|p| p.kind == kind && j.find_op(&p.before).is_some());
        let tool = match &preset {
            Some(p) => p.template["tool"].clone(),
            None if laser => job["lasers"]
                .get(0)
                .map_or(Value::Null, |t| t["id"].clone()),
            // The job's first tool the operation plans with (M2l.7); none chosen without one.
            None => {
                let new = json!({ kind: new_kind(kind) });
                job["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|t| pathcraft_engine::commands::tools::operation_takes_tool(&new, t))
                    .map_or(Value::Null, |t| t["id"].clone())
            }
        };
        // The stock top in the setup's workpiece frame (for a new isolation's depth, M5.9),
        // from the job, not the 3D view's scene, which may still show an earlier stock.
        let stock_top = job["setups"]
            .get(s)
            .and_then(crate::pcb::stock_top_in_workpiece);
        let mut template = match &preset {
            Some(p) => p.template.clone(),
            None => {
                let mut t = json!({
                    "enabled": true,
                    "tool": tool,
                    "kind": { kind: new_kind(kind) },
                    // A laser has no spindle speed: `rpm` 0, which its form does not show.
                    "feeds": if laser { json!({ "rpm": 0 }) } else { json!({}) },
                });
                if let Some(linking) = new_linking(kind) {
                    t["linking"] = linking;
                }
                // On a setup held on a rotary axis a new operation starts at 0° (M6.16).
                if let Some(jn) = job["setups"].get(s).and_then(crate::rotary::setup_joint) {
                    t["tool_axis"] = crate::rotary::indexed_axis(jn, 0.0);
                }
                t
            }
        };
        // On a PCB stock whose copper the board preset gave (M5.9), a new profile isolates:
        // its passes and a bottom through the copper, in its fields to change.
        let pcb = (kind == "profile" && preset.is_none())
            .then(|| {
                let material = &job["setups"].get(s)?["stock"]["material"];
                crate::pcb::profile_template(material, self.pcb_copper(), stock_top)
            })
            .flatten();
        if let Some((profile, heights)) = &pcb {
            template["kind"]["profile"] = profile.clone();
            if let Some(h) = heights {
                template["heights"] = h.clone();
            }
        }
        // The preferences' defaults of a new operation (M2i.11, D120), where its form has
        // their fields; a preset's operation starts from its own value alone.
        let filled = match &preset {
            Some(_) => BTreeMap::new(),
            None => {
                let ctx = self.op_context(s, &template["kind"], tool.as_str().unwrap_or_default());
                let probe = op_fields(kind, &ctx);
                let mut ptrs = std::collections::BTreeSet::new();
                crate::form::walk(&probe, false, &mut |f, _| {
                    ptrs.insert(f.ptr.clone());
                });
                let defaults = self.prefs().new_op;
                defaults.apply(&mut template, kind, &|p| ptrs.contains(p))
            }
        };
        // The setup it goes into only once there are two (M2c.10).
        let heading = if self.quiet_setup() {
            format!("New operation · {}", crate::labels::op_kind(kind))
        } else {
            format!(
                "New operation · {} · setup {setup_id}",
                crate::labels::op_kind(kind)
            )
        };
        editor_heading(ui, kind_icon(kind), &heading);
        if let (Some((_, heights)), Some(copper)) = (&pcb, self.pcb_copper()) {
            let depth = match heights {
                Some(_) => format!(
                    "{} mm deep through the {copper} mm copper",
                    crate::pcb::isolation_depth(copper)
                ),
                None => "set the bottom (the stock top is not known yet)".to_owned(),
            };
            theme::hint(
                ui,
                format!(
                    "PCB board: isolation passes, {depth} (untick Isolation for the board's \
                     outline)"
                ),
            );
        }
        if let Some(p) = &preset {
            theme::status(
                ui,
                theme::Severity::Info,
                format!(
                    "Clears the floor of {}, which reads what it leaves: Add puts it before {}",
                    floor_clearing::clears(&p.template).unwrap_or(&p.before),
                    p.before
                ),
            );
        }
        if no_tools && laser && self.machine_has_laser() {
            theme::status(
                ui,
                theme::Severity::Warning,
                "No laser to choose: the job has none. Add laser head makes one (its spot diameter \
                 and focus distance) or copies one from your tool library.",
            );
            if ui
                .add(ActionButton::new(lasers::ADD_LASER).icon(Icon::LaserLine))
                .on_hover_text("Opens the editor of a new laser of the job (runs nothing itself)")
                .clicked()
            {
                self.open_new_laser();
                return;
            }
        } else if no_tools && laser {
            theme::status(
                ui,
                theme::Severity::Warning,
                "No laser to choose: the job has none, and its machine has no laser head. \
                 Choose a machine whose definition has a `laser` (Machine in the job tree), \
                 then Add laser head under Tools.",
            );
        } else if no_tools {
            theme::status(
                ui,
                theme::Severity::Warning,
                "No tool to choose: the job has none and your tool library (under Tools in the \
                 job tree) is empty. Add tool (Job tab) makes one; Save to library keeps it \
                 there for other jobs.",
            );
        }
        // The operation's tool, as chosen in the form so far.
        let chosen = self
            .ws
            .forms
            .get("new-op")
            .filter(|f| f.source == template)
            .and_then(|f| f.values.get("/tool").cloned())
            .unwrap_or_else(|| tool.as_str().unwrap_or_default().to_owned());
        let mut ctx = self.op_context(s, &template["kind"], &chosen);
        self.choice_context(&mut ctx, "new-op", &template);
        // A floor pocket is linked to its carving (M2n.5): no geometry or floor of its own.
        if let Some(c) = floor_clearing::clears(&template) {
            ctx.follows = Some(floor_clearing::follows_row(&job, c, false));
        }
        let mut fields = op_fields(kind, &ctx);
        // A new operation's name may be left empty: the engine gives it the first free one.
        fields::new_op_name(&mut fields);
        let library = self.offered_tools();
        let op_defaults = match &preset {
            Some(_) => crate::prefs::new_op::OpDefaults::default(),
            None => self.prefs().new_op,
        };
        let prefs = |tool: &str| {
            let entry = tool_choice::chosen_tool(&job, &library, tool);
            let d = entry.as_ref().and_then(effective_d);
            let mut out = op_defaults.stepover_for(kind, d);
            // The helix a new pocket or roughing starts with (D155, D164), unless the
            // preferences name an entry or a preset set one.
            if op_defaults.entry.is_none() && preset.is_none() {
                out.extend(crate::prefs::new_op::default_helix_texts(
                    kind,
                    entry.as_ref(),
                ));
            }
            out
        };
        let form = self.form_mut("new-op", &template, &fields);
        let defaults = follow_tool(form, &job, &library, s, kind, &prefs);
        // Where the preferences filled a field, the line under it says so while it keeps the
        // value.
        for key in filled.keys() {
            if !form.sources.contains_key(key)
                && let Some(v) = form.loaded.get(key).cloned()
            {
                form.sources
                    .insert(key.clone(), (v, crate::prefs::new_op::SOURCE.to_owned()));
            }
        }
        for note in [&defaults.missing, &defaults.info].into_iter().flatten() {
            theme::status(ui, theme::Severity::Info, note);
        }
        ui.add_space(theme::space::XS);
        let (built, cancel) = self.form_ui_with(
            ui,
            "new-op",
            &template,
            &fields,
            &Place::NewOp(s),
            "Add the operation",
            Some("Close new operation"),
        );
        if cancel {
            self.ws.selection = Selection::None;
            self.ws.forms.remove("new-op");
            self.ws.new_op_preset = None;
            return;
        }
        if let Some(form) = self.ws.forms.get_mut("new-op")
            && form.pressed.as_deref() == Some(chip_load::OPEN)
        {
            form.pressed = None;
            let flutes = self.chip_load_flutes("new-op");
            self.chip_load_pressed("new-op", flutes);
        }
        let Some(mut op) = built else { return };
        // The helix the new operation started with (D155, D164) goes only where its kind takes
        // it: a roughing switched to adaptive passes enters as adaptive clearing does (D71).
        if self.ws.forms.get("new-op").is_some_and(holds_default_helix)
            && !pathcraft_engine::new_op::takes_helix(&op["kind"])
            && let Some(l) = op["linking"].as_object_mut()
        {
            l.remove("entry");
        }
        if !self.validated("new-op", &fields, &Place::NewOp(s), &op) {
            return;
        }
        // Where it goes: at the end of the setup, or before the operation of its preset.
        let at = preset
            .as_ref()
            .and_then(|p| self.ws.job.as_ref()?.find_op(&p.before))
            .filter(|(ps, _)| *ps == s)
            .map(|(_, o)| o);
        // A tool of the library: copied into the job with the operation, in one edit (M2b.18).
        if tool_choice::library_id(op["tool"].as_str().unwrap_or_default()).is_some() {
            let Some((mut op, entry, copied)) = self.library_tool_of(&op) else {
                return;
            };
            // The id the engine would give it (`op.add`), which the selection follows.
            let id = match op["id"].as_str() {
                Some(id) => id.to_owned(),
                None => free_op_id(&job, &op),
            };
            op["id"] = json!(id);
            let place = at.map_or("-".to_owned(), |o| o.to_string());
            let named = self.names_library_of(&entry);
            let mut patch = vec![json!({ "op": "add", "path": "/tools/-", "value": entry })];
            patch.extend(named);
            patch.push(json!({
                "op": "add", "path": format!("/setups/{s}/operations/{place}"), "value": op
            }));
            let summary = format!("add {id}, with {copied}");
            if self
                .edit("job.edit", json!({ "patch": patch, "summary": summary }))
                .is_some()
            {
                self.ws.forms.remove("new-op");
                self.ws.new_op_preset = None;
                self.ws.selection = Selection::Op(id);
            }
            return;
        }
        // Before another operation (a preset's): one `job.edit`, one undo step.
        if let (Some(o), Some(p)) = (at, &preset) {
            let mut op = op;
            let id = match op["id"].as_str() {
                Some(id) => id.to_owned(),
                None => free_op_id(&job, &op),
            };
            op["id"] = json!(id);
            let patch = json!([
                { "op": "add", "path": format!("/setups/{s}/operations/{o}"), "value": op },
            ]);
            let summary = format!("add {id} before {}", p.before);
            if self
                .edit("job.edit", json!({ "patch": patch, "summary": summary }))
                .is_some()
            {
                self.ws.forms.remove("new-op");
                self.ws.new_op_preset = None;
                self.ws.selection = Selection::Op(id);
            }
            return;
        }
        if let Some(v) = self.edit("op.add", json!({ "setup": setup_id, "op": op })) {
            self.ws.forms.remove("new-op");
            self.ws.new_op_preset = None;
            self.ws.selection = match v["value"]["op_id"].as_str() {
                Some(id) => Selection::Op(id.to_owned()),
                None => Selection::None,
            };
        }
    }

    /// An operation applied with a tool of the user's library (M2b.18): the operation naming
    /// the tool's copy, the copy for the job's tools (a free id where the job uses the
    /// library's, [`tool_choice::with_library_tool`]) and the words for it. `None` for a tool
    /// of the job, and for a library tool gone from the library, which the Messages tab says.
    fn library_tool_of(&mut self, op: &Value) -> Option<(Value, Value, String)> {
        let job = self.ws.job.as_ref().map(|j| j.job.clone())?;
        let choice = op["tool"].as_str().unwrap_or_default().to_owned();
        match tool_choice::with_library_tool(&job, &self.offered_tools(), op) {
            Ok(Some((op, entry))) => {
                let copied = tool_choice::copied_text(&choice, &entry);
                Some((op, entry, copied))
            }
            Ok(None) => None,
            Err(why) => {
                self.msgs.push(
                    Severity::Error,
                    code::INVALID_FIELD,
                    format!("Tool: {why}; nothing was sent"),
                    None,
                    None,
                );
                None
            }
        }
    }

    fn part_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(i) = j.position("parts", id) else {
            return;
        };
        let part = j.job["parts"][i].clone();
        let key = format!("part:{id}");
        // The form shows the part's pose by its anchor (D87): its Position is the anchor's.
        self.read_anchor(id, &part);
        let view = self.part_view(&part);
        editor_heading(ui, Icon::Part, &format!("Part {id}"));
        // The file's name; its whole path on hovering it.
        let path = part["source"]["path"].as_str().unwrap_or_default();
        let format = part["source"]["format"].as_str().unwrap_or_default();
        theme::hint(
            ui,
            format!(
                "{} · {}",
                crate::labels::PART_FORMAT.text(format),
                crate::labels::file_name(path)
            ),
        )
        .on_hover_text(path);
        ui.add_space(theme::space::XS);
        let fields = part_fields();
        let place = Place::At(format!("/parts/{i}"));
        // The anchor (D87) first: the point the Position below is typed for. It waits while the
        // editor holds values not applied, the unsaved changes its footer states.
        let dirty = self
            .ws
            .forms
            .get(&key)
            .is_some_and(|f| f.source == view && f.changed());
        // *Replace file…* (M2n.3): the part read from a moved or a revised file.
        self.replace_file_ui(ui, id, dirty);
        ui.add_space(theme::space::XS);
        self.anchor_ui(ui, i, &part, dirty);
        // *Align with stock* (M2h.9): the anchor onto the same point of the stock's box.
        self.align_ui(ui);
        ui.add_space(theme::space::XS);
        let built = self.form_ui(ui, &key, &view, &fields, &place, "Apply part");
        if let Some(new) = built {
            let new = self.part_from_view(&part, &new);
            self.patch_checked(&key, &fields, &place, &part, &new, &format!("part {id}"));
        }
    }

    /// An apply that changes nothing: said, and the form `key` loaded again from `source`, so
    /// that a value typed differently ("6.0" for 6) no longer counts as a change.
    fn nothing_changed(&mut self, key: &str, fields: &[Field], source: &Value) {
        if let Some(f) = self.ws.forms.get_mut(key) {
            *f = Form::load_in(fields, source, f.units);
        }
        self.msgs.push(
            Severity::Info,
            code::NOTHING_CHANGED,
            "Nothing changed; no command was sent",
            None,
            None,
        );
    }

    /// `job.edit` with the patch from `old` to `new` at `place` (form `key`), once the job it
    /// would leave passes the validator; nothing changed sends nothing.
    pub(crate) fn patch_checked(
        &mut self,
        key: &str,
        fields: &[Field],
        place: &Place,
        old: &Value,
        new: &Value,
        summary: &str,
    ) {
        self.patch_checked_after(key, fields, place, old, new, summary, |_| Some(Vec::new()));
    }

    /// [`Shell::patch_checked`] with a step between the validation and the edit: `between`
    /// runs once the job the edit would leave has passed the validator, and the edit is sent
    /// only when it returns `Some`, with the patch operations it returns after the edit's own
    /// (a linked tool's library store and the other copies of its library tool,
    /// `library_link.rs`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn patch_checked_after(
        &mut self,
        key: &str,
        fields: &[Field],
        place: &Place,
        old: &Value,
        new: &Value,
        summary: &str,
        between: impl FnOnce(&mut Shell) -> Option<Vec<Value>>,
    ) {
        let base = match place {
            Place::At(p) => p.clone(),
            Place::Append(p) => p.clone(),
            Place::NewOp(s) => format!("/setups/{s}/operations"),
            // A command's parameters are no patch of the job.
            Place::Params => return,
        };
        let mut ops = json_patch(&base, old, new);
        if ops.is_empty() {
            self.nothing_changed(key, fields, old);
            return;
        }
        if !self.validated(key, fields, place, new) {
            return;
        }
        let Some(more) = between(self) else {
            return;
        };
        // A new Name renames the item wherever the job names it, in the same edit (M2c.1).
        let rename = self.rename_of(place, new);
        let mut summary = summary.to_owned();
        if let Some(r) = &rename {
            for p in self.references(r) {
                ops.push(json!({ "op": "replace", "path": p, "value": r.to }));
            }
            summary = format!("{summary}, renamed {}", r.to);
        }
        ops.extend(more);
        self.edit_renaming(
            "job.edit",
            json!({ "patch": ops, "summary": summary }),
            rename,
        );
    }

    /// The rename an edit putting `new` at `place` makes: the item there and its old and new
    /// Name (id). `None` when the Name stays, or `place` holds no item.
    pub(crate) fn rename_of(&self, place: &Place, new: &Value) -> Option<Rename> {
        let Place::At(ptr) = place else { return None };
        let kind = item_kind(ptr)?;
        let from = self.ws.job.as_ref()?.job.pointer(ptr)?["id"].as_str()?;
        let to = new["id"].as_str()?;
        (from != to).then(|| Rename {
            kind,
            from: from.to_owned(),
            to: to.to_owned(),
        })
    }

    /// The patch operations that give every field naming the item `rename` renames its new
    /// Name; none without a rename.
    fn renamed_links(&mut self, rename: Option<&Rename>) -> Vec<Value> {
        let Some(r) = rename else {
            return Vec::new();
        };
        self.references(r)
            .into_iter()
            .map(|p| json!({ "op": "replace", "path": p, "value": r.to }))
            .collect()
    }

    /// The pointers of the fields that name the item `r` renames (`job.references`: the job
    /// model knows them, not the editor). A failure is in the Messages tab; the edit's check
    /// then reports the fields left naming the old Name.
    fn references(&mut self, r: &Rename) -> Vec<String> {
        let params = json!({ "kind": r.kind, "id": r.from });
        match self.call(crate::actions::REFERENCES, params) {
            Ok(v) => v["value"]["references"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            Err(e) => {
                self.msgs.error(&e, crate::actions::REFERENCES);
                Vec::new()
            }
        }
    }

    /// Runs an edit; once it succeeded, what the shell holds by the Name of the item `rename`
    /// renames follows it (the selection, the active setup, a setup's last calculation), then
    /// the job is read again.
    pub(crate) fn edit_renaming(
        &mut self,
        id: &str,
        params: Value,
        rename: Option<Rename>,
    ) -> Option<Value> {
        let r = self.act(id, params);
        if r.is_some() {
            if let Some(rename) = rename {
                self.follow_rename(&rename);
            }
            self.refresh();
        }
        r
    }

    /// The shell's state named by the old Name of a renamed item takes the new one.
    fn follow_rename(&mut self, r: &Rename) {
        let (from, to) = (r.from.as_str(), r.to.clone());
        let renamed = |id: &String| id == from;
        let sel = std::mem::take(&mut self.ws.selection);
        self.ws.selection = match (r.kind, sel) {
            ("tool", Selection::Tool(id)) if renamed(&id) => Selection::Tool(to.clone()),
            ("laser", Selection::Laser(id)) if renamed(&id) => Selection::Laser(to.clone()),
            ("part", Selection::Part(id)) if renamed(&id) => Selection::Part(to.clone()),
            ("operation", Selection::Op(id)) if renamed(&id) => Selection::Op(to.clone()),
            ("setup", Selection::Setup(id)) if renamed(&id) => Selection::Setup(to.clone()),
            ("setup", Selection::SetupItem(id, item)) if renamed(&id) => {
                Selection::SetupItem(to.clone(), item)
            }
            ("setup", Selection::Program(id)) if renamed(&id) => Selection::Program(to.clone()),
            (_, sel) => sel,
        };
        if r.kind == "setup" {
            if self.setup.as_deref() == Some(from) {
                self.setup = Some(to.clone());
            }
            if let Some(c) = self.ws.calcs.remove(from) {
                self.ws.calcs.insert(to.clone(), c);
            }
            if self.ws.fit_pending.remove(from) {
                self.ws.fit_pending.insert(to.clone());
            }
        }
        // The editor's form under the old Name is done with.
        let prefix = match r.kind {
            "operation" => "op",
            k => k,
        };
        self.ws.forms.remove(&format!("{prefix}:{from}"));
    }

    /// A tool of the job (a node of the job tree, M2b.17): how it stands to the user's library
    /// and what can be done about it (M2b.25, M2d.8), and its editor (`job.edit`); the bin on
    /// its row removes it (M2f.2).
    fn tool_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let tools = j.job["tools"].as_array().cloned().unwrap_or_default();
        let Some(i) = tools.iter().position(|t| t["id"] == id) else {
            return;
        };
        let fields = tool_fields_in(self.units());
        let old = tools.get(i).cloned().unwrap_or_default();
        let key = format!("tool:{id}");
        editor_heading(ui, Icon::Tool, &format!("Tool {id}"));
        demo_presets_note(ui, &old);
        self.library_link_ui(ui, id, &old);
        self.tool_drawing_ui(ui, &key, &old, &fields);
        let place = Place::At(format!("/tools/{i}"));
        if let Some(new) = self.form_ui(ui, &key, &old, &fields, &place, "Apply tool") {
            // A demo preset whose numbers the user changed is no longer demo data.
            let new = crate::tool_library::presets_changed_lose_demo(&old, &new);
            // A tool from a library that is at hand: the values go to the library tool too
            // (M2i.7, `library_link.rs`).
            if crate::tool_library::link_status(&self.libraries, &old).at_hand() {
                self.apply_linked_tool(&key, &fields, &place, &old, &new);
                return;
            }
            // A renamed tool stays selected under its new Name (M2c.1).
            self.patch_checked(&key, &fields, &place, &old, &new, &format!("tool {id}"));
        }
    }

    /// A tool's removal (the bin on its row and Delete, M2f.2): `job.edit` removing it.
    pub(crate) fn remove_tool(&mut self, id: &str) {
        let Some(i) = self.ws.job.as_ref().and_then(|j| j.position("tools", id)) else {
            return;
        };
        self.begin(Scope::Edit(format!("tool:{id}")));
        self.edit(
            "job.edit",
            json!({
                "patch": [{ "op": "remove", "path": format!("/tools/{i}") }],
                "summary": format!("remove tool {id}"),
            }),
        );
    }

    /// A new tool of the job: a flat end mill until the user picks another cutter kind; every
    /// dimension must be typed in, and it is not taken for centre cutting until the user says
    /// so (a plunge needs a centre-cutting tool). Its T number is the next one the job does not
    /// use.
    fn new_tool_editor(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let tools = j.job["tools"].as_array().cloned().unwrap_or_default();
        let fields = tool_fields_in(self.units());
        let number = tools
            .iter()
            .filter_map(|t| t["tool"]["number"].as_u64())
            .max()
            .map_or(1, |n| n.saturating_add(1));
        let template = json!({
            "tool": {
                "number": number,
                "cutter": { "kind": "flat" },
                "center_cutting": false,
            }
        });
        editor_heading(ui, Icon::Tool, "New tool");
        // On a machine with a laser head, a laser instead (M2m.3).
        self.offer_laser_ui(ui);
        // Or a copy of one of the user's library (M2d.8): its window, where Add to job copies
        // it. The button says so in its tooltip, without a note beside it (M2d.3).
        if ui
            .add(ActionButton::new(crate::tool_library::FROM_LIBRARY).icon(Icon::Library))
            .on_hover_text(
                "Or copy one of your library's: opens your tool library, where Add to job \
                 copies a tool from it into the job (runs nothing itself)",
            )
            .clicked()
        {
            self.open_library_window();
        }
        self.tool_drawing_ui(ui, "new-tool", &template, &fields);
        let place = Place::Append("/tools".to_owned());
        let (built, cancel) = self.form_ui_with(
            ui,
            "new-tool",
            &template,
            &fields,
            &place,
            "Add the tool",
            Some(CLOSE_NEW_TOOL),
        );
        if cancel {
            self.ws.forms.remove("new-tool");
            self.select(Selection::Tools);
            return;
        }
        let Some(tool) = built else { return };
        if !self.validated("new-tool", &fields, &place, &tool) {
            return;
        }
        let id = tool["id"].as_str().unwrap_or_default().to_owned();
        if self
            .edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "add", "path": "/tools/-", "value": tool }],
                    "summary": format!("add tool {id}"),
                }),
            )
            .is_some()
        {
            self.ws.forms.remove("new-tool");
            self.select(Selection::Tool(id));
        }
    }
}

/// The new tool editor's cancel button; it runs nothing.
pub const CLOSE_NEW_TOOL: &str = "Close new tool";

/// The id `op.add` gives operation `op` of `job` without an id: named by its kind
/// (`pathcraft_engine::commands::edit::free_op_id`).
fn free_op_id(job: &Value, op: &Value) -> String {
    let used = all_op_ids(job);
    pathcraft_engine::commands::edit::free_op_id(|id| used.contains(id), &op["kind"])
}

/// Every operation id of the job.
fn all_op_ids(job: &Value) -> std::collections::BTreeSet<String> {
    job["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["operations"].as_array())
        .flatten()
        .filter_map(|o| o["id"].as_str().map(str::to_owned))
        .collect()
}

/// The problems of a failed `job.validate`: its diagnostics, or the error itself.
fn diagnostics(e: &pathcraft_engine::CommandError) -> Vec<Diagnostic> {
    if e.diagnostics.is_empty() {
        vec![Diagnostic::new(
            Severity::Error,
            &e.code,
            e.message.clone(),
            e.location.clone(),
        )]
    } else {
        e.diagnostics.clone()
    }
}

/// A problem's pointer into the job: one into the inline job of `job.validate` (`/job/...`)
/// without its `/job`.
fn job_pointer(d: &Diagnostic) -> Option<String> {
    match &d.location {
        Some(Location::Param { pointer }) => pointer.strip_prefix("/job").map(str::to_owned),
        _ => None,
    }
}

/// A problem as shown beside its field: the validator's message, prefixed with its code when
/// that is not `invalid_value`.
fn problem_text(d: &Diagnostic) -> String {
    if d.code == pathcraft_engine::code::INVALID_VALUE {
        d.message.clone()
    } else {
        format!("{}: {}", d.code, d.message)
    }
}

/// Each problem of a failed `job.validate` with its pointer into the job and its text.
fn validator_problems(e: &pathcraft_engine::CommandError) -> Vec<(Option<String>, String)> {
    diagnostics(e)
        .iter()
        .map(|d| (job_pointer(d), problem_text(d)))
        .collect()
}

/// `pointer` relative to the edited value at `base` (`""` for the value itself), when it lies
/// inside it.
fn inside<'a>(pointer: &'a str, base: &str) -> Option<&'a str> {
    if pointer == base {
        Some("")
    } else {
        pointer.strip_prefix(base).filter(|r| r.starts_with('/'))
    }
}

/// What an editor's footer shows besides its buttons.
#[derive(Debug, Clone, Copy)]
struct FooterState {
    /// The form has unsaved changes.
    changed: bool,
    /// Problems the last check found elsewhere in the job.
    elsewhere: usize,
    /// The form focuses a located field this frame (and scrolls to it itself).
    locating: bool,
    /// The operation's contours are being chosen in the 3D view (M2d.1): *Reset all* and
    /// *Close* end that.
    choosing: bool,
    /// *Close* asks what to do with the changes ([`close_prompt_ui`]): the prompt holds the
    /// buttons meanwhile.
    prompting: bool,
}

/// What was clicked in an editor's footer.
#[derive(Debug, Clone, Copy, Default)]
struct FooterClicks {
    apply: bool,
    reset: bool,
    close: bool,
}

/// The buttons of an editor's footer, by their accessibility names; each shows only the first
/// word of its name ([`short_text`], M2d.6), *Reset all* its first two.
#[derive(Debug, Clone)]
struct FooterButtons<'a> {
    /// "Apply operation", or a new item's "Add the operation".
    apply: &'a str,
    /// *Close*: "Close operation" ([`close_label`]), a new item's "Close new tool".
    close: &'a str,
    /// Whether the editor has a *Close*: not the job's own editor, shown while nothing is
    /// selected.
    closable: bool,
    /// A new item's editor.
    new: bool,
}

/// The text a footer button named `name` shows: its first word, "Apply" for "Apply
/// operation", "Add" for "Add the operation", "Close" for "Close new tool" (M2d.6). The
/// name stays its accessibility label and heads its tooltip, so that editors shown together
/// and the tests keep the buttons apart.
pub(crate) fn short_text(name: &str) -> &str {
    name.split(' ').next().unwrap_or(name)
}

/// *Close*'s name in the editor of an existing item whose apply button is `apply` (M2g.5):
/// "Close operation" for "Apply operation" (each editor's own, so that editors shown side by
/// side keep their buttons apart). A new item's editor names its own ("Close new tool").
pub(crate) fn close_label(apply: &str) -> String {
    match apply.strip_prefix("Apply ") {
        Some(rest) => format!("Close {rest}"),
        None => CLOSE.to_owned(),
    }
}

/// *Reset all*'s name in the editor whose *Close* is named `close` (M2g.5): "Reset all:
/// operation" for "Close operation", "Reset all: new tool" for "Close new tool".
pub(crate) fn reset_label(close: &str) -> String {
    match close.strip_prefix("Close ") {
        Some(rest) => format!("{RESET_ALL}: {rest}"),
        None => RESET_ALL.to_owned(),
    }
}

/// What an editor's *Reset all* shows (M2g.5).
pub(crate) const RESET_ALL: &str = "Reset all";
/// What an editor's *Close* shows (M2g.5).
pub(crate) const CLOSE: &str = "Close";
/// The close prompt's *Discard* (M2g.5): the changes dropped, the editor closed; no command.
pub const DISCARD: &str = "Discard changes";
/// The close prompt's *Keep editing* (M2g.5): back to the fields; no command.
pub const KEEP_EDITING: &str = "Keep editing";

/// What the close prompt was answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseAnswer {
    Apply,
    Discard,
    Keep,
}

/// The prompt of an editor's *Close* while it has changes not applied yet (M2g.5): modal,
/// over the whole window. Its *Apply* is named as the footer's apply button `apply` ("Apply
/// operation", a new item's "Add the operation") and runs it, so the action and its commands
/// are the editor's own; *Discard* ([`DISCARD`]) and *Keep editing* ([`KEEP_EDITING`], Escape,
/// a click beside it) run nothing. `close` names the editor's *Close*.
fn close_prompt_ui(ctx: &egui::Context, apply: &str, close: &str) -> Option<CloseAnswer> {
    let what = close.strip_prefix("Close ").unwrap_or("item");
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("editor_close_prompt"))
        .frame(
            egui::Frame::new()
                .fill(theme::color::PANEL)
                .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                .inner_margin(egui::Margin::same(theme::space::L as i8)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            theme::heading(ui, format!("Apply the changes to the {what}?"));
            ui.add_space(theme::space::S);
            ui.label(format!(
                "The fields hold values not applied yet. {} applies them and closes the \
                 editor; Discard drops them.",
                short_text(apply)
            ));
            ui.add_space(theme::space::M);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        ActionButton::new(short_text(apply))
                            .named(apply)
                            .icon(Icon::Verified)
                            .primary(),
                    )
                    .on_hover_text(format!("{apply}: applies the changes, then closes"))
                    .clicked()
                {
                    answer = Some(CloseAnswer::Apply);
                }
                if ui
                    .add(
                        ActionButton::new("Discard")
                            .named(DISCARD)
                            .icon(Icon::Remove),
                    )
                    .on_hover_text(format!(
                        "{DISCARD}: drops the changes and closes the editor (runs no command)"
                    ))
                    .clicked()
                {
                    answer = Some(CloseAnswer::Discard);
                }
                if theme::button(ui, KEEP_EDITING)
                    .on_hover_text("Goes back to the fields, the changes kept (runs no command)")
                    .clicked()
                {
                    answer = Some(CloseAnswer::Keep);
                }
            });
        });
    if answer.is_none() && modal.should_close() {
        answer = Some(CloseAnswer::Keep);
    }
    answer
}

/// How an operation's inspector starts the line of the slope range it finishes (M2g.8):
/// "Slopes: steeper than 45°".
pub(crate) const SLOPES: &str = "Slopes";

/// The status line of a changed editor's footer.
pub(crate) const UNSAVED: &str = "Unsaved changes";
/// The status line of an unchanged editor's footer.
pub(crate) const SAVED: &str = "No unsaved changes";

/// An editor's footer (M2b.20, review E3, M2g.5): whether the form has unsaved changes, then
/// its apply button and *Reset all*, each shown only while the form has unsaved changes (a new
/// item's *Add* always; *Reset all* also while the geometry is being chosen), and *Close* (not
/// in the job's own editor, [`FooterButtons::closable`]). The job's own editor unchanged shows
/// its line alone, as the footer does while *Close*'s prompt holds the buttons. An existing item is deleted by the
/// bin on its row in the job tree (D62, M2f.2), not here. The buttons show one word each
/// ("Apply", "Add", "Close", [`short_text`]; "Reset all") and keep their specific names as
/// accessibility labels. Its
/// room is kept after the form; while that place lies below the view of the panel (`ui`'s clip
/// rectangle, the scroll area's view), the footer is drawn at the bottom of the view instead,
/// over the fields, never above the form's top `form_top`: the buttons stay in view however
/// long the editor is. Its height is the last frame's, so the room kept matches it.
fn footer_ui(
    ui: &mut Ui,
    key: &str,
    form_top: f32,
    state: FooterState,
    buttons: &FooterButtons<'_>,
) -> FooterClicks {
    let FooterButtons {
        apply,
        close,
        closable,
        new,
    } = buttons;
    let (apply, close, closable, new) = (*apply, *close, *closable, *new);
    // Apply and Reset all show only while they have something to do: Apply while the form
    // holds unsaved changes (a new item's Add always, it adds the item), Reset all while there
    // are changes or the geometry is being chosen (it ends that).
    let show_apply = new || state.changed;
    let show_reset = state.changed || state.choosing;
    let id = egui::Id::unique(("editor-footer", key));
    let gap = theme::space::S;
    let guess = 2.0 * ui.spacing().interact_size.y + 3.0 * gap;
    let height: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(guess);
    ui.add_space(theme::space::XS);
    let width = ui.available_width();
    // The room holds the footer and the gap under it, so that the footer pinned to the
    // view's bottom (gap included) lies exactly where it lies unpinned once the panel is
    // scrolled to its end: it does not move up by the gap there.
    let tail = theme::space::M;
    let (room, _) = ui.allocate_exact_size(egui::vec2(width, height + tail), egui::Sense::hover());
    let view = ui.clip_rect();
    let y = room
        .top()
        .min(view.bottom() - height - tail)
        .max(form_top.min(room.top()));
    let rect = egui::Rect::from_min_size(egui::pos2(room.left(), y), egui::vec2(width, height));
    let stuck = y < room.top() - 0.5;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("editor-footer", key))
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    // Over the fields it covers: their colour, a line along its top, a shadow while it sits
    // over them, and no click through it.
    child.interact(
        rect.with_max_y(rect.bottom() + tail),
        id.with("under"),
        egui::Sense::click(),
    );
    if stuck {
        let shadow =
            egui::Rect::from_min_max(rect.left_top() - egui::vec2(0.0, 6.0), rect.right_top());
        child
            .painter()
            .rect_filled(shadow, 0.0, theme::color::SHADOW.gamma_multiply(0.4));
    }
    // The gap under it too, so that no field shows through below a pinned footer.
    child.painter().rect_filled(
        rect.with_max_y(rect.bottom() + tail),
        0.0,
        theme::color::PANEL,
    );
    child.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, theme::color::GROUP_STROKE),
    );
    child.add_space(gap);
    if state.changed {
        theme::icon_text(&mut child, Icon::OutOfDate, theme::color::WARNING, UNSAVED)
            .on_hover_text(
                "The fields hold values not applied yet: Apply sends them (Enter in a field \
                 does too), Reset all drops them, the arrow beside a field drops its own",
            );
    } else {
        theme::hint(&mut child, SAVED);
    }
    if state.elsewhere > 0 {
        theme::status(
            &mut child,
            theme::Severity::Warning,
            match (state.elsewhere, show_apply) {
                (1, true) => "1 problem elsewhere in the job: Apply lists it".to_owned(),
                (1, false) => "1 problem elsewhere in the job".to_owned(),
                (n, true) => format!("{n} problems elsewhere in the job: Apply lists them"),
                (n, false) => format!("{n} problems elsewhere in the job"),
            },
        );
    }
    child.add_space(theme::space::XS);
    let mut clicked = FooterClicks::default();
    let narrow = width < 290.0;
    // The prompt holds the buttons while it is open (its Apply is named as this one); a
    // footer with no button to show (the job's own editor, unchanged) shows its line alone.
    if !state.prompting && (show_apply || show_reset || closable) {
        child.horizontal(|ui| {
            if show_apply {
                let hover = crate::actions::with_shortcut(
                    ui.ctx(),
                    &format!("{apply}: applies the editor"),
                    apply,
                );
                clicked.apply = ui
                    .add(
                        ActionButton::new(short_text(apply))
                            .named(apply)
                            .icon(Icon::Verified)
                            .primary(),
                    )
                    .on_hover_text(hover)
                    .clicked();
            }
            // Icons alone where a panel is too narrow for the buttons on one line; each label
            // stays its accessibility label and heads its tooltip.
            let reset = reset_label(close);
            let button = if narrow {
                ActionButton::icon_only(Icon::Undo, &reset)
            } else {
                ActionButton::new(RESET_ALL).named(&reset).icon(Icon::Undo)
            };
            let back = if new {
                "the values the new item starts with"
            } else {
                "their last applied values, as they are in the job"
            };
            if show_reset {
                clicked.reset = ui
                    .add(button)
                    .on_hover_text(format!(
                        "{reset}: puts every field back to {back}; the editor stays open (runs \
                         no command)"
                    ))
                    .clicked();
            }
            if closable {
                let button = if narrow {
                    ActionButton::icon_only(Icon::Close, close)
                } else {
                    ActionButton::new(short_text(close))
                        .named(close)
                        .icon(Icon::Close)
                };
                let what = if new {
                    "closes this editor; nothing is added"
                } else {
                    "closes this editor"
                };
                clicked.close = ui
                    .add(button)
                    .on_hover_text(format!(
                        "{close}: {what}. With changes not applied yet it asks first whether to \
                         apply or discard them (runs no command)"
                    ))
                    .clicked();
            }
        });
    }
    let used = child.min_rect().height() + gap;
    if (used - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
    // A field newly given the keyboard focus under the footer scrolls up above it, once per
    // focus (a scroll area that cannot scroll further leaves it there).
    let scrolled_for = id.with("scrolled-for");
    let focused = ui.ctx().memory(|m| m.focused());
    let handled: Option<egui::Id> = ui.data(|d| d.get_temp(scrolled_for));
    if stuck
        && !state.locating
        && let Some(focused) = focused
        && handled != Some(focused)
        && let Some(r) = ui.ctx().read_response(focused)
        && r.layer_id == ui.layer_id()
        && r.rect.top() >= form_top
        && r.rect.bottom() > rect.top()
        && r.rect.top() < rect.bottom()
    {
        ui.data_mut(|d| d.insert_temp(scrolled_for, focused));
        // The field and the footer's height under it brought into view, as egui scrolls to
        // a widget.
        let room = r.rect.with_max_y(r.rect.bottom() + rect.height() + gap);
        ui.scroll_to_rect(room, None);
    }
    clicked
}

/// The title above an editor: what is selected, with its icon. Its accessibility label is
/// "Inspector: <text>", apart from the job tree's row of the same node ("Setup top", M2b.17).
/// It carries no mark of unsaved changes: the editor's footer says whether there are any, and
/// each changed field is marked where it is (M2d.5, [`crate::form`]).
pub(crate) fn editor_heading(ui: &mut Ui, icon: Icon, text: &str) {
    editor_heading_about(ui, icon, text, None);
}

/// [`editor_heading`] that says in its tooltip, and as its accessibility description, what
/// the item is (`about`): the note that stood under it before M2d.3, when the inspector showed
/// every explanation and crowded its fields.
pub(crate) fn editor_heading_about(ui: &mut Ui, icon: Icon, text: &str, about: Option<&str>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::S;
        theme::icon(
            ui,
            icon,
            theme::size::ICON + 4.0,
            theme::color::ACCENT_STROKE,
        );
        let label = format!("Inspector: {text}");
        let r = theme::title(ui, text);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label.clone()));
        if let Some(a) = about {
            r.on_hover_text(a);
        }
    });
}

/// The title above an inspector that edits nothing in a form (M2b.17): the machine, whose
/// choice applies at once, a library tool, the groups of tools and parts, a program. `about`
/// says what it is, in the title's tooltip ([`editor_heading_about`]).
pub(crate) fn selection_header(ui: &mut Ui, icon: Icon, text: &str, about: Option<&str>) {
    editor_heading_about(ui, icon, text, about);
}

#[cfg(test)]
mod tests;

pub(crate) mod inlay_form;
pub(crate) mod lasers;
mod library_feeds;
mod library_ui;
mod nodes;
mod overview;
mod tool_choice;
pub use library_feeds::CANCEL as CANCEL_SAVE_FEEDS;
pub use library_feeds::CONFIRM as CONFIRM_SAVE_FEEDS;
pub use library_feeds::LOAD as LOAD_FEEDS;
pub use library_feeds::SAVE as SAVE_FEEDS;
use library_ui::demo_presets_note;
pub(crate) use nodes::{ADD_PROPERTIES, APPLY_PROPERTIES, CLOSE_NEW_PROPERTIES};
pub(crate) use nodes::{APPLY_JOB, SHOW_GCODE, SHOW_REPORT};
