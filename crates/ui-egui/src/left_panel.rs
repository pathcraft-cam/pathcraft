//! The left panel (architecture §9.1, D42), two tabs: **Setup** (machine and its axes,
//! workholding, stock, coordinate origin, clearance) and **Geometry & operations** (the parts
//! and the operations of the selected setup in run order, each with its status).

use crate::LeftTab;
use crate::Shell;
use crate::editors::op_kind;
use crate::editors::setup_fields;
use crate::workspace::OpStatus;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

impl Shell {
    pub(crate) fn left_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for tab in LeftTab::ALL {
                ui.selectable_value(&mut self.left, tab, tab.label());
            }
        });
        ui.separator();
        if self.ws.job.is_none() {
            ui.weak("No job open: create or open one in the Job tab");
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
        self.machine_ui(ui);
        ui.separator();
        let Some(j) = &self.ws.job else { return };
        let parts = j.ids("parts");
        if self.ws.new_setup {
            let taken = j.ids("setups");
            let mut n = taken.len().saturating_add(1);
            while taken.contains(&format!("setup-{n}")) {
                n = n.saturating_add(1);
            }
            // A new setup: the stock's size must be typed in; nothing is assumed.
            let template = json!({
                "id": format!("setup-{n}"),
                "stock": { "shape": { "box": {} }, "material": "aluminium" },
                "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
                "operations": [],
            });
            ui.strong("New setup");
            let fields = setup_fields(&parts, true);
            let built = self.form_ui(ui, "new-setup", &template, &fields, "Add the setup");
            if ui.button("Cancel new setup").clicked() {
                self.ws.new_setup = false;
                self.ws.forms.remove("new-setup");
                return;
            }
            if let Some(setup) = built {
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
            ui.weak("The job has no setup yet: Add setup (Job tab)");
            return;
        };
        let Some(setup) = j.setups().get(i).cloned() else {
            return;
        };
        let id = setup["id"].as_str().unwrap_or_default().to_owned();
        ui.strong(format!("Setup {id}"));
        if let Some(n) = setup["fixtures"].as_array().map(Vec::len) {
            ui.weak(format!("Fixtures: {n} (kept; edited with job.edit)"));
        }
        let fields = setup_fields(&parts, false);
        if let Some(new) = self.form_ui(ui, &format!("setup:{id}"), &setup, &fields, "Apply setup")
        {
            self.patch(
                &format!("/setups/{i}"),
                &setup,
                &new,
                &format!("setup {id}"),
            );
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
            ui.label(format!("Machine: {current} (inline in the job)"));
        } else {
            egui::ComboBox::from_label("Machine")
                .selected_text(&current)
                .show_ui(ui, |ui| {
                    for id in &ids {
                        ui.selectable_value(&mut chosen, id.clone(), id);
                    }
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
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Machine {current} is not in the machine library"),
            );
        } else {
            ui.label(format!("Axes: {}", axes.join(", ")));
            ui.label(format!("Controller dialect: {dialect}"));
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
        ui.strong("Parts");
        let parts = j.job["parts"].as_array().cloned().unwrap_or_default();
        if parts.is_empty() {
            ui.weak("No parts: Import part (Geometry tab)");
        }
        for p in &parts {
            let id = p["id"].as_str().unwrap_or_default().to_owned();
            let text = format!(
                "{id} · {} · {}",
                p["source"]["format"].as_str().unwrap_or_default(),
                p["units_in_file"].as_str().unwrap_or("mm")
            );
            let selected = self.ws.selection == Selection::Part(id.clone());
            if ui.selectable_label(selected, text).clicked() {
                self.ws.selection = Selection::Part(id);
            }
        }
        ui.separator();
        let Some(s) = self.setup_index() else {
            ui.weak("No setup: Add setup (Job tab)");
            return;
        };
        let setup_id = self.setup.clone().unwrap_or_default();
        ui.strong(format!("Operations of {setup_id}, in run order"));
        let ops: Vec<Value> = j.ops(s).to_vec();
        if ops.is_empty() {
            ui.weak("No operations: add one in the Toolpaths tab");
        }
        for op in &ops {
            let id = op["id"].as_str().unwrap_or_default().to_owned();
            let status = self.op_status(&id).unwrap_or(OpStatus::OutOfDate);
            let text = format!(
                "{id} · {} · {}",
                op_kind(op),
                op["tool"].as_str().unwrap_or_default()
            );
            ui.horizontal(|ui| {
                let selected = self.ws.selection == Selection::Op(id.clone());
                if ui.selectable_label(selected, text).clicked() {
                    self.ws.selection = Selection::Op(id.clone());
                }
                let color = match status {
                    OpStatus::Verified => ui.visuals().text_color(),
                    OpStatus::Disabled => ui.visuals().weak_text_color(),
                    OpStatus::OutOfDate => ui.visuals().warn_fg_color,
                    OpStatus::Failed(_) => ui.visuals().error_fg_color,
                };
                ui.colored_label(color, status.label());
            });
        }
    }
}
