//! The tool library window's part for the user's library (M2b.25): the library's tools, one
//! library tool with *Add to job* and *Remove from library*, and under a job tool's editor
//! *Save to library* and *Save as preset for <material>*. What the buttons do is
//! [`crate::tool_library`]'s; M2b.17's job tree calls the same functions.

use super::material_text;
use super::selection_header;
use crate::Shell;
use crate::icons::Icon;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
use crate::tool_library::DEMO_NOTE;
use crate::tool_library::Origin;
use crate::tool_library::is_demo;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

impl Shell {
    /// The library's tools as rows; demo tools say so under the list.
    pub(super) fn library_list_ui(&mut self, ui: &mut Ui) {
        let lib = self.tool_library().clone();
        let kept = self.library_kept();
        theme::group_with(ui, Some(Icon::Tool), "Tool library", |ui| {
            match lib.origin {
                Origin::Demo => theme::hint(
                    ui,
                    "The demo tools of a fresh installation. Save your own tools here from a \
                     job.",
                ),
                Origin::Stored => theme::hint(ui, "Your tools, kept from job to job."),
                Origin::Unreadable => theme::status(
                    ui,
                    theme::Severity::Warning,
                    "The stored library could not be read (Messages tab): it starts empty",
                ),
                Origin::NotLoaded => theme::hint(ui, "Not loaded."),
            };
            if let Err(why) = kept {
                theme::status(ui, theme::Severity::Warning, why);
            }
            if lib.tools.is_empty() {
                theme::hint(ui, "No tools yet: save one from the job's tools below.");
            }
            for t in &lib.tools {
                let id = t["id"].as_str().unwrap_or_default().to_owned();
                let text = format!("{id} · {}", t["tool"]["name"].as_str().unwrap_or_default());
                if ui
                    .selectable_label(self.ws.lib_sel.as_deref() == Some(&id), text)
                    .on_hover_text("Shows the tool; Add to job copies it into the job")
                    .clicked()
                {
                    self.ws.lib_sel = Some(id);
                }
            }
            if lib.tools.iter().any(is_demo) {
                theme::status(
                    ui,
                    theme::Severity::Warning,
                    format!("Demo tools: {DEMO_NOTE}"),
                );
            }
        });
    }

    /// A tool of the library: what it is, its presets and notes, *Add to job* and *Remove
    /// from library*.
    pub(super) fn library_tool_ui(&mut self, ui: &mut Ui, id: &str) {
        let Some(t) = self.tool_library().tool(id).cloned() else {
            self.ws.lib_sel = None;
            return;
        };
        selection_header(ui, Icon::Tool, &format!("Library tool {id}"));
        if is_demo(&t) {
            theme::status(
                ui,
                theme::Severity::Warning,
                format!("Demo tool: {DEMO_NOTE}"),
            );
        }
        self.library_tool_buttons(ui, id);
        ui.add_space(theme::space::XS);
        let tool = &t["tool"];
        let n = |v: &Value| v.as_f64().map(mm).unwrap_or_default();
        let cutter = &tool["cutter"];
        let shape = match cutter["kind"].as_str() {
            Some("flat") => format!("flat end mill Ø {} mm", n(&cutter["d"])),
            Some("ball") => format!("ball end mill Ø {} mm", n(&cutter["d"])),
            Some("bull") => format!(
                "bull-nose end mill Ø {} mm, corner radius {} mm",
                n(&cutter["d"]),
                n(&cutter["r"])
            ),
            _ => cutter.to_string(),
        };
        let centre = if tool["center_cutting"] == json!(true) {
            ", centre cutting"
        } else {
            ""
        };
        theme::group(ui, "Tool", |ui| {
            theme::label(ui, tool["name"].as_str().unwrap_or_default());
            theme::hint(
                ui,
                format!(
                    "T{}, {shape}, {} flutes{centre}",
                    crate::form::number_text(&tool["number"]),
                    crate::form::number_text(&tool["flutes"]),
                ),
            );
            theme::hint(
                ui,
                format!(
                    "Flute length {} mm, stickout {} mm, gauge length {} mm, shank Ø {} mm",
                    n(&tool["flute_length"]),
                    n(&tool["stickout"]),
                    n(&tool["gauge_length"]),
                    n(&tool["shank_d"])
                ),
            );
        });
        theme::group(ui, "Feed presets", |ui| {
            let presets = t["presets"].as_array().cloned().unwrap_or_default();
            if presets.is_empty() {
                theme::hint(ui, "None: the feeds are typed in each operation.");
            }
            for p in &presets {
                let what = material_text(&p["material"]);
                let mark = if is_demo(p) { " (demo values)" } else { "" };
                theme::label(ui, format!("{what}{mark}"));
                theme::hint(
                    ui,
                    format!(
                        "{} rpm, cut {} mm/min, plunge {} mm/min, step down {} mm, stepover {} mm",
                        n(&p["rpm"]),
                        n(&p["cut"]),
                        n(&p["plunge"]),
                        n(&p["step_down"]),
                        n(&p["step_over"])
                    ),
                );
            }
        });
        if let Some(notes) = t["notes"].as_str().filter(|s| !s.is_empty()) {
            theme::group(ui, "Notes", |ui| theme::hint(ui, notes));
        }
    }

    /// *Add to job* and *Remove from library*, under a library tool's title.
    fn library_tool_buttons(&mut self, ui: &mut Ui, id: &str) {
        ui.horizontal_wrapped(|ui| {
            let add = ui
                .add(ActionButton::new("Add to job").icon(Icon::Add).primary())
                .on_hover_text(
                    "Copies the tool into the job's tools, so the job stays complete on its \
                     own (with a free id and T number where the job uses its own)",
                );
            if add.clicked() {
                self.add_library_tool(id);
            }
            let kept = self.library_kept();
            let r = ui.add_enabled(
                kept.is_ok(),
                ActionButton::new("Remove from library").icon(Icon::Remove),
            );
            let r = match kept {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text("Removes the tool from your library; jobs keep theirs"),
            };
            if r.clicked() {
                self.remove_from_library(id);
            }
        });
    }

    /// Over a job tool's editor: *Save to library* and *Save as preset for <material>* (the
    /// selected setup's stock material), each saying why when it is disabled.
    pub(super) fn save_back_ui(&mut self, ui: &mut Ui, id: &str, tool: &Value) {
        let kept = self.library_kept();
        let material = self
            .setup_index()
            .and_then(|s| {
                let j = self.ws.job.as_ref()?;
                j.setups().get(s).map(|s| s["stock"]["material"].clone())
            })
            .filter(|m| !m.is_null());
        ui.add_space(theme::space::XS);
        theme::hint(
            ui,
            "Keep this tool for other jobs: the values as applied in the job go to your tool \
             library.",
        );
        ui.horizontal_wrapped(|ui| {
            let r = ui.add_enabled(
                kept.is_ok(),
                ActionButton::new("Save to library").icon(Icon::Save),
            );
            let r = match kept {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text(
                    "Saves the tool with all its presets in place of the library tool with its \
                     id, or adds it",
                ),
            };
            if r.clicked() {
                self.save_tool_to_library(id);
            }
            let what = material.as_ref().map(material_text);
            let label = format!(
                "{}{}",
                crate::actions::SAVE_PRESET,
                what.as_deref().unwrap_or("the stock material")
            );
            let has = material.as_ref().is_some_and(|m| {
                tool["presets"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|p| p["material"] == *m))
            });
            let why = match (&kept, &material, has) {
                (Err(why), _, _) => Some((*why).to_owned()),
                (_, None, _) => Some("Select a setup with a stock material first".to_owned()),
                (_, Some(_), false) => Some(format!(
                    "Tool {id} has no preset for {}: add one under Advanced and apply the tool \
                     first",
                    what.clone().unwrap_or_default()
                )),
                _ => None,
            };
            let r = ui.add_enabled(why.is_none(), ActionButton::new(&label).icon(Icon::Save));
            let r = match &why {
                Some(w) => r.on_disabled_hover_text(w),
                None => r.on_hover_text(
                    "Saves this preset to the library tool with this id, in place of its preset \
                     for the material",
                ),
            };
            if r.clicked()
                && let Some(m) = &material
            {
                self.save_preset_to_library(id, m);
            }
        });
    }
}

/// Over a job tool's editor: which of its presets are demo values (M2b.25).
pub(super) fn demo_presets_note(ui: &mut Ui, tool: &Value) {
    let demo: Vec<String> = tool["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| is_demo(p))
        .map(|p| material_text(&p["material"]))
        .collect();
    if !demo.is_empty() {
        theme::status(
            ui,
            theme::Severity::Warning,
            format!(
                "Presets for {} are {DEMO_NOTE}. A preset whose numbers you change and apply \
                 is yours.",
                demo.join(", "),
            ),
        );
    }
}
