//! The left panel (architecture §9.1, D42), two tabs: **Setup** (machine and its axes,
//! workholding, stock, coordinate origin, clearance) and **Geometry & operations** (the parts
//! and the operations of the selected setup in run order, each with its status).

use crate::LeftTab;
use crate::Shell;
use crate::editors::Place;
use crate::editors::kind_icon;
use crate::editors::op_kind;
use crate::editors::setup_fields;
use crate::icons::Icon;
use crate::labels;
use crate::theme;
use crate::workspace::OpStatus;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// How an operation's status looks in lists and the inspector: its icon and colour.
pub(crate) fn status_look(status: &OpStatus) -> (Icon, egui::Color32) {
    match status {
        OpStatus::Verified => (Icon::Verified, theme::color::OK),
        OpStatus::Failed(_) => (Icon::Error, theme::color::ERROR),
        OpStatus::OutOfDate => (Icon::OutOfDate, theme::color::WARNING),
        OpStatus::Disabled => (Icon::Disabled, theme::color::HINT),
    }
}

impl Shell {
    pub(crate) fn left_ui(&mut self, ui: &mut Ui) {
        theme::tabs(ui, &mut self.left, &LeftTab::ALL, LeftTab::label);
        ui.add_space(theme::space::S);
        if self.ws.job.is_none() {
            theme::label(ui, "No job open: create or open one in the Job tab");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("left_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match self.left {
                LeftTab::Setup => self.setup_tab(ui),
                LeftTab::GeometryOps => self.geometry_ops_tab(ui),
            });
    }

    fn setup_tab(&mut self, ui: &mut Ui) {
        theme::group_with(ui, Some(Icon::Machine), "Machine and controller", |ui| {
            self.machine_ui(ui)
        });
        let Some(j) = &self.ws.job else { return };
        let parts = j.ids("parts");
        if self.ws.new_setup {
            let taken = j.ids("setups");
            let mut n = taken.len().saturating_add(1);
            while taken.contains(&format!("setup-{n}")) {
                n = n.saturating_add(1);
            }
            // A new setup: the stock's size, its material and the coordinate origin must be
            // given; nothing is assumed. G54 is the controllers' power-on work offset.
            let template = json!({
                "id": format!("setup-{n}"),
                "stock": { "shape": { "box": {} } },
                "wcs": { "register": "G54" },
                "operations": [],
            });
            setup_header(ui, "New setup");
            let fields = setup_fields(&parts, true);
            let (built, cancel) = self.form_ui_with(
                ui,
                "new-setup",
                &template,
                &fields,
                "Add the setup",
                Some("Cancel new setup"),
            );
            if cancel {
                self.ws.new_setup = false;
                self.ws.forms.remove("new-setup");
                return;
            }
            if let Some(setup) = built {
                let place = Place::Append("/setups".to_owned());
                if !self.validated("new-setup", &fields, &place, &setup) {
                    return;
                }
                let id = setup["id"].as_str().unwrap_or_default().to_owned();
                let p = json!({
                    "patch": [{ "op": "add", "path": "/setups/-", "value": setup }],
                    "summary": format!("add setup {id}"),
                });
                if self.edit("job.edit", p).is_some() {
                    self.ws.new_setup = false;
                    self.ws.forms.remove("new-setup");
                    self.setup = Some(id);
                }
            }
            return;
        }
        let Some(i) = self.setup_index() else {
            theme::label(ui, "The job has no setup yet: Add setup (Job tab)");
            theme::hint(
                ui,
                "A setup is one clamping of the stock: its workholding, stock, coordinate \
                 origin and clearance, and the operations cut in it.",
            );
            return;
        };
        let Some(setup) = j.setups().get(i).cloned() else {
            return;
        };
        let id = setup["id"].as_str().unwrap_or_default().to_owned();
        setup_header(ui, &format!("Setup {id}"));
        if let Some(n) = setup["fixtures"].as_array().map(Vec::len) {
            theme::hint(ui, format!("Fixtures: {n} (kept; edited with job.edit)"));
        }
        let fields = setup_fields(&parts, false);
        let key = format!("setup:{id}");
        if let Some(new) = self.form_ui(ui, &key, &setup, &fields, "Apply setup") {
            let place = Place::At(format!("/setups/{i}"));
            let summary = format!("setup {id}");
            self.patch_checked(&key, &fields, &place, &setup, &new, &summary);
        }
    }

    /// The job's machine (one per job, for every setup) and the axes it has.
    fn machine_ui(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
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
                    let mut info =
                        egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Machine");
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
                m["axes"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| {
                                format!(
                                    "{} ({})",
                                    x["name"].as_str().unwrap_or_default(),
                                    x["kind"].as_str().unwrap_or_default()
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            ),
            _ => {
                let m = &j.job["machine"]["inline"];
                (
                    m["controller"]["dialect"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    m["axes"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|x| {
                                    format!(
                                        "{} ({})",
                                        x["name"].as_str().unwrap_or_default(),
                                        x["kind"].as_str().unwrap_or_default()
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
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
            self.begin(crate::messages::Scope::Edit("machine".to_owned()));
            self.edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "replace", "path": "/machine", "value": { "ref": { "id": chosen } } }],
                    "summary": format!("machine {chosen}"),
                }),
            );
        }
    }

    fn geometry_ops_tab(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let parts = j.job["parts"].as_array().cloned().unwrap_or_default();
        let mut select = None;
        let selection = self.ws.selection.clone();
        theme::group_with(ui, Some(Icon::Part), "Parts", |ui| {
            if parts.is_empty() {
                theme::hint(ui, "No parts: Import part (Geometry tab)");
            }
            for p in &parts {
                let id = p["id"].as_str().unwrap_or_default().to_owned();
                // The format in words; the file's name and whole path on hovering it.
                let text = format!(
                    "{id} · {} · {}",
                    labels::PART_FORMAT.text(p["source"]["format"].as_str().unwrap_or_default()),
                    p["units_in_file"].as_str().unwrap_or("mm")
                );
                let path = p["source"]["path"].as_str().unwrap_or_default();
                let selected = selection == Selection::Part(id.clone());
                if ui
                    .selectable_label(selected, text)
                    .on_hover_text(format!("{}\n{path}", labels::file_name(path)))
                    .clicked()
                {
                    select = Some(Selection::Part(id.clone()));
                }
                if let Some(note) = self.picked_note_for_part(&id) {
                    picked_note(ui, note);
                }
            }
        });
        let Some(s) = self.setup_index() else {
            theme::label(ui, "No setup: Add setup (Job tab)");
            if let Some(sel) = select {
                self.ws.selection = sel;
            }
            return;
        };
        let setup_id = self.setup.clone().unwrap_or_default();
        let ops: Vec<(Value, OpStatus)> = j
            .ops(s)
            .iter()
            .map(|op| {
                let id = op["id"].as_str().unwrap_or_default();
                let status = self.op_status(id).unwrap_or(OpStatus::OutOfDate);
                (op.clone(), status)
            })
            .collect();
        let title = format!("Operations of {setup_id}, in run order");
        theme::group_with(ui, Some(Icon::Operation), &title, |ui| {
            if ops.is_empty() {
                theme::hint(ui, "No operations: add one in the Toolpaths tab");
            }
            for (op, status) in &ops {
                let id = op["id"].as_str().unwrap_or_default().to_owned();
                let kind = op_kind(op);
                let text = format!(
                    "{} · {}",
                    labels::op_name(&id, &kind),
                    op["tool"].as_str().unwrap_or_default()
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XS + 1.0;
                    theme::icon(ui, kind_icon(&kind), theme::size::ICON, theme::color::LABEL);
                    let selected = selection == Selection::Op(id.clone());
                    if ui.selectable_label(selected, text).clicked() {
                        select = Some(Selection::Op(id.clone()));
                    }
                    let (icon, color) = status_look(status);
                    theme::icon_text(ui, icon, color, status.label());
                });
                if let Some(note) = self.picked_note_for_op(&id) {
                    picked_note(ui, note);
                }
            }
        });
        if let Some(sel) = select {
            self.ws.selection = sel;
        }
    }
}

/// What the 3D view picked of a row's item (M2b.6), under the row in the accent colour.
fn picked_note(ui: &mut Ui, note: String) {
    ui.horizontal(|ui| {
        ui.add_space(theme::space::L);
        theme::icon_text(ui, Icon::ViewIso, theme::color::ACCENT_HIGHLIGHT, note);
    });
}

/// The title above the setup's editor.
fn setup_header(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::S;
        theme::icon(
            ui,
            Icon::Setup,
            theme::size::ICON + 4.0,
            theme::color::ACCENT_STROKE,
        );
        theme::title(ui, text);
    });
}
