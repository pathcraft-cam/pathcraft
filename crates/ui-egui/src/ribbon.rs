//! The ribbon (architecture §9.1, D42): tabs, the strip beside them that stays visible on every
//! tab (setup selector, Calculate all, job status) and each tab's actions. Every button runs a
//! registry command; its tooltip names the command. What the actions report goes to the
//! Messages tab ([`crate::messages`]).

use crate::RibbonTab;
use crate::Shell;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::theme::Tone;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// The operation kinds the Toolpaths tab adds, as the job format names them.
pub const OP_KINDS: [(&str, &str); 7] = [
    ("facing", "Add facing"),
    ("profile", "Add profile"),
    ("pocket", "Add pocket"),
    ("drill", "Add drill"),
    ("zlevel", "Add Z-level roughing"),
    ("dropcutter", "Add raster finishing"),
    ("waterline", "Add waterline"),
];

/// The icon of a ribbon or strip button, by its label.
pub(crate) fn action_icon(label: &str) -> Option<Icon> {
    Some(match label {
        "New job" => Icon::NewJob,
        "Open" | "Open…" => Icon::Open,
        "Save" => Icon::Save,
        "Save as" | "Save as…" => Icon::SaveAs,
        "Undo" => Icon::Undo,
        "Redo" => Icon::Redo,
        "Add setup" => Icon::AddSetup,
        "Remove setup" => Icon::RemoveSetup,
        "Edit tools" => Icon::Tool,
        "Import part" | "Import part…" => Icon::Import,
        "Add facing" => Icon::Facing,
        "Add profile" => Icon::Profile,
        "Add pocket" => Icon::Pocket,
        "Add drill" => Icon::Drill,
        // The 3D operations share the generic operation icon until they have their own.
        "Add Z-level roughing" | "Add raster finishing" | "Add waterline" => Icon::Operation,
        "Move up" => Icon::MoveUp,
        "Move down" => Icon::MoveDown,
        "Remove operation" => Icon::Remove,
        "Calculate setup" | "Calculate all" => Icon::Calculate,
        "Export G-code" | "Export G-code…" => Icon::Export,
        _ => return None,
    })
}

/// The primary action of its part of the ribbon: drawn in the accent colour.
fn tone(label: &str) -> Tone {
    match label {
        "Calculate all" | "Calculate setup" | "Export G-code" => Tone::Primary,
        _ => Tone::Normal,
    }
}

/// The button of a ribbon or strip action: its icon, in the accent colour for the primary one.
pub(crate) fn action_button(label: &str) -> ActionButton<'_> {
    let b = ActionButton::new(label).tone(tone(label));
    match action_icon(label) {
        Some(i) => b.icon(i),
        None => b,
    }
}

/// A button that runs commands; disabled with a reason, the commands as its tooltip (from
/// [`crate::actions`], the table the UI tests check every action against).
pub(crate) fn action(ui: &mut Ui, label: &str, enabled: Result<(), &str>) -> bool {
    let r = ui.add_enabled(enabled.is_ok(), action_button(label));
    let r = match enabled {
        Ok(()) => match crate::actions::tooltip(label) {
            Some(t) => r.on_hover_text(t),
            None => r,
        },
        Err(why) => r.on_disabled_hover_text(why),
    };
    r.clicked()
}

/// A text field with a visible label that is also its accessibility label.
pub(crate) fn labelled_text(ui: &mut Ui, label: &str, text: &mut String, width: f32) {
    theme::labelled_text_edit(ui, label, text, width);
}

impl Shell {
    pub(crate) fn ribbon_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            theme::tabs(ui, &mut self.ribbon, &RibbonTab::ALL, RibbonTab::label);
            ui.add_space(theme::space::L);
            theme::divider(ui);
            ui.add_space(theme::space::S);
            self.strip_ui(ui);
        });
        ui.add_space(theme::space::XS);
        ui.horizontal_wrapped(|ui| match self.ribbon {
            RibbonTab::Job => self.job_tab(ui),
            RibbonTab::Geometry => self.geometry_tab(ui),
            RibbonTab::Toolpaths => self.toolpaths_tab(ui),
            RibbonTab::Export => self.export_tab(ui),
            RibbonTab::Simulation => {
                theme::hint(ui, self.ribbon.placeholder());
            }
        });
    }

    /// The strip beside the tabs (§9.1): visible on every tab.
    fn strip_ui(&mut self, ui: &mut Ui) {
        let selected = self.setup.clone().unwrap_or_else(|| "no setup".to_owned());
        egui::ComboBox::from_label("Active setup")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for s in &self.setups {
                    ui.selectable_value(&mut self.setup, Some(s.clone()), s);
                }
            });
        let (_, all) = self.out_of_date();
        let enabled = match &self.ws.job {
            None => Err("Open a job first"),
            Some(_) if all == 0 => Err("The job has no enabled operations"),
            Some(_) => Ok(()),
        };
        if action(ui, "Calculate all", enabled) {
            let setups = self.setups.clone();
            self.calculate(setups);
        }
        let (stale, all) = self.out_of_date();
        let (icon, color) = match (&self.ws.job, stale) {
            (None, _) => (Icon::Info, theme::color::HINT),
            (Some(_), 0) if all > 0 => (Icon::Verified, theme::color::OK),
            (Some(_), 0) => (Icon::Info, theme::color::LABEL),
            (Some(_), _) => (Icon::OutOfDate, theme::color::WARNING),
        };
        theme::icon_text(ui, icon, color, self.job_status());
    }

    fn job_tab(&mut self, ui: &mut Ui) {
        let ids: Vec<String> = self
            .ws
            .machines
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        if self.ws.new_machine.is_empty()
            && let Some(first) = ids.first()
        {
            self.ws.new_machine = first.clone();
        }
        egui::ComboBox::from_label("Machine for a new job")
            .selected_text(self.ws.new_machine.clone())
            .show_ui(ui, |ui| {
                for id in &ids {
                    ui.selectable_value(&mut self.ws.new_machine, id.clone(), id);
                }
            });
        labelled_text(ui, "Job name", &mut self.ws.new_name, 100.0);
        let machine = if self.ws.new_machine.is_empty() {
            Err("The machine library is empty")
        } else {
            Ok(())
        };
        if action(ui, "New job", machine) {
            let p = json!({
                "machine": self.ws.new_machine,
                "name": self.ws.new_name,
                "discard": self.ws.discard,
            });
            self.open_job("job.new", p);
        }
        theme::divider(ui);
        // The native dialogs (M2b.5); the typed path below stays.
        let dialog = self.dialog_ready();
        if action(ui, "Open…", dialog) {
            self.open_dialog();
        }
        self.recent_menu(ui);
        theme::divider(ui);
        labelled_text(ui, "Job file", &mut self.ws.file_path, 220.0);
        let path_given = if self.ws.file_path.trim().is_empty() {
            Err("Type the job file's path first")
        } else {
            Ok(())
        };
        if action(ui, "Open", path_given) {
            let path = self.ws.file_path.trim().to_owned();
            self.open_job_file(&path);
        }
        let has_job = if self.ws.job.is_some() {
            Ok(())
        } else {
            Err("Open a job first")
        };
        let has_path = match &self.ws.job {
            Some(j) if j.path.is_some() => Ok(()),
            Some(_) => Err("The job has no file yet: use Save as"),
            None => Err("Open a job first"),
        };
        if action(ui, "Save", has_path) {
            self.save_job();
        }
        if action(ui, "Save as", has_job.and(path_given)) {
            let path = self.ws.file_path.trim().to_owned();
            self.save_job_to(&path);
        }
        if action(ui, "Save as…", has_job.and(dialog)) {
            self.save_as_dialog();
        }
        ui.checkbox(&mut self.ws.discard, "Discard unsaved edits");
        theme::divider(ui);
        let undo = match &self.ws.job {
            Some(j) if !j.undo.is_empty() => Ok(()),
            _ => Err("Nothing to undo"),
        };
        let redo = match &self.ws.job {
            Some(j) if !j.redo.is_empty() => Ok(()),
            _ => Err("Nothing to redo"),
        };
        if action(ui, "Undo", undo) {
            self.begin(Scope::History);
            self.edit("job.undo", json!({}));
        }
        if action(ui, "Redo", redo) {
            self.begin(Scope::History);
            self.edit("job.redo", json!({}));
        }
        theme::divider(ui);
        if action(ui, "Add setup", has_job) {
            self.ws.new_setup = true;
            self.left = crate::LeftTab::Setup;
        }
        let setup = match self.setup_index() {
            Some(_) => Ok(()),
            None => Err("Select a setup first"),
        };
        if action(ui, "Remove setup", setup)
            && let Some(i) = self.setup_index()
        {
            let id = self.setup.clone().unwrap_or_default();
            self.begin(Scope::Edit(format!("setup:{id}")));
            self.edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "remove", "path": format!("/setups/{i}") }],
                    "summary": format!("remove setup {id}"),
                }),
            );
        }
        if ui
            .add_enabled(has_job.is_ok(), action_button("Edit tools"))
            .clicked()
        {
            self.ws.tools_open = !self.ws.tools_open;
        }
    }

    /// `job.new` or `job.open`; a different job starts with nothing calculated, and the
    /// messages about the job it replaced go to Earlier. False when the command failed (its
    /// error is in the Messages tab).
    pub(crate) fn open_job(&mut self, id: &str, params: Value) -> bool {
        self.begin(Scope::Job);
        self.open_job_in(id, params)
    }

    /// [`Shell::open_job`] within the action under way (an import or a drop that starts a
    /// job): what that action reported before stays.
    pub(crate) fn open_job_in(&mut self, id: &str, params: Value) -> bool {
        if self.act(id, params).is_none() {
            return false;
        }
        self.msgs.new_job();
        self.ws.calcs.clear();
        self.ws.last_result = None;
        self.ws.selection = Selection::None;
        self.ws.new_setup = false;
        self.ws.tool_sel = None;
        self.ws.forms.clear();
        self.refresh();
        true
    }

    fn geometry_tab(&mut self, ui: &mut Ui) {
        let has_job = if self.ws.job.is_some() {
            Ok(())
        } else {
            Err("Open a job first")
        };
        // The native dialog (M2b.5); the typed path beside it stays.
        if action(ui, "Import part…", has_job.and(self.dialog_ready())) {
            self.import_dialog();
        }
        theme::divider(ui);
        labelled_text(ui, "Part file", &mut self.ws.import_path, 220.0);
        let ok = match (&self.ws.job, self.ws.import_path.trim().is_empty()) {
            (None, _) => Err("Open a job first"),
            (_, true) => Err("Type the part file's path first"),
            _ => Ok(()),
        };
        if action(ui, "Import part", ok) {
            let path = self.ws.import_path.trim().to_owned();
            self.import_into_job(&path);
        }
        ui.checkbox(&mut self.ws.import_inch, "File in inches");
        theme::divider(ui);
        theme::hint(
            ui,
            "Move, rotate, scale, mirror: select a part and edit its transform",
        );
    }

    /// `part.import` reads the file and reports its hash; `job.edit` adds it to the job. False
    /// when either failed (the error is in the Messages tab). Within the action under way: its
    /// callers begin it ([`Shell::import_into_job`] an import, a drop its own).
    pub(crate) fn import_part_at(&mut self, path: &str) -> bool {
        let units = if self.ws.import_inch { "inch" } else { "mm" };
        let Some(v) = self.act(
            "part.import",
            json!({ "path": path, "units_in_file": units }),
        ) else {
            return false;
        };
        let sha = v["value"]["sha256"].as_str().unwrap_or_default().to_owned();
        let ext = path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let stem = path
            .rsplit(['/', '\\'])
            .next()
            .and_then(|n| n.rsplit_once('.').map(|(s, _)| s))
            .unwrap_or("part");
        let taken = self
            .ws
            .job
            .as_ref()
            .map(|j| j.ids("parts"))
            .unwrap_or_default();
        let base: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let base = if base.is_empty() {
            "part".to_owned()
        } else {
            base
        };
        let mut id = base.clone();
        let mut n = 2;
        while taken.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let part = json!({
            "id": id,
            "source": { "path": path, "sha256": sha, "format": ext },
            "units_in_file": units,
        });
        let summary = format!("import part {id}");
        let added = self
            .edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "add", "path": "/parts/-", "value": part }],
                    "summary": summary,
                }),
            )
            .is_some();
        if added {
            self.ws.selection = Selection::Part(id);
        }
        added
    }

    fn toolpaths_tab(&mut self, ui: &mut Ui) {
        let setup = match (&self.ws.job, self.setup_index()) {
            (None, _) => Err("Open a job first"),
            (_, None) => Err("Add a setup first"),
            _ => Ok(()),
        };
        for (kind, label) in OP_KINDS {
            if action(ui, label, setup) {
                self.ws.selection = Selection::NewOp(kind.to_owned());
                self.ws.forms.remove("new-op");
                self.left = crate::LeftTab::GeometryOps;
            }
        }
        theme::divider(ui);
        let selected = match (&self.ws.selection, &self.ws.job) {
            (Selection::Op(id), Some(j)) => j.find_op(id).map(|(s, o)| (id.clone(), s, o)),
            _ => None,
        };
        let len = selected
            .as_ref()
            .and_then(|(_, s, _)| self.ws.job.as_ref().map(|j| j.ops(*s).len()))
            .unwrap_or(0);
        let up = match &selected {
            None => Err("Select an operation first"),
            Some((_, _, 0)) => Err("It runs first already"),
            Some(_) => Ok(()),
        };
        let down = match &selected {
            None => Err("Select an operation first"),
            Some((_, _, o)) if o + 1 >= len => Err("It runs last already"),
            Some(_) => Ok(()),
        };
        let any = if selected.is_some() {
            Ok(())
        } else {
            Err("Select an operation first")
        };
        if action(ui, "Move up", up)
            && let Some((id, _, o)) = &selected
        {
            self.begin(Scope::Edit(format!("op:{id}")));
            self.edit("op.move", json!({ "id": id, "index": o.saturating_sub(1) }));
        }
        if action(ui, "Move down", down)
            && let Some((id, _, o)) = &selected
        {
            self.begin(Scope::Edit(format!("op:{id}")));
            self.edit("op.move", json!({ "id": id, "index": o + 1 }));
        }
        if action(ui, "Remove operation", any)
            && let Some((id, _, _)) = &selected
        {
            self.begin(Scope::Edit(format!("op:{id}")));
            self.edit("op.remove", json!({ "id": id }));
        }
        theme::divider(ui);
        if action(ui, "Calculate setup", setup)
            && let Some(id) = self.setup.clone()
        {
            self.calculate(vec![id]);
        }
    }
}
