//! The inspector of the job tree's nodes besides operations, parts and tools (M2b.17): the
//! machine, a setup (and a new one), the groups of tools, parts and a setup's operations, and
//! a setup's program.
//! Each edits with the commands its editor ran before the tree: the machine with one
//! `job.edit` of `/machine`, a setup with `job.validate` and `job.edit`.

use super::Place;
use super::editor_heading;
use super::editor_heading_about;
use super::selection_header;
use super::setup_fields_in;
use crate::BottomTab;
use crate::Shell;
use crate::form::Field;
use crate::form::Kind;
use crate::icons::Icon;
use crate::job_tree::ProgramState;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// The Program node's button that shows its G-code in the bottom panel; it runs nothing.
pub const SHOW_GCODE: &str = "Open the G-code tab";
/// The Program node's button that shows its findings in the bottom panel; it runs nothing.
pub const SHOW_REPORT: &str = "Open the Verify tab";

/// The apply button of the job's own editor, the Job node's inspector (M2c.9, M2f.3).
pub const APPLY_JOB: &str = "Apply job";

/// The job's notes in its own editor (M2n.7, `meta.notes`).
pub const NOTES: &str = "Job notes";

/// The buttons of a quiet setup's editors (M2c.10: the job's only setup, shown as the job's
/// properties): the first setup's *Add* and *Close*, the setup's *Apply* (its *Close* is
/// "Close properties"). A setup among several keeps "Add the setup", "Close new setup" and
/// "Apply setup".
pub const ADD_PROPERTIES: &str = "Add the properties";
pub const CLOSE_NEW_PROPERTIES: &str = "Close new properties";
pub const APPLY_PROPERTIES: &str = "Apply properties";

/// The heading of a quiet setup's editor and of its group in the job tree (M2c.10).
const PROPERTIES: &str = "Properties";

/// What a quiet setup's editor says it edits (M2c.10), and where a second setup comes from.
const PROPERTIES_HINT: &str = "The stock the part is cut from, the coordinate origin the \
    program measures from, what holds the stock and the clearance the tool moves at. A second \
    clamping (the part turned over, another fixture) is added in the Job tab.";

/// The axes of a machine in words: "X (linear), Y (linear), Z (linear)".
fn axes_text(axes: &Value) -> Vec<String> {
    axes.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    format!(
                        "{} ({})",
                        x["name"].as_str().unwrap_or_default(),
                        x["kind"].as_str().unwrap_or_default()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

impl Shell {
    /// The job itself, while nothing is selected (M2c.9): its name, which the G-code's first
    /// comment and the file dialogs' suggested names carry, and its notes (M2n.7), which only
    /// the job file carries; one `job.edit` of `/meta` once the validator passes it. A new job starts without one (the ribbon has no field for it).
    pub(super) fn job_editor(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let meta = j.job["meta"].clone();
        if !meta.is_object() {
            return;
        }
        let key = "job".to_owned();
        editor_heading(ui, Icon::NewJob, "Job");
        ui.add_space(theme::space::XS);
        let fields = vec![
            Field::new("Job name", "/name", Kind::Text { required: false })
                .default_text("none")
                .hint("Free text: the G-code names the job by it")
                .tooltip(
                    "The program's first comment names the job by it, and the save and export \
                     dialogs suggest file names from it.",
                ),
            Field::new(NOTES, "/notes", Kind::Text { required: false })
                .omit_empty()
                .default_text("none")
                .hint("Free text kept with the job: the material's batch, what to watch for")
                .tooltip(
                    "Saved in the job file (`meta.notes`) and read back with it. The program \
                     does not carry them, and nothing is calculated from them.",
                ),
        ];
        let place = Place::At("/meta".to_owned());
        if let Some(new) = self.form_ui(ui, &key, &meta, &fields, &place, APPLY_JOB) {
            self.patch_checked(&key, &fields, &place, &meta, &new, "job properties");
        }
        ui.add_space(theme::space::M);
    }

    /// The job's machine (one per job, for every setup): a choice from the library, one
    /// `job.edit` of `/machine`, or the job's own machine, every value of it a field (M2n.1,
    /// `crate::machine_library`).
    pub(super) fn machine_editor(&mut self, ui: &mut Ui) {
        use crate::machine_library as ml;
        let Some(j) = &self.ws.job else { return };
        selection_header(
            ui,
            Icon::Machine,
            "Machine and controller",
            Some(
                "One machine for the whole job: everything is cut on it, and its controller's \
                 dialect writes the G-code.",
            ),
        );
        ui.add_space(theme::space::XS);
        let current = j.machine_id().unwrap_or_default().to_owned();
        let inline = j.job["machine"].get("inline").is_some();
        let ids: Vec<String> = self
            .ws
            .machines
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        // The job's own machine is none of the library's, whatever its id.
        let shown = if inline {
            format!("{current} (in the job)")
        } else {
            current.clone()
        };
        let mut chosen = if inline {
            String::new()
        } else {
            current.clone()
        };
        let was = chosen.clone();
        theme::field_row(ui, theme::FieldRow::new("Machine"), |ui, w| {
            let r = egui::ComboBox::from_id_salt("machine_choice")
                .selected_text(&shown)
                .width(w)
                .truncate()
                .show_ui(ui, |ui| {
                    for id in &ids {
                        ui.selectable_value(&mut chosen, id.clone(), id);
                    }
                });
            let shown = shown.clone();
            r.response.widget_info(move || {
                let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Machine");
                info.current_text_value = Some(shown.clone());
                info
            });
        });
        let info = self
            .ws
            .machines
            .iter()
            .find(|m| m["id"] == current.as_str())
            .cloned();
        let mut open = false;
        let mut edit = false;
        if !inline {
            // The axes and dialect of the library's machine.
            match &info {
                Some(m) => {
                    theme::label(ui, format!("Axes: {}", axes_text(&m["axes"]).join(", ")));
                    theme::label(
                        ui,
                        format!(
                            "Controller dialect: {}",
                            m["dialect"].as_str().unwrap_or_default()
                        ),
                    );
                    // The heads it carries (M2m.15), from the library.
                    let heads = crate::prefs::groups::heads_text(m);
                    theme::label(ui, format!("Heads: {heads}"));
                }
                None => {
                    theme::status(
                        ui,
                        theme::Severity::Warning,
                        format!("Machine {current} is not in the machine library"),
                    );
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if !inline {
                let r = ui.add_enabled(info.is_some(), ActionButton::new(ml::EDIT_IN_JOB));
                edit = if info.is_some() {
                    r.on_hover_text(
                        "Puts the machine's definition into the job, where every value of it \
                         can be changed for this job alone. One undo step",
                    )
                } else {
                    r.on_disabled_hover_text("Choose a machine of the library first")
                }
                .clicked();
            }
            open = ui
                .add(ActionButton::new(ml::OPEN).icon(Icon::Library))
                .on_hover_text("Opens the machine library: its machines, and your own")
                .clicked();
        });
        if chosen != was {
            self.begin(Scope::Edit("machine".to_owned()));
            self.edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "replace", "path": "/machine", "value": { "ref": { "id": chosen } } }],
                    "summary": format!("machine {chosen}"),
                }),
            );
            return;
        }
        if edit {
            self.edit_machine_in_job();
            return;
        }
        if open {
            self.open_machine_library();
        }
        if inline {
            ui.add_space(theme::space::S);
            self.inline_machine_ui(ui);
        }
    }

    /// A setup: its workholding, stock, coordinate origin and clearance, edited together
    /// (`job.validate`, then `job.edit` with what changed). Its stock, origin, workholding and
    /// clearance nodes show the same editor, scrolled to their field.
    pub(super) fn setup_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let parts = j.ids("parts");
        let Some(i) = j.setup_index(id) else { return };
        let Some(setup) = j.setups().get(i).cloned() else {
            return;
        };
        let key = format!("setup:{id}");
        // The job's only setup is quiet (M2c.10): the job's properties, without its name,
        // which matters once there are two.
        let quiet = self.quiet_setup();
        if quiet {
            editor_heading_about(ui, Icon::Stock, PROPERTIES, Some(PROPERTIES_HINT));
        } else {
            editor_heading_about(
                ui,
                Icon::Setup,
                &format!("Setup {id}"),
                Some(
                    "One clamping of the stock: its workholding, stock, coordinate origin and \
                     clearance, and the operations cut in it. It is the active setup: the 3D \
                     view and the bottom panel show it.",
                ),
            );
        }
        ui.add_space(theme::space::XS);
        let around = self.stock_around(Some(&setup));
        let mut fields = setup_fields_in(&parts, &around, self.units(), &self.rotary_axes());
        let apply = if quiet {
            super::fields::without_setup_name(&mut fields);
            APPLY_PROPERTIES
        } else {
            "Apply setup"
        };
        // A form loaded while the setup was quiet has no name to show once there are two: it
        // loads again from the job (a second setup is added in its own editor, so no edit of
        // this one is open then).
        if !quiet
            && self
                .ws
                .forms
                .get(&key)
                .is_some_and(|f| !f.values.contains_key("/id"))
        {
            self.ws.forms.remove(&key);
        }
        // The PCB board preset (M5.9): fills the stock's fields, form-local.
        self.pcb_preset_ui(ui, &key, &setup, &fields);
        // The clearance follows the workholding chosen (M6.16, `crate::rotary`).
        if let Some(form) = self.ws.forms.get_mut(&key) {
            crate::rotary::follow_workholding(form);
        }
        let place = Place::At(format!("/setups/{i}"));
        let applied = self.form_ui(ui, &key, &setup, &fields, &place, apply);
        // The fixtures as edited, in the 3D view (M2l.6).
        if let Some(form) = self.ws.forms.get(&key) {
            let edited = form.clone().build_all(&fields);
            self.show_fixtures(id, &edited);
        }
        // The stock as edited, in the 3D view (M2l.5).
        self.show_draft_stock(&key, &fields);
        if let Some(new) = applied {
            let summary = if quiet {
                "properties".to_owned()
            } else {
                format!("setup {id}")
            };
            self.patch_checked(&key, &fields, &place, &setup, &new, &summary);
        }
    }

    /// A new setup: the stock's size, its material and the coordinate origin must be given;
    /// nothing is assumed but where the part sits in the stock (centred on its top,
    /// [`crate::stock_size`]); the material starts as the preferences' default material, when one
    /// is set (M2c.4). G54 is the controllers' power-on work offset. A setup added beside
    /// another starts from the current setup's stock, offset, origin, workholding and
    /// clearance instead (M2m.15), the preferences' origin still first when one is set.
    ///
    /// A job's first setup is quiet (M2c.10): the job's properties, named `top` (machined from
    /// the top, as a job of one setup is) without asking, since the name matters only once
    /// there are two; its buttons say "properties" ([`ADD_PROPERTIES`]).
    pub(super) fn new_setup_editor(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let parts = j.ids("parts");
        let taken = j.ids("setups");
        let quiet = self.quiet_setup();
        let mut n = taken.len().saturating_add(1);
        while taken.contains(&format!("setup-{n}")) {
            n = n.saturating_add(1);
        }
        let id = if quiet && !taken.iter().any(|t| t == "top") {
            "top".to_owned()
        } else {
            format!("setup-{n}")
        };
        let mut template = json!({
            "id": id,
            "stock": { "shape": { "box": {} } },
            "wcs": { "register": "G54" },
            "operations": [],
        });
        // A further setup starts from the current one (M2m.15): its stock (shape and material),
        // work offset and origin, workholding and clearance, which the next clamping of the
        // same stock mostly shares; its operations, fixtures and the rest are its own.
        let current = self
            .setup
            .as_ref()
            .and_then(|s| j.setup_index(s))
            .and_then(|i| j.setups().get(i))
            .cloned();
        if let Some(c) = &current {
            for key in ["stock", "wcs", "workholding", "clearance"] {
                if let Some(v) = c.get(key) {
                    template[key] = v.clone();
                }
            }
        } else if let Some(m) = self.default_material() {
            // The default material of the preferences (M2c.4), a value the user chose;
            // without one the material is asked for.
            template["stock"]["material"] = m;
        }
        // The origin of the preferences (M2i.12), said under the field while it is kept: a
        // choice the user made for every new setup, before the current setup's.
        let origin = self.default_origin();
        if let Some(o) = &origin {
            template["wcs"]["origin"] = o.clone();
        }
        let around = self.stock_around(None);
        let mut fields = setup_fields_in(&parts, &around, self.units(), &self.rotary_axes());
        let (add, close) = if quiet {
            editor_heading_about(ui, Icon::Stock, PROPERTIES, Some(PROPERTIES_HINT));
            super::fields::without_setup_name(&mut fields);
            (ADD_PROPERTIES, CLOSE_NEW_PROPERTIES)
        } else {
            editor_heading(ui, Icon::AddSetup, "New setup");
            ("Add the setup", "Close new setup")
        };
        self.pcb_preset_ui(ui, "new-setup", &template, &fields);
        if let Some(o) = &origin {
            let chosen = match o {
                Value::String(s) => s.clone(),
                _ => "stock_corner".to_owned(),
            };
            let form = self.form_mut("new-setup", &template, &fields);
            form.sources
                .entry("/wcs/origin".to_owned())
                .or_insert((chosen, crate::prefs::new_op::SOURCE.to_owned()));
        }
        if let Some(form) = self.ws.forms.get_mut("new-setup") {
            crate::rotary::follow_workholding(form);
        }
        let place = Place::Append("/setups".to_owned());
        let (built, cancel) = self.form_ui_with(
            ui,
            "new-setup",
            &template,
            &fields,
            &place,
            add,
            Some(close),
        );
        if cancel {
            self.ws.forms.remove("new-setup");
            self.select(Selection::None);
            return;
        }
        // The stock as edited, in the 3D view (M2l.5).
        self.show_draft_stock("new-setup", &fields);
        let Some(setup) = built else { return };
        if !self.validated("new-setup", &fields, &place, &setup) {
            return;
        }
        let id = setup["id"].as_str().unwrap_or_default().to_owned();
        let summary = if quiet {
            "add the properties".to_owned()
        } else {
            format!("add setup {id}")
        };
        let p = json!({
            "patch": [{ "op": "add", "path": "/setups/-", "value": setup }],
            "summary": summary,
        });
        if self.edit("job.edit", p).is_some() {
            self.ws.forms.remove("new-setup");
            self.select(Selection::Setup(id));
        }
    }

    /// A placeholder row of the job tree (M2b.18): where its step is done. The new setup's
    /// editor, the machine's choice, the parts (the Geometry tab imports
    /// one) and the program (the program bar calculates it) are those of their nodes; an
    /// operation to add says where its kind is chosen. Nothing here runs a command that the
    /// editor shown would not run.
    pub(super) fn todo_inspector(&mut self, ui: &mut Ui, todo: &crate::job_tree::Todo) {
        use crate::job_tree::Todo;
        let item = self.todos().into_iter().find(|i| i.todo == *todo);
        if let Some(i) = &item
            && !matches!(todo, Todo::Setup)
        {
            // Where the step is done, in the line's tooltip (M2d.3): the editor below is that
            // place.
            theme::icon_text(
                ui,
                Icon::Info,
                theme::color::ACCENT_HIGHLIGHT,
                format!("To do: {} ({})", i.what, i.why),
            )
            .on_hover_text(&i.place);
            ui.add_space(theme::space::XS);
        }
        match todo {
            Todo::Machine => self.machine_editor(ui),
            Todo::Part => self.parts_overview(ui),
            Todo::Setup => self.new_setup_editor(ui),
            Todo::Operation(s) => self.operations_overview(ui, s),
            Todo::Calculate(s) => self.program_inspector(ui, s),
        }
    }

    /// A setup's operations as a group (its Operations row in the job tree, M2c.6, and the
    /// placeholder for one): its name and how many, nothing else (D62, M2f.4: its rows are the
    /// list); where one is added is in the heading's tooltip.
    pub(super) fn operations_overview(&mut self, ui: &mut Ui, setup: &str) {
        let heading = if self.quiet_setup() {
            "Operations".to_owned()
        } else {
            format!("Operations of setup {setup}")
        };
        let count = self
            .ws
            .job
            .as_ref()
            .and_then(|j| Some(j.ops(j.setup_index(setup)?).len()))
            .unwrap_or(0);
        selection_header(
            ui,
            Icon::Operation,
            &heading,
            Some(
                "Facing, Profile, Pocket and Drill for drawings and flat work, Z-level \
                 roughing, Raster finishing and Waterline for 3D parts: each Add button of \
                 the Toolpaths tab opens the new operation's editor here. The rows under this \
                 heading in the job tree are the operations in run order, with their states.",
            ),
        );
        theme::label(ui, count_text(count, "operation", "operations"));
    }

    /// The job's tools as a group: its name and how many (D62, M2f.4); what the job's tools
    /// are, how they stand to the user's tool library and where one is added is in the
    /// heading's tooltip.
    pub(super) fn tools_overview(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let count = j.ids("tools").len();
        selection_header(
            ui,
            Icon::Tool,
            "Tools of the job",
            Some(
                "The job keeps its own copy of every tool it uses, so it stays complete on its \
                 own. An operation's Tool choice offers the tools of your tool library too, and \
                 copies the one chosen into the job; the tool library's window (Job tab) \
                 manages your library and copies one beforehand (Add to job), Add tool (Job \
                 tab) makes a new one. The tools stand under the library each is from, or \
                 under Not in a library; a tool from a library is refreshed from it when \
                 the job is opened, and a library's row opens it in the tool library's \
                 window. The job's lasers follow its tools; Add laser head in the New tool editor \
                 makes one on a machine with a laser head.",
            ),
        );
        theme::label(ui, count_text(count, "tool", "tools"));
        let lasers = self.ws.job.as_ref().map_or(0, |j| j.ids("lasers").len());
        if lasers > 0 {
            theme::label(ui, count_text(lasers, "laser", "lasers"));
        }
    }

    /// The job's parts as a group: its name and how many (D62, M2f.4); where one is imported
    /// and moved is in the heading's tooltip.
    pub(super) fn parts_overview(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let count = j.ids("parts").len();
        selection_header(
            ui,
            Icon::Part,
            "Parts of the job",
            Some(
                "Import part (Geometry tab) adds one; select a part to move, rotate, scale or \
                 mirror it.",
            ),
        );
        theme::label(ui, count_text(count, "part", "parts"));
    }

    /// A setup's program (D62, M2f.4): the state of its calculation, its files, and whether
    /// it can be exported and why not, with links to the bottom panel's G-code and Verify tabs
    /// where it is shown at length. A program is a result of its setup, so its inspector
    /// changes nothing: calculating, simulating and exporting are the program bar's (M2g.10).
    /// It offers *Send to machine* (M2k.1, D148), enabled exactly when Export is, for the
    /// selected setup's program.
    pub(super) fn program_inspector(&mut self, ui: &mut Ui, id: &str) {
        let quiet = self.quiet_setup();
        let heading = if quiet {
            "Program".to_owned()
        } else {
            format!("Program of setup {id}")
        };
        selection_header(ui, Icon::Program, &heading, None);
        let state = self.program_state(id);
        let st = state.status();
        let what = match &state {
            ProgramState::NoOperations if quiet => "Add an operation (Toolpaths tab) first.",
            ProgramState::NoOperations => "Add an operation to the setup (Toolpaths tab) first.",
            // With one setup, Calculate all is the program bar's only Calculate (M2b.19).
            ProgramState::NotCalculated if quiet => {
                "Calculate all (in the program bar under the 3D view) generates, posts and \
                 verifies the program."
            }
            ProgramState::NotCalculated => {
                "Calculate setup or Calculate all (in the program bar under the 3D view) \
                 generates, posts and verifies its program."
            }
            ProgramState::OutOfDate => {
                "The job changed since the program was calculated: calculate it again, or \
                 export and let Export recalculate it first."
            }
            ProgramState::ToVerify => {
                "Every operation's toolpath is as calculated, but the program changed since \
                 (feeds, the machine, the run order): calculate it again to post and verify \
                 it, which plans nothing anew, or export and let Export recalculate it first."
            }
            ProgramState::Judged(v) if v.passed() => {
                "Generated, posted and verified by the oracle: the Verify tab lists its findings."
            }
            ProgramState::Judged(_) => {
                "The last calculation failed: the Verify tab and the Messages tab say why."
            }
        };
        // The state stays in view; what it means and what to do, in its tooltip (M2d.3).
        theme::icon_text(ui, st.icon, st.color, format!("Status: {}", st.text)).on_hover_text(what);
        ui.add_space(theme::space::XS);
        // Each file by the name `job.run` gives it (`T1`, or `1.T1` when a tool comes back).
        let files: Vec<(String, usize)> = self
            .program_file_names(id)
            .into_iter()
            .zip(self.program_files(id))
            .map(|(name, (_, text))| (name, text.lines().count()))
            .collect();
        theme::group_with(ui, Some(Icon::Program), "G-code", |ui| {
            if files.is_empty() {
                theme::hint(
                    ui,
                    "No program: nothing calculated, or the calculation failed.",
                );
            }
            for (name, lines) in &files {
                theme::label(ui, format!("{name}: {lines} lines"));
            }
        });
        let block = self.export_block();
        theme::group_with(ui, Some(Icon::Export), "Export state", |ui| match &block {
            Some(b) => {
                let text = match b {
                    crate::status_bar::ExportBlock::Locked { why, .. } => {
                        format!("Export is locked: {why}")
                    }
                    crate::status_bar::ExportBlock::OutOfDate(_) => b.text(),
                };
                theme::status(ui, theme::Severity::Warning, text);
            }
            None => {
                theme::status(
                    ui,
                    theme::Severity::Ok,
                    if quiet {
                        "Ready: verified".to_owned()
                    } else {
                        format!("Ready: setup {id} verified")
                    },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(ActionButton::new(SHOW_GCODE).icon(Icon::Program))
                .on_hover_text("Shows the program's text in the bottom panel (runs no command)")
                .clicked()
            {
                self.show_tab(BottomTab::Gcode);
            }
            if ui
                .add(ActionButton::new(SHOW_REPORT).icon(Icon::Report))
                .on_hover_text("Shows the program's findings in the bottom panel (runs no command)")
                .clicked()
            {
                self.show_tab(BottomTab::Verify);
            }
        });
        // The selected setup's program goes to the sender, as the ribbon's button sends it.
        if self.setup.as_deref() == Some(id) {
            let ready = self.send_ready();
            let r = ui.add_enabled(
                ready.is_ok(),
                ActionButton::new(crate::send::SEND).icon(Icon::Machine),
            );
            let r = match &ready {
                Ok(()) => r.on_hover_text(crate::ribbon::what(crate::send::SEND).unwrap_or("")),
                Err(why) => r.on_disabled_hover_text(why),
            };
            if r.clicked() {
                self.send_to_machine();
            }
        }
    }
}

/// "1 operation", "3 operations", "No operations yet": a collection's count in its heading's
/// inspector (M2f.4).
fn count_text(n: usize, one: &str, many: &str) -> String {
    match n {
        0 => format!("No {many} yet"),
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}
