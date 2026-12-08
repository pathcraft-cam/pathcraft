//! The user's library (M2b.25) in the shell: its window (M2d.8), opened from the Job tab's
//! *Tool library…* and the new tool editor's *From your tool library…*, and, in a job tool's inspector, how that tool stands to the library.
//!
//! The window is modal, as the Preferences dialog (M2c.4): the library as a whole (where it
//! came from, whether it can be kept, its demo tools) with *Import library…* and *Export
//! library…* (M2d.7) over a list of its tools, one row each ("Library tool flat6.35", which
//! only shows it), and beside the list the tool shown: what it is, its presets and notes, *Add
//! to job* (the window stays open, so several tools are added in a row), *Remove from
//! library* and its optional T number (M2d.7), and whether the open job holds it. *Close tool
//! library*, Escape or a click beside it closes the window.
//!
//! A job tool's inspector says whether it is linked to its library tool, changed, or not in
//! the library ([`crate::tool_library::Link`]); a changed one offers *Update library tool*
//! (after a prompt, since the library is outside the job's undo) and *Reset from library*
//! (one `job.edit`, undoable), one not in the library *Save to library*; both offer *Save as
//! preset for <material>*. What the buttons do is [`crate::tool_library`]'s.

use super::material_text;
use crate::Shell;
use crate::icons::Icon;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
use crate::tool_library;
use crate::tool_library::DEMO_NOTE;
use crate::tool_library::Link;
use crate::tool_library::Origin;
use crate::tool_library::is_demo;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// The height of a row of the window's list, in points.
const ROW: f32 = 22.0;

impl Shell {
    /// The tool library window, while it is open: modal, over the whole window.
    pub(crate) fn library_window_ui(&mut self, ctx: &egui::Context) {
        let Some(shown) = self.library.window.clone() else {
            return;
        };
        // A tool gone meanwhile (removed, or renamed by an import) is shown no more.
        let shown = shown.filter(|id| self.library.tool(id).is_some());
        self.library.window = Some(shown.clone());
        let mut close = false;
        let mut pick = None;
        let screen = ctx.content_rect();
        let width = (screen.width() - 64.0).clamp(320.0, 780.0);
        let height = (screen.height() - 300.0).clamp(160.0, 520.0);
        let modal = egui::Modal::new(egui::Id::unique("tool_library_window"))
            .frame(tool_library::prompt_frame())
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    let accent = theme::color::ACCENT_STROKE;
                    theme::icon(ui, Icon::Library, theme::size::ICON + 4.0, accent);
                    theme::heading(ui, "Tool library");
                });
                self.library_overview(ui);
                ui.add_space(theme::space::S);
                ui.separator();
                let tools = self.library.tools.clone();
                ui.horizontal_top(|ui| {
                    let list = (width * 0.36).clamp(150.0, 260.0);
                    // Both columns exactly `height` high: a modal sizes itself by the frame
                    // before, so a column taking what is available would grow it frame by
                    // frame.
                    ui.vertical(|ui| {
                        ui.set_width(list);
                        ui.set_height(height);
                        egui::ScrollArea::vertical()
                            .id_salt("tool_library_list")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                if tools.is_empty() {
                                    theme::hint(ui, "No tools yet.");
                                }
                                for t in &tools {
                                    let id = t["id"].as_str().unwrap_or_default();
                                    let on = shown.as_deref() == Some(id);
                                    if tool_row(ui, t, on).clicked() && !on {
                                        pick = Some(id.to_owned());
                                    }
                                }
                            });
                    });
                    ui.add_space(theme::space::L);
                    ui.vertical(|ui| {
                        ui.set_height(height);
                        egui::ScrollArea::vertical()
                            .id_salt("tool_library_tool")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match &shown {
                                Some(id) => self.library_tool_ui(ui, id),
                                None => {
                                    theme::hint(ui, "Select a tool in the list to see it here.");
                                }
                            });
                    });
                });
                ui.separator();
                if theme::button(ui, tool_library::CLOSE)
                    .on_hover_text("Closes the window (Escape does too); runs nothing")
                    .clicked()
                {
                    close = true;
                }
            });
        // Escape or a click beside it closes the window, while no prompt is over it.
        if modal.should_close() && self.library.import.is_none() {
            close = true;
        }
        if close {
            self.close_library_window();
        } else if let Some(id) = pick
            && self.library.window.is_some()
        {
            self.library.window = Some(Some(id));
            self.repaint = true;
        }
    }

    /// The library as a whole: where it came from, whether it can be kept, and its demo
    /// tools, with *Import library…* and *Export library…*.
    fn library_overview(&mut self, ui: &mut Ui) {
        let lib = self.tool_library().clone();
        let kept = self.library_kept();
        // Where the library came from and how many tools it holds are states; what it is for
        // is in their tooltips (M2d.3).
        match lib.origin {
            Origin::Demo => theme::hint(ui, "The demo tools of a fresh installation")
                .on_hover_text("Save your own tools here from a job."),
            Origin::Stored => theme::hint(ui, "Your tools, kept from job to job"),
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
            theme::hint(ui, "No tools yet")
                .on_hover_text("Select a tool of the job and Save to library.");
        } else {
            theme::hint(ui, format!("{} tools", lib.tools.len())).on_hover_text(
                "Add to job copies one into the job, which keeps its own copy; an operation's \
                 Tool choice offers them too.",
            );
        }
        if !lib.lasers.is_empty() {
            theme::hint(
                ui,
                format!(
                    "{} laser head{} kept in the library",
                    lib.lasers.len(),
                    if lib.lasers.len() == 1 { "" } else { "s" }
                ),
            )
            .on_hover_text(
                "Laser heads are read from the library file and kept in it. They cannot be \
                 edited here or added to a job yet.",
            );
        }
        if lib.tools.iter().any(is_demo) {
            theme::status(
                ui,
                theme::Severity::Warning,
                format!("Demo tools: {DEMO_NOTE}"),
            );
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

    /// A tool of the library beside the window's list: what it is, whether the job holds it,
    /// its presets and notes, *Add to job*, *Remove from library* and its T number.
    fn library_tool_ui(&mut self, ui: &mut Ui, id: &str) {
        let Some(t) = self.tool_library().tool(id).cloned() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::S;
            let accent = theme::color::ACCENT_STROKE;
            theme::icon(ui, Icon::Tool, theme::size::ICON + 4.0, accent);
            let label = format!("{}{id}", tool_library::SHOWN);
            theme::title(ui, id)
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label.clone()));
        });
        self.in_job_line(ui, &t);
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
        // Lengths and feeds in the display units (M2c.5), the speed as it is.
        let u = self.units();
        let l = |v: &Value| v.as_f64().map(|x| u.len(x)).unwrap_or_default();
        let f = |v: &Value| v.as_f64().map(|x| u.feed_text(x)).unwrap_or_default();
        let cutter = &tool["cutter"];
        let shape = match cutter["kind"].as_str() {
            Some("flat") => format!("flat end mill Ø {}", l(&cutter["d"])),
            Some("ball") => format!("ball end mill Ø {}", l(&cutter["d"])),
            Some("bull") => format!(
                "bull-nose end mill Ø {}, corner radius {}",
                l(&cutter["d"]),
                l(&cutter["r"])
            ),
            Some(kind @ ("vbit" | "chamfer" | "engraver")) => {
                let (name, tip) = match kind {
                    "vbit" => ("V-bit", "tip_d"),
                    "chamfer" => ("chamfer mill", "tip_d"),
                    _ => ("engraver", "tip_flat"),
                };
                format!(
                    "{} {name} Ø {}, tip {}",
                    crate::form::number_text(&cutter["angle"]) + "°",
                    l(&cutter["d"]),
                    l(&cutter[tip])
                )
            }
            Some("thread_mill") => {
                let teeth = cutter["teeth"].as_u64().unwrap_or(0);
                let form = if teeth > 1 {
                    format!("{teeth} teeth, pitch {}", l(&cutter["pitch"]))
                } else {
                    "single-form".to_owned()
                };
                format!(
                    "{} thread mill Ø {}, {form}, neck Ø {} × {}",
                    crate::form::number_text(&cutter["form_angle"]) + "°",
                    l(&cutter["d"]),
                    l(&cutter["neck_d"]),
                    l(&cutter["neck_len"])
                )
            }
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
                    "{number}, {shape}, {} flute{}{centre}",
                    crate::form::number_text(&tool["flutes"]),
                    if tool["flutes"] == json!(1) { "" } else { "s" },
                ),
            );
            theme::hint(
                ui,
                format!(
                    "Flute length {}, stickout {}, gauge length {}, shank Ø {}",
                    l(&tool["flute_length"]),
                    l(&tool["stickout"]),
                    l(&tool["gauge_length"]),
                    l(&tool["shank_d"])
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
                        "{} rpm, cut {}, plunge {}, step down {}, stepover {}",
                        n(&p["rpm"]),
                        f(&p["cut"]),
                        f(&p["plunge"]),
                        l(&p["step_down"]),
                        l(&p["step_over"])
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
        // What the number is for, in the title's tooltip and the field's description (M2d.3).
        const ABOUT: &str = "Optional: a job gives the tool this number when no other tool of \
                             the job has it, else the next free one. Leave it empty for none.";
        theme::group_about(ui, None, "T number", Some(ABOUT), |ui| {
            let r = theme::text_field(ui, tool_library::NUMBER_FIELD, &mut text, "none");
            theme::describe_field(ui, r, None, Some(ABOUT));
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

    /// Whether the open job holds the library tool `t`: its tool with the same id, and how
    /// that copy stands to it.
    fn in_job_line(&self, ui: &mut Ui, t: &Value) {
        let Some(j) = &self.ws.job else {
            theme::hint(ui, "No job open: open or start one to add the tool to it.");
            return;
        };
        let id = t["id"].as_str().unwrap_or_default();
        let copy = j.job["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["id"] == id);
        match copy {
            None => {
                theme::hint(ui, "Not in this job.");
            }
            Some(e) => {
                let link = tool_library::link_status(std::slice::from_ref(t), e);
                let number = crate::form::number_text(&e["tool"]["number"]);
                theme::icon_text(
                    ui,
                    link.icon(),
                    link.color(),
                    format!("In this job as T{number} {id}: {}", link.text()),
                );
            }
        }
    }

    /// *Add to job* and *Remove from library*, under a library tool's title.
    fn library_tool_buttons(&mut self, ui: &mut Ui, id: &str) {
        let job = match &self.ws.job {
            Some(_) => Ok(()),
            None => Err("No job open: open or start one first"),
        };
        ui.horizontal_wrapped(|ui| {
            let add = ui.add_enabled(
                job.is_ok(),
                ActionButton::new("Add to job").icon(Icon::Add).primary(),
            );
            let add = match job {
                Err(why) => add.on_disabled_hover_text(why),
                Ok(()) => add.on_hover_text(
                    "Copies the tool into the job's tools, so the job stays complete on its \
                     own: a free id where the job uses its own; its T number where no job tool \
                     has it, else the next free one. The window stays open.",
                ),
            };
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

    /// Over a job tool's editor (M2d.8): how it stands to the library, and what can be done
    /// about it, each button saying why when it is disabled: a changed tool's *Update library
    /// tool* and *Reset from library*, and *Save to library* for one not in the library. A
    /// single preset is saved from an operation's feeds (M2d.9, `library_feeds`).
    pub(super) fn library_link_ui(&mut self, ui: &mut Ui, id: &str, tool: &Value) {
        let link = tool_library::link_status(&self.library.tools, tool);
        ui.add_space(theme::space::XS);
        theme::icon_text(ui, link.icon(), link.color(), link.meaning(id));
        if link == Link::Linked {
            return;
        }
        let kept = self.library_kept();
        ui.horizontal_wrapped(|ui| {
            if link == Link::Changed {
                let r = ui.add_enabled(
                    kept.is_ok(),
                    ActionButton::new(tool_library::UPDATE).icon(Icon::Save),
                );
                let r = match kept {
                    Err(why) => r.on_disabled_hover_text(why),
                    Ok(()) => r.on_hover_text(
                        "Saves this tool's values, as applied in the job, over your library \
                         tool's (its T number and notes stay); asks first, since Undo does not \
                         take it back",
                    ),
                };
                if r.clicked() {
                    self.ask_update_library_tool(id);
                }
                let hover = format!(
                    "Gives this tool your library tool's values (its id and T number stay); \
                     Undo takes it back\n{}",
                    crate::actions::tooltip(tool_library::RESET).unwrap_or_default()
                );
                if ui
                    .add(ActionButton::new(tool_library::RESET).icon(Icon::Undo))
                    .on_hover_text(hover)
                    .clicked()
                {
                    self.reset_from_library(id);
                }
            } else {
                let r = ui.add_enabled(
                    kept.is_ok(),
                    ActionButton::new("Save to library").icon(Icon::Save),
                );
                let r = match kept {
                    Err(why) => r.on_disabled_hover_text(why),
                    Ok(()) => r.on_hover_text(
                        "Keeps the tool for other jobs: the values as applied in the job, with \
                         all its presets, go to your tool library",
                    ),
                };
                if r.clicked() {
                    self.save_tool_to_library(id);
                }
            }
        });
    }
}

/// A row of the window's list: the tool's id and name, a demo tool marked; selected while it
/// is shown beside the list. Its label is "Library tool <id>".
fn tool_row(ui: &mut Ui, t: &Value, selected: bool) -> egui::Response {
    let id = t["id"].as_str().unwrap_or_default();
    let mut name = t["tool"]["name"].as_str().unwrap_or_default().to_owned();
    // A demo tool says so, where its name does not.
    if is_demo(t) && !name.contains("demo") {
        name.push_str(" (demo)");
    }
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::click());
    let label = format!("{}{id}", tool_library::TOOL_ROW);
    let shown = format!("{id}, {name}");
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label);
        info.current_text_value = Some(shown.clone());
        info
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if selected {
            Some(theme::color::SELECTION)
        } else if response.hovered() {
            Some(theme::color::GROUP)
        } else {
            None
        };
        if let Some(f) = fill {
            painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), f);
        }
        let icon = egui::Rect::from_center_size(
            egui::pos2(
                rect.left() + theme::space::XS + theme::size::ICON / 2.0,
                rect.center().y,
            ),
            egui::Vec2::splat(theme::size::ICON),
        );
        let color = if selected {
            theme::color::ACCENT_HIGHLIGHT
        } else {
            theme::color::LABEL
        };
        Icon::Tool.paint(painter, icon, color);
        let mut job = egui::text::LayoutJob::default();
        let body = egui::FontId::proportional(theme::size::BODY);
        job.append(id, 0.0, egui::TextFormat::simple(body, theme::color::TEXT));
        job.append(
            &name,
            theme::space::S,
            egui::TextFormat::simple(
                egui::FontId::proportional(theme::size::SMALL + 1.0),
                theme::color::HINT,
            ),
        );
        let left = icon.right() + theme::space::S;
        job.wrap.max_width = (rect.right() - theme::space::XS - left).max(1.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        let pos = egui::pos2(left, rect.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, theme::color::TEXT);
    }
    response.on_hover_text(format!("{id}: {name}"))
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
