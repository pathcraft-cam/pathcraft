//! The editors (architecture §9.1): operations (facing, profile, pocket, drill, zlevel,
//! dropcutter, waterline), setup, part and tool library. Each is a [`Form`] over a value of the
//! open job; applying it sends one command (`op.update`, `op.add` or `job.edit`), so each apply
//! is one undo step.
//!
//! Before an edit is sent, the editor checks the job as the edit would leave it with
//! `job.validate`, the job validator the engine runs on every edit, and marks each problem
//! beside its field; nothing is sent while there is one (M2b.4). So the editor and the engine
//! never disagree about a value: there is one set of rules, the validator's.

mod fields;

pub(crate) use fields::OpContext;
#[cfg(test)]
pub(crate) use fields::is_planar;
pub(crate) use fields::op_fields;
pub(crate) use fields::part_fields;
pub(crate) use fields::setup_fields;
pub(crate) use fields::tool_fields;
#[cfg(test)]
pub(crate) use fields::{OVERRUN_PAST_RADIUS, STEP_DOWN_OF_D};

use crate::Shell;
use crate::form::Field;
use crate::form::Form;
use crate::form::Kind;
use crate::form::json_patch;
use crate::form::merge_diff;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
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
        _ => json!({}),
    }
}

/// The icon of an operation kind.
pub(crate) fn kind_icon(kind: &str) -> Icon {
    match kind {
        "facing" => Icon::Facing,
        "profile" => Icon::Profile,
        "pocket" => Icon::Pocket,
        "drill" => Icon::Drill,
        _ => Icon::Operation,
    }
}

/// The title of an operation kind's own group of fields: `pocket` gives "Pocket",
/// `dropcutter` "Raster finishing" (the label table, [`crate::labels::OP_KIND`]).
pub(crate) fn kind_title(kind: &str) -> String {
    crate::labels::op_kind(kind)
}

/// Where an edit puts the value an editor edits, for checking the job as the edit would leave
/// it.
#[derive(Debug, Clone)]
pub(crate) enum Place {
    /// Replaces the value at this pointer.
    At(String),
    /// Appended to the array at this pointer (a new tool or setup).
    Append(String),
    /// A new operation appended to setup `n`; the engine gives it the first free `op-<n>` id
    /// when it has none.
    NewOp(usize),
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
        _ => String::new(),
    }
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
}

/// The defaults for a new operation of `kind` with tool `tool` in setup `setup` of `job`.
pub(crate) fn preset_defaults(job: &Value, setup: usize, kind: &str, tool: &str) -> Defaults {
    let material = &job["setups"][setup]["stock"]["material"];
    let Some(entry) = job["tools"]
        .as_array()
        .and_then(|t| t.iter().find(|t| t["id"] == tool))
    else {
        return Defaults::default();
    };
    let what = material_text(material);
    let Some(p) = entry["presets"]
        .as_array()
        .and_then(|p| p.iter().find(|p| p["material"] == *material))
    else {
        return Defaults {
            missing: Some(format!(
                "Tool {tool} has no feed preset for {what}: type the feeds, or add a preset \
                 to the tool (tool library, Advanced) to have them filled in"
            )),
            ..Defaults::default()
        };
    };
    let mut values = BTreeMap::new();
    let text = |v: &Value| v.as_f64().map(mm);
    for (key, field) in [
        ("/feeds/rpm", "rpm"),
        ("/feeds/cut", "cut"),
        ("/feeds/plunge", "plunge"),
    ] {
        if let Some(t) = text(&p[field]) {
            values.insert(key.to_owned(), t);
        }
    }
    // A preset's step down and stepover are a clearing cut's: how deep and how wide the tool
    // engages. A drill has neither and a raster no levels; the finishing operations (raster
    // and waterline) choose theirs for the scallop they leave (architecture §3), which a preset
    // does not give, so they take only its speed and feeds.
    if matches!(kind, "facing" | "profile" | "pocket" | "zlevel")
        && let Some(t) = text(&p["step_down"])
    {
        values.insert("/heights/step_down".to_owned(), t);
    }
    // The preset's stepover is in mm; facing, pocket and Z-level roughing take a fraction of
    // the effective diameter.
    let d = entry["tool"]["measured_d"]
        .as_f64()
        .or_else(|| entry["tool"]["cutter"]["d"].as_f64());
    if matches!(kind, "facing" | "pocket" | "zlevel")
        && let (Some(s), Some(d)) = (p["step_over"].as_f64(), d)
        && d > 0.0
    {
        values.insert(format!("/kind/{kind}/stepover"), mm(s / d));
    }
    // A demo preset (M2b.25) says so wherever its values are shown.
    let demo = if crate::tool_library::is_demo(p) {
        format!(" ({})", crate::tool_library::DEMO_NOTE)
    } else {
        String::new()
    };
    Defaults {
        values,
        source: format!("from {tool}'s preset for {what}{demo}"),
        missing: None,
    }
}

/// Fills a new operation's form from the preset of the tool chosen in it, again whenever the
/// user picks another tool: a field still empty or still holding the previous tool's value
/// takes the new one (or is emptied when the new tool has none); a value the user typed stays.
pub(crate) fn follow_tool(form: &mut Form, job: &Value, setup: usize, kind: &str) -> Defaults {
    let tool = form.values.get("/tool").cloned().unwrap_or_default();
    let new = preset_defaults(job, setup, kind, &tool);
    if form.sources_for.as_deref() == Some(tool.as_str()) {
        return new;
    }
    let mut keys: Vec<String> = form.sources.keys().cloned().collect();
    keys.extend(new.values.keys().cloned());
    for key in keys {
        let current = form.values.get(&key).map(|s| s.trim().to_owned());
        let previous = form.sources.get(&key).map(|(v, _)| v.clone());
        let untouched = current
            .as_deref()
            .is_none_or(|c| c.is_empty() || Some(c) == previous.as_deref());
        if untouched {
            let value = new.values.get(&key).cloned().unwrap_or_default();
            form.values.insert(key, value);
        }
    }
    form.sources = new
        .values
        .iter()
        .map(|(k, v)| (k.clone(), (v.clone(), new.source.clone())))
        .collect();
    form.sources_for = Some(tool);
    new
}

/// [`Shell::form_mut`] over the forms alone, so the rest of the shell stays free to borrow.
fn form_in<'a>(
    forms: &'a mut BTreeMap<String, Form>,
    key: &str,
    source: &Value,
    fields: &[Field],
) -> &'a mut Form {
    let form = forms
        .entry(key.to_owned())
        .or_insert_with(|| Form::load(fields, source));
    if form.source != *source {
        *form = Form::load(fields, source);
    }
    form
}

impl Shell {
    /// Form `key` over `source`: the one kept, or a new one loaded from `source` when there is
    /// none or the source changed (an undo, another command).
    pub(crate) fn form_mut(&mut self, key: &str, source: &Value, fields: &[Field]) -> &mut Form {
        form_in(&mut self.ws.forms, key, source, fields)
    }

    /// Draws form `key` over `source` and an apply button. Returns the edited value when the
    /// user applied it and every field read as its type; otherwise the problems are shown
    /// beside the fields.
    pub(crate) fn form_ui(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
        apply: &str,
    ) -> Option<Value> {
        self.form_ui_with(ui, key, source, fields, apply, None).0
    }

    /// [`Shell::form_ui`] with a cancel button beside the apply button; the second value says
    /// whether it was clicked.
    pub(crate) fn form_ui_with(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
        apply: &str,
        cancel: Option<&str>,
    ) -> (Option<Value>, bool) {
        // Click-to-locate from the Messages tab: the field this editor focuses and marks. It is
        // found as the validator's problems are (`Form::locate`, `Form::mark`), and a collapsed
        // "Advanced" section holding it opens as for them.
        let focus = self.ws.focus.take_if(|f| f.editor == key);
        let form = form_in(&mut self.ws.forms, key, source, fields);
        if let Some(f) = focus {
            form.locate(&f.pointer, &f.note);
        }
        let top = ui.cursor().top();
        form.ui(ui, key, fields);
        // Enter in one of the form's fields applies it (M2b.14).
        let drawn = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
        let entered = crate::shortcuts::enter_in(&mut self.basics.enter, ui, drawn);
        ui.add_space(theme::space::XS);
        let (applied, cancelled) = ui
            .horizontal(|ui| {
                let hover = crate::actions::with_shortcut(ui.ctx(), "Applies the editor", apply);
                let a = ui
                    .add(ActionButton::new(apply).icon(Icon::Verified).primary())
                    .on_hover_text(hover);
                let c = cancel.is_some_and(|c| theme::button(ui, c).clicked());
                (a.clicked() || entered, c)
            })
            .inner;
        ui.add_space(theme::space::M);
        if cancelled {
            return (None, true);
        }
        if !applied {
            return (None, false);
        }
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
        let Some(mut job) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            return false;
        };
        let base = match place {
            Place::At(ptr) => {
                if let Some(slot) = job.pointer_mut(ptr) {
                    *slot = value.clone();
                }
                ptr.clone()
            }
            Place::Append(ptr) => match job.pointer_mut(ptr).and_then(Value::as_array_mut) {
                Some(a) => {
                    a.push(value.clone());
                    format!("{ptr}/{}", a.len() - 1)
                }
                None => ptr.clone(),
            },
            Place::NewOp(s) => {
                let mut op = value.clone();
                if op.get("id").is_none()
                    && let Some(m) = op.as_object_mut()
                {
                    // Any id the job does not use checks the same as the one the engine picks.
                    let used = self.ws.job.as_ref().map(|j| all_op_ids(&j.job));
                    let used = used.unwrap_or_default();
                    let id = (1..=used.len().saturating_add(1))
                        .map(|n| format!("op-{n}"))
                        .find(|id| !used.contains(id))
                        .unwrap_or_default();
                    m.insert("id".into(), Value::String(id));
                }
                let ptr = format!("/setups/{s}/operations");
                match job.pointer_mut(&ptr).and_then(Value::as_array_mut) {
                    Some(a) => {
                        a.push(op);
                        format!("{ptr}/{}", a.len() - 1)
                    }
                    None => ptr,
                }
            }
        };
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
        let diagnostics = if e.diagnostics.is_empty() {
            vec![Diagnostic::new(
                Severity::Error,
                &e.code,
                e.message.clone(),
                e.location.clone(),
            )]
        } else {
            e.diagnostics.clone()
        };
        // Each problem with the field that shows it, if the form has one. A pointer into the
        // inline job (`/job/...`) becomes one into the job, as `job.edit` reports it, so that
        // the Messages tab locates it in the job's editors.
        let mut problems = Vec::new();
        for d in diagnostics {
            let pointer = match &d.location {
                Some(Location::Param { pointer }) => {
                    pointer.strip_prefix("/job").map(str::to_owned)
                }
                _ => None,
            };
            let message = if d.code == pathcraft_engine::code::INVALID_VALUE {
                d.message.clone()
            } else {
                format!("{}: {}", d.code, d.message)
            };
            let inside = pointer.as_deref().and_then(|p| {
                if p == base {
                    Some("")
                } else {
                    p.strip_prefix(base.as_str()).filter(|r| r.starts_with('/'))
                }
            });
            let field = match inside {
                Some(rel) if form.mark(fields, rel, &message) => Some(rel.to_owned()),
                _ => None,
            };
            let mut d = d;
            if let Some(p) = pointer {
                d.location = Some(Location::Job { pointer: p });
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
        theme::heading(ui, "Inspector");
        ui.add_space(theme::space::XS);
        egui::ScrollArea::vertical()
            .id_salt("inspector_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // The 3D view's picks (M2b.6) first, so Use picked contours sits above the
                // operation it applies to.
                self.picks_ui(ui);
                match self.ws.selection.clone() {
                    Selection::None => {
                        theme::label(ui, "Nothing selected");
                        theme::hint(
                            ui,
                            "Select an operation or a part in the left panel's Geometry & \
                             operations tab, or click a part, a contour or a toolpath segment \
                             in the 3D view, to see it here.",
                        );
                    }
                    Selection::Op(id) => self.op_editor(ui, &id),
                    Selection::NewOp(kind) => self.new_op_editor(ui, &kind),
                    Selection::Part(id) => self.part_editor(ui, &id),
                }
            });
    }

    /// What an operation of setup `s` with tool `tool` shows besides itself.
    fn op_context(&self, s: usize, tool: &str) -> OpContext {
        let Some(j) = &self.ws.job else {
            return OpContext::default();
        };
        let entry = j.job["tools"]
            .as_array()
            .and_then(|t| t.iter().find(|t| t["id"] == tool));
        let tool_d = entry.and_then(|t| {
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
        OpContext {
            tools: j.ids("tools"),
            parts: j.ids("parts"),
            tool_d,
            stock_top,
        }
    }

    fn op_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some((s, o)) = j.find_op(id) else { return };
        let Some(op) = j.ops(s).get(o).cloned() else {
            return;
        };
        let kind = op_kind(&op);
        selection_header(
            ui,
            kind_icon(&kind),
            &format!("Operation {}", crate::labels::op_name(id, &kind)),
        );
        if let Some(st) = self.op_status(id) {
            let (icon, color) = crate::left_panel::status_look(&st);
            theme::icon_text(ui, icon, color, format!("Status: {}", st.label()));
        }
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
        ui.add_space(theme::space::XS);
        let ctx = self.op_context(s, op["tool"].as_str().unwrap_or_default());
        let fields = op_fields(&kind, &ctx);
        let key = format!("op:{id}");
        let Some(new) = self.form_ui(ui, &key, &op, &fields, "Apply operation") else {
            return;
        };
        match merge_diff(&op, &new) {
            Some(changes) => {
                let place = Place::At(format!("/setups/{s}/operations/{o}"));
                if self.validated(&key, &fields, &place, &new) {
                    self.edit("op.update", json!({ "id": id, "changes": changes }));
                }
            }
            None => self.nothing_changed(),
        }
    }

    /// A new operation: its form starts from the kind's defaults, the job's first tool and that
    /// tool's preset for the stock's material, if it has one ([`follow_tool`]); feeds are
    /// never made up.
    fn new_op_editor(&mut self, ui: &mut Ui, kind: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(s) = self.setup_index() else {
            ui.weak("Add a setup first");
            return;
        };
        let setup_id = self.setup.clone().unwrap_or_default();
        let job = j.job.clone();
        let no_tools = j.ids("tools").is_empty();
        let tool = job["tools"].get(0).map_or(Value::Null, |t| t["id"].clone());
        let template = json!({
            "enabled": true,
            "tool": tool,
            "kind": { kind: new_kind(kind) },
            "feeds": {},
        });
        selection_header(
            ui,
            kind_icon(kind),
            &format!(
                "New operation · {} · setup {setup_id}",
                crate::labels::op_kind(kind)
            ),
        );
        if no_tools {
            theme::status(
                ui,
                theme::Severity::Warning,
                "The job has no tools: add one in the tool library (Job tab)",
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
        let ctx = self.op_context(s, &chosen);
        let mut fields = op_fields(kind, &ctx);
        let id_field = Field::new("Operation id", "/id", Kind::Text { required: false })
            .default_text("next free op-<n>")
            .hint("A short name, unique in the job: pocket, outline")
            .tooltip(
                "1 to 64 of A-Z, a-z, 0-9, '-', '_' and '.'. Left empty, the engine gives the \
                 first free op-1, op-2, …",
            );
        match fields.first_mut().map(|f| &mut f.kind) {
            Some(Kind::Section { fields: first, .. }) => first.insert(0, id_field),
            _ => fields.insert(0, id_field),
        }
        let form = self.form_mut("new-op", &template, &fields);
        let defaults = follow_tool(form, &job, s, kind);
        if let Some(why) = &defaults.missing {
            theme::status(ui, theme::Severity::Info, why);
        }
        ui.add_space(theme::space::XS);
        let (built, cancel) = self.form_ui_with(
            ui,
            "new-op",
            &template,
            &fields,
            "Add the operation",
            Some("Cancel new operation"),
        );
        if cancel {
            self.ws.selection = Selection::None;
            self.ws.forms.remove("new-op");
            return;
        }
        let Some(op) = built else { return };
        if !self.validated("new-op", &fields, &Place::NewOp(s), &op) {
            return;
        }
        if let Some(v) = self.edit("op.add", json!({ "setup": setup_id, "op": op })) {
            self.ws.forms.remove("new-op");
            self.ws.selection = match v["value"]["op_id"].as_str() {
                Some(id) => Selection::Op(id.to_owned()),
                None => Selection::None,
            };
        }
    }

    fn part_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(i) = j.position("parts", id) else {
            return;
        };
        let part = j.job["parts"][i].clone();
        selection_header(ui, Icon::Part, &format!("Part {id}"));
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
        let key = format!("part:{id}");
        // The presets (M2b.16) first: placing the part on the stock is what most imports need.
        // They wait while the editor holds values not applied (a preset would replace them).
        let dirty = self
            .ws
            .forms
            .get(&key)
            .is_some_and(|f| f.source == part && f.values != Form::load(&fields, &part).values);
        self.placement_ui(ui, i, &part, dirty);
        let built = self.form_ui(ui, &key, &part, &fields, "Apply part");
        if let Some(new) = built {
            let place = Place::At(format!("/parts/{i}"));
            self.patch_checked(&key, &fields, &place, &part, &new, &format!("part {id}"));
        }
        let hover = crate::actions::with_shortcut(
            ui.ctx(),
            "Removes the part from the job (runs job.edit)",
            "Remove part",
        );
        if ui
            .add(ActionButton::new("Remove part").icon(Icon::Remove))
            .on_hover_text(hover)
            .clicked()
        {
            self.remove_part(id);
        }
    }

    fn nothing_changed(&mut self) {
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
        let base = match place {
            Place::At(p) => p.clone(),
            Place::Append(p) => p.clone(),
            Place::NewOp(s) => format!("/setups/{s}/operations"),
        };
        let ops = json_patch(&base, old, new);
        if ops.is_empty() {
            self.nothing_changed();
            return;
        }
        if self.validated(key, fields, place, new) {
            self.edit("job.edit", json!({ "patch": ops, "summary": summary }));
        }
    }

    /// The tool library window: the job's tools (architecture §3), edited with `job.edit`.
    pub(crate) fn tools_window(&mut self, ctx: &egui::Context) {
        if !self.ws.tools_open || self.ws.job.is_none() {
            return;
        }
        let mut open = true;
        // Over the 3D view, clear of the ribbon and the panels' editors.
        let at = ctx.content_rect().center() - egui::vec2(360.0, 220.0);
        egui::Window::new("Tool library")
            .open(&mut open)
            .default_pos(at.max(egui::pos2(0.0, 120.0)))
            .default_width(720.0)
            .vscroll(true)
            .show(ctx, |ui| self.tools_ui(ui));
        if !open {
            self.ws.tools_open = false;
        }
    }

    /// The window's content: the user's library and the job's tools, and what is selected in
    /// them, side by side where the window is wide enough (M2b.25).
    fn tools_ui(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let tools = j.job["tools"].as_array().cloned().unwrap_or_default();
        if ui.available_width() >= 600.0 {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(280.0);
                    self.tool_lists_ui(ui, &tools);
                });
                ui.add_space(theme::space::M);
                ui.vertical(|ui| self.tool_detail_ui(ui, &tools));
            });
        } else {
            self.tool_lists_ui(ui, &tools);
            ui.add_space(theme::space::S);
            self.tool_detail_ui(ui, &tools);
        }
    }

    /// The job's tools and the library's, each a row that selects it.
    fn tool_lists_ui(&mut self, ui: &mut Ui, tools: &[Value]) {
        theme::group_with(ui, Some(Icon::Tool), "Tools of the job", |ui| {
            if tools.is_empty() {
                theme::hint(
                    ui,
                    "No tools yet: add one from the tool library, or fill in a new tool.",
                );
            }
            for t in tools {
                let id = t["id"].as_str().unwrap_or_default().to_owned();
                let text = format!(
                    "T{} {id} · {}",
                    crate::form::number_text(&t["tool"]["number"]),
                    t["tool"]["name"].as_str().unwrap_or_default()
                );
                let shown = self.ws.lib_sel.is_none() && self.ws.tool_sel.as_deref() == Some(&id);
                if ui.selectable_label(shown, text).clicked() {
                    self.ws.tool_sel = Some(id);
                    self.ws.lib_sel = None;
                }
            }
            if ui
                .add(ActionButton::new("New tool").icon(Icon::Add))
                .clicked()
            {
                self.ws.tool_sel = None;
                self.ws.lib_sel = None;
                self.ws.forms.remove("new-tool");
            }
        });
        ui.add_space(theme::space::S);
        self.library_list_ui(ui);
    }

    /// What is selected in the window: a library tool, a job tool's editor, or a new tool.
    fn tool_detail_ui(&mut self, ui: &mut Ui, tools: &[Value]) {
        if let Some(id) = self.ws.lib_sel.clone() {
            self.library_tool_ui(ui, &id);
            return;
        }
        let fields = tool_fields();
        match self.ws.tool_sel.clone() {
            Some(id) => {
                let Some(i) = tools.iter().position(|t| t["id"] == id) else {
                    return;
                };
                let old = tools.get(i).cloned().unwrap_or_default();
                selection_header(ui, Icon::Tool, &format!("Tool {id}"));
                demo_presets_note(ui, &old);
                self.save_back_ui(ui, &id, &old);
                let key = format!("tool:{id}");
                if let Some(new) = self.form_ui(ui, &key, &old, &fields, "Apply tool") {
                    // A demo preset whose numbers the user changed is no longer demo data.
                    let new = crate::tool_library::presets_changed_lose_demo(&old, &new);
                    let place = Place::At(format!("/tools/{i}"));
                    self.patch_checked(&key, &fields, &place, &old, &new, &format!("tool {id}"));
                    if let Some(new_id) = new["id"].as_str()
                        && self
                            .ws
                            .job
                            .as_ref()
                            .is_some_and(|j| j.position("tools", new_id).is_some())
                    {
                        self.ws.tool_sel = Some(new_id.to_owned());
                    }
                }
                if ui
                    .add(ActionButton::new("Remove tool").icon(Icon::Remove))
                    .clicked()
                {
                    self.begin(Scope::Edit(format!("tool:{id}")));
                    self.edit(
                        "job.edit",
                        json!({
                            "patch": [{ "op": "remove", "path": format!("/tools/{i}") }],
                            "summary": format!("remove tool {id}"),
                        }),
                    );
                }
            }
            None => {
                // A new tool, a flat end mill until the user picks another cutter kind; every
                // dimension must be typed in, and it is not taken for centre cutting until the
                // user says so (a plunge needs a centre-cutting tool). Its T number is the
                // next one the job does not use.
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
                selection_header(ui, Icon::Tool, "New tool");
                if let Some(tool) = self.form_ui(ui, "new-tool", &template, &fields, "Add the tool")
                {
                    let place = Place::Append("/tools".to_owned());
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
                        self.ws.tool_sel = Some(id);
                    }
                }
            }
        }
    }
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

/// The title above an editor: what is selected, with its icon.
fn selection_header(ui: &mut Ui, icon: Icon, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::S;
        theme::icon(
            ui,
            icon,
            theme::size::ICON + 4.0,
            theme::color::ACCENT_STROKE,
        );
        theme::title(ui, text);
    });
}

#[cfg(test)]
mod tests;

mod library_ui;
use library_ui::demo_presets_note;
