//! The inspector of the job tree's nodes besides operations, parts and tools (M2b.17): the
//! machine, a setup (and a new one), the groups of tools and parts, and a setup's program.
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
use crate::labels;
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
/// The Program node's *Calculate* beside its export state when a calculation clears it
/// (M2b.23): what *Calculate setup* runs.
pub const CALCULATE_PROGRAM: &str = "Calculate program";
/// The Program node's export: the save dialog, then the Export tab's export, asking first
/// while the program is out of date (D61, M2b.23).
pub const EXPORT_PROGRAM: &str = "Export program…";

/// The apply button of the job's own editor (nothing selected, M2c.9).
pub const APPLY_JOB: &str = "Apply job";

/// The buttons of a quiet setup's editors (M2c.10: the job's only setup, shown as the job's
/// properties): the first setup's *Add* and *Cancel*, the setup's *Apply* (its *Cancel* is
/// "Cancel properties"). A setup among several keeps "Add the setup", "Cancel new setup" and
/// "Apply setup".
pub const ADD_PROPERTIES: &str = "Add the properties";
pub const CANCEL_NEW_PROPERTIES: &str = "Cancel new properties";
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
    /// comment and the file dialogs' suggested names carry; one `job.edit` of `/meta` once the
    /// validator passes it. A new job starts without one (the ribbon has no field for it).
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
        ];
        let place = Place::At("/meta".to_owned());
        if let Some(new) = self.form_ui(ui, &key, &meta, &fields, &place, APPLY_JOB) {
            self.patch_checked(&key, &fields, &place, &meta, &new, "job name");
        }
        ui.add_space(theme::space::M);
    }

    /// The job's machine (one per job, for every setup) and the axes it has: a choice from
    /// the library, one `job.edit` of `/machine`.
    pub(super) fn machine_editor(&mut self, ui: &mut Ui) {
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
        let mut chosen = current.clone();
        if inline {
            theme::label(ui, format!("Machine: {current} (inline in the job)"));
        } else {
            theme::field_row(ui, theme::FieldRow::new("Machine"), |ui, w| {
                let r = egui::ComboBox::from_id_salt("machine_choice")
                    .selected_text(&current)
                    .width(w)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for id in &ids {
                            ui.selectable_value(&mut chosen, id.clone(), id);
                        }
                    });
                let shown = current.clone();
                r.response.widget_info(move || {
                    let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Machine");
                    info.current_text_value = Some(shown.clone());
                    info
                });
            });
        }
        // The axes and dialect: from the library, or from the inline machine itself.
        let info = self
            .ws
            .machines
            .iter()
            .find(|m| m["id"] == current.as_str())
            .cloned();
        let (dialect, axes) = match (&info, inline) {
            (Some(m), false) => (
                m["dialect"].as_str().unwrap_or_default().to_owned(),
                axes_text(&m["axes"]),
            ),
            _ => {
                let m = &j.job["machine"]["inline"];
                (
                    m["controller"]["dialect"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    axes_text(&m["axes"]),
                )
            }
        };
        if axes.is_empty() {
            theme::status(
                ui,
                theme::Severity::Warning,
                format!("Machine {current} is not in the machine library"),
            );
        } else {
            theme::label(ui, format!("Axes: {}", axes.join(", ")));
            theme::label(ui, format!("Controller dialect: {dialect}"));
        }
        if chosen != current {
            self.begin(Scope::Edit("machine".to_owned()));
            self.edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "replace", "path": "/machine", "value": { "ref": { "id": chosen } } }],
                    "summary": format!("machine {chosen}"),
                }),
            );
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
        if let Some(n) = setup["fixtures"].as_array().map(Vec::len) {
            theme::hint(ui, format!("Fixtures: {n} (kept; edited with job.edit)"));
        }
        ui.add_space(theme::space::XS);
        let around = self.stock_around(Some(&setup));
        let mut fields = setup_fields_in(&parts, &around, self.units());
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
        let place = Place::At(format!("/setups/{i}"));
        if let Some(new) = self.form_ui(ui, &key, &setup, &fields, &place, apply) {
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
    /// is set (M2c.4). G54 is the controllers' power-on work offset.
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
        // The default material of the preferences (M2c.4), a value the user chose; without
        // one the material is asked for.
        if let Some(m) = self.default_material() {
            template["stock"]["material"] = m;
        }
        let around = self.stock_around(None);
        let mut fields = setup_fields_in(&parts, &around, self.units());
        let (add, close) = if quiet {
            editor_heading_about(ui, Icon::Stock, PROPERTIES, Some(PROPERTIES_HINT));
            super::fields::without_setup_name(&mut fields);
            (ADD_PROPERTIES, CANCEL_NEW_PROPERTIES)
        } else {
            editor_heading(ui, Icon::AddSetup, "New setup");
            ("Add the setup", "Cancel new setup")
        };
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
    /// one) and the program (the Toolpaths tab calculates it) are those of their nodes; an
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
    /// placeholder for one): where one is added, and the operations in run order with their
    /// status.
    pub(super) fn operations_overview(&mut self, ui: &mut Ui, setup: &str) {
        let heading = if self.quiet_setup() {
            "Operations".to_owned()
        } else {
            format!("Operations of setup {setup}")
        };
        selection_header(
            ui,
            Icon::Operation,
            &heading,
            Some(
                "Facing, Profile, Pocket and Drill for drawings and flat work, Z-level \
                 roughing, Raster finishing and Waterline for 3D parts: each Add button of \
                 the Toolpaths tab opens the new operation's editor here.",
            ),
        );
        let Some(j) = &self.ws.job else { return };
        let Some(i) = j.setup_index(setup) else {
            return;
        };
        let ops: Vec<(String, String)> = j
            .ops(i)
            .iter()
            .map(|o| {
                let id = o["id"].as_str().unwrap_or_default().to_owned();
                let kind = super::op_kind(o);
                (id, kind)
            })
            .collect();
        if ops.is_empty() {
            theme::label(ui, "No operations yet");
        }
        for (id, kind) in ops {
            let status = self
                .op_status_view(&id)
                .map(|st| format!(" · {}", st.text))
                .unwrap_or_default();
            theme::label(ui, format!("{}{status}", labels::op_name(&id, &kind)));
        }
    }

    /// The job's tools as a group: what they are, and where a tool is added.
    pub(super) fn tools_overview(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        selection_header(
            ui,
            Icon::Tool,
            "Tools of the job",
            Some(
                "The job keeps its own copy of every tool it uses, so it stays complete on its \
                 own. An operation's Tool choice offers the tools of your tool library too, and \
                 copies the one chosen into the job; the tool library's window manages your \
                 library and copies one beforehand (Add to job), Add tool (Job tab) makes a new \
                 one. A tool's row says whether it is linked to your library's, changed, or not \
                 in the library.",
            ),
        );
        let tools = j.job["tools"].as_array().cloned().unwrap_or_default();
        if ui
            .add(ActionButton::new(crate::tool_library::OPEN_FROM_TOOLS).icon(Icon::Library))
            .on_hover_text(
                "Opens your tool library: its tools, Add to job, their T numbers, and the \
                 library's import and export (runs nothing itself)",
            )
            .clicked()
        {
            self.open_library_window();
        }
        if tools.is_empty() {
            theme::label(ui, "No tools yet");
        }
        for t in &tools {
            theme::label(
                ui,
                format!(
                    "T{} {} · {}",
                    crate::form::number_text(&t["tool"]["number"]),
                    t["id"].as_str().unwrap_or_default(),
                    t["tool"]["name"].as_str().unwrap_or_default()
                ),
            );
        }
    }

    /// The job's parts as a group: what they are, and where one is imported and moved.
    pub(super) fn parts_overview(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        selection_header(
            ui,
            Icon::Part,
            "Parts of the job",
            Some(
                "Import part (Geometry tab) adds one; select a part to move, rotate, scale or \
                 mirror it.",
            ),
        );
        let parts = j.job["parts"].as_array().cloned().unwrap_or_default();
        if parts.is_empty() {
            theme::label(ui, "No parts yet");
        }
        for p in &parts {
            let path = p["source"]["path"].as_str().unwrap_or_default();
            theme::label(
                ui,
                format!(
                    "{} · {} · {}",
                    p["id"].as_str().unwrap_or_default(),
                    labels::PART_FORMAT.text(p["source"]["format"].as_str().unwrap_or_default()),
                    labels::file_name(path)
                ),
            )
            .on_hover_text(path);
        }
    }

    /// A setup's program: the state of its calculation, its files, and whether it can be
    /// exported, with the bottom panel's G-code and Verify tabs a click away.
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
            // With one setup, Calculate all is the only Calculate of the ribbon (M2b.19).
            ProgramState::NotCalculated if quiet => {
                "Calculate (Calculate program here, or Calculate all) to generate, post and \
                 verify the program."
            }
            ProgramState::NotCalculated => {
                "Calculate the setup (Calculate setup, Toolpaths tab, or Calculate all) to \
                 generate, post and verify its program."
            }
            ProgramState::OutOfDate => {
                "The job changed since the program was calculated: calculate it again, or \
                 export and let Export recalculate it first."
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
        let files: Vec<(u64, usize)> = self
            .program_files(id)
            .iter()
            .map(|(tool, text)| (*tool, text.lines().count()))
            .collect();
        theme::group_with(ui, Some(Icon::Program), "G-code", |ui| {
            if files.is_empty() {
                theme::hint(
                    ui,
                    "No program: nothing calculated, or the calculation failed.",
                );
            }
            for (tool, lines) in &files {
                theme::label(ui, format!("T{tool}: {lines} lines"));
            }
        });
        let block = self.export_block();
        let mut calculate = false;
        let mut export = false;
        let export_ready = match &block {
            Some(crate::status_bar::ExportBlock::Locked { why, .. }) => {
                Err(format!("Export locked: {why}"))
            }
            _ => self.dialog_ready().map_err(str::to_owned),
        };
        theme::group_with(ui, Some(Icon::Export), "Export state", |ui| {
            match &block {
                Some(b) => {
                    let text = match b {
                        crate::status_bar::ExportBlock::Locked { why, .. } => {
                            format!("Export is locked: {why}")
                        }
                        crate::status_bar::ExportBlock::OutOfDate(_) => b.text(),
                    };
                    theme::status(ui, theme::Severity::Warning, text);
                    // *Calculate* beside a reason a calculation clears (M2b.23).
                    if b.calculate() {
                        calculate = crate::status_bar::calculate_button(
                            ui,
                            CALCULATE_PROGRAM,
                            &self.setup_words(id),
                        );
                    }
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
            };
            let r = ui.add_enabled(
                export_ready.is_ok(),
                ActionButton::new(EXPORT_PROGRAM).icon(Icon::Export),
            );
            let r = match &export_ready {
                Ok(()) if matches!(block, Some(crate::status_bar::ExportBlock::OutOfDate(_))) => r
                    .on_hover_text(
                        "Asks to recalculate the out-of-date program first, then writes it to a \
                         file chosen in the file dialog if the verifier passes it",
                    ),
                Ok(()) => r.on_hover_text(
                    "Writes the program to a file chosen in the file dialog (runs job.run, \
                     which verifies it again)",
                ),
                Err(why) => r.on_disabled_hover_text(why),
            };
            export = r.clicked();
            match &self.panel.last_export {
                Some(Ok(s)) => {
                    theme::status(ui, theme::Severity::Ok, s);
                }
                Some(Err(e)) => {
                    theme::status(ui, theme::Severity::Error, e);
                }
                None => {}
            }
        });
        if calculate {
            self.calculate(vec![id.to_owned()]);
            self.repaint = true;
        }
        if export {
            self.export_dialog();
        }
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
    }
}
