//! The inspector's part for the user's library (M2b.25), shown from the job tree (M2b.17): the
//! library as a whole with *Import library…* and *Export library…* (M2d.7), one library tool
//! with *Add to job*, *Remove from library* and its optional T number (M2d.7), and under a job
//! tool's editor *Save to library* and *Save as preset for <material>*. What the buttons do is
//! [`crate::tool_library`]'s.

use super::material_text;
use super::selection_header;
use crate::Shell;
use crate::icons::Icon;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
use crate::tool_library;
use crate::tool_library::DEMO_NOTE;
use crate::tool_library::Origin;
use crate::tool_library::is_demo;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

impl Shell {
    /// The library as a whole: where it came from, whether it can be kept, and its demo
    /// tools; its tools are rows of the job tree under it.
    pub(super) fn library_overview(&mut self, ui: &mut Ui) {
        let lib = self.tool_library().clone();
        let kept = self.library_kept();
        selection_header(ui, Icon::Library, "Your tool library");
        {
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
                theme::hint(
                    ui,
                    "No tools yet: select a tool of the job and Save to library.",
                );
            } else {
                theme::label(ui, format!("{} tools", lib.tools.len()));
                theme::hint(
                    ui,
                    "Choose one as an operation's tool, or select it under Tool library in the \
                     job tree: Add to job copies it into the job.",
                );
            }
            if lib.tools.iter().any(is_demo) {
                theme::status(
                    ui,
                    theme::Severity::Warning,
                    format!("Demo tools: {DEMO_NOTE}"),
                );
            }
        }
        self.library_file_buttons(ui);
    }

    /// *Import library…* and *Export library…* (M2d.7), each saying why when it is disabled.
    fn library_file_buttons(&mut self, ui: &mut Ui) {
        let dialog = self.dialog_ready();
        let import_ok = self.library_kept().and(dialog);
        ui.add_space(theme::space::XS);
        ui.horizontal_wrapped(|ui| {
            let r = ui.add_enabled(
                import_ok.is_ok(),
                ActionButton::new(tool_library::IMPORT).icon(Icon::Open),
            );
            let r = match import_ok {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text(
                    "Adds the tools of a library file (pathcraft.tools/1) to yours; asks once \
                     what to do where its tools have your ids with other values",
                ),
            };
            if r.clicked() {
                self.import_library_dialog();
            }
            let r = ui.add_enabled(
                dialog.is_ok(),
                ActionButton::new(tool_library::EXPORT).icon(Icon::Save),
            );
            let r = match dialog {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text(
                    "Writes your tool library to a file (pathcraft.tools/1) another \
                     installation imports",
                ),
            };
            if r.clicked() {
                self.export_library_dialog();
            }
        });
    }

    /// A tool of the library: what it is, its presets and notes, *Add to job* and *Remove
    /// from library*.
    pub(super) fn library_tool_ui(&mut self, ui: &mut Ui, id: &str) {
        let Some(t) = self.tool_library().tool(id).cloned() else {
            self.select(crate::workspace::Selection::Library);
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
        let number = match tool["number"].as_u64() {
            Some(n) => format!("T{n}"),
            None => "no T number".to_owned(),
        };
        theme::group(ui, "Tool", |ui| {
            theme::label(ui, tool["name"].as_str().unwrap_or_default());
            theme::hint(
                ui,
                format!(
                    "{number}, {shape}, {} flutes{centre}",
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
        self.library_number_ui(ui, id, tool["number"].as_u64());
    }

    /// The library tool's T number (M2d.7): optional, since only a job's tools need one; a
    /// copy into a job keeps it where it is free there.
    fn library_number_ui(&mut self, ui: &mut Ui, id: &str, current: Option<u64>) {
        // The text typed stays while the tool and its stored number do; a change of either
        // (another tool shown, an import) starts it again from the number stored.
        let mut text = match self.library.number_edit.take() {
            Some((edit_id, base, text)) if edit_id == id && base == current => text,
            _ => current.map(|n| n.to_string()).unwrap_or_default(),
        };
        let kept = self.library_kept();
        let mut apply = None;
        theme::group(ui, "T number", |ui| {
            theme::hint(
                ui,
                "Optional: a job gives the tool this number when no other tool of the job has \
                 it, else the next free one. Leave it empty for none.",
            );
            theme::text_field(ui, tool_library::NUMBER_FIELD, &mut text, "none");
            let parsed = tool_library::parse_number(&text);
            let why = match (&kept, &parsed) {
                (Err(why), _) => Some((*why).to_owned()),
                (_, Err(why)) => Some((*why).to_owned()),
                (_, Ok(n)) if *n == current => Some("The tool has this T number".to_owned()),
                _ => None,
            };
            let r = ui.add_enabled(
                why.is_none(),
                ActionButton::new(tool_library::APPLY_NUMBER).icon(Icon::Save),
            );
            let r = match &why {
                Some(w) => r.on_disabled_hover_text(w),
                None => r.on_hover_text("Saves the T number to your library (tools.check)"),
            };
            if r.clicked()
                && let Ok(n) = parsed
            {
                apply = Some(n);
            }
        });
        self.library.number_edit = Some((id.to_owned(), current, text));
        if let Some(n) = apply {
            self.set_library_number(id, n);
        }
    }

    /// *Add to job* and *Remove from library*, under a library tool's title.
    fn library_tool_buttons(&mut self, ui: &mut Ui, id: &str) {
        ui.horizontal_wrapped(|ui| {
            let add = ui
                .add(ActionButton::new("Add to job").icon(Icon::Add).primary())
                .on_hover_text(
                    "Copies the tool into the job's tools, so the job stays complete on its \
                     own: a free id where the job uses its own; its T number where no job tool \
                     has it, else the next free one",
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
