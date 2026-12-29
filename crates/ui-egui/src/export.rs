//! Export feedback (M2b.23, architecture §9.1): the toast after an export, and the prompt
//! before exporting a program out of date (D61).
//!
//! **The toast.** An export that wrote its files says so over the 3D view: the setup, each file
//! written (a file per tool change for a split job, in the order to run them, each at the path
//! `job.run` wrote it to: `block.T1.nc`, or `block.1.T1.nc`, `block.2.T2.nc`, `block.3.T1.nc`
//! when a tool comes back) with its tool and lines, the folder they are in, and
//! *Show folder*, which asks the front end's [`crate::files::FileManager`] to show that folder.
//! Showing a folder is a host action outside the registry, like the file dialog: it runs no
//! command (`actions::LOCAL`), and without a file manager the button is disabled with the
//! reason. The toast stays [`TOAST_SECONDS`], longer while the pointer is on it, or until
//! *Dismiss*.
//!
//! **The prompt** (D61). Export of a setup whose program is out of date (an operation or the
//! setup changed since it was calculated) asks first, "Program out of date – recalculate?":
//!
//! * *Recalculate* calculates the setup (`job.run`, as *Calculate setup*) and then exports what
//!   the oracle passed: `job.run` with the output file, or the save dialog first when the
//!   export came from *Export G-code…*. A recalculation that does not pass
//!   exports nothing and says why (the Messages tab and the Program node).
//! * *Cancel* (or Escape, or a click beside the prompt) exports nothing and runs nothing.
//!
//! Nothing is ever exported from a stale calculation: the export itself is `job.run` on the job
//! as it is, written only when the oracle passes it (the engine writes the run it judged for a
//! calculation of the same inputs, M2e.11, and runs the pipeline again for any other), and the
//! shell checks that what was written is the program it shows. Every way to export (the Export
//! tab's *Export G-code…* and the export the shell runs on a picked path) asks the same; there
//! is no keyboard shortcut for export. A failed
//! verification still locks export (D57): blocking findings are not cleared by calculating the
//! same job again.

use crate::Shell;
use crate::files::directory;
use crate::files::file_name;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use pathcraft_engine::Severity;
use serde_json::Value;

/// The toast's buttons.
pub const SHOW_FOLDER: &str = "Show folder";
pub const DISMISS: &str = "Dismiss";

/// The prompt's buttons; its *Cancel* is labelled as the unsaved edits prompt's.
pub const RECALCULATE: &str = "Recalculate";
pub const CANCEL: &str = crate::basics::CANCEL;

/// The prompt's question (D61).
pub const QUESTION: &str = "Program out of date – recalculate?";

/// How long the export toast stays, in seconds of the UI's clock; the time starts again while
/// the pointer is on it.
pub const TOAST_SECONDS: f64 = 12.0;

/// A file an export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// As `job.run` wrote it (absolute for the app).
    pub path: String,
    /// The file's name in `job.run`'s result (`T1`, or `3.T1` when a tool comes back), which
    /// its path carries.
    pub name: String,
    /// The tool's number.
    pub tool: String,
    pub lines: u64,
}

impl Written {
    /// "pocket.nc: T1, 169 lines": the file as written (its name when it has no path), the
    /// tool it runs with and its lines; the whole path is in its tooltip.
    pub fn line(&self) -> String {
        let file = file_name(&self.path);
        let file = if file.is_empty() {
            self.name.as_str()
        } else {
            file
        };
        format!("{file}: T{}, {} lines", self.tool, self.lines)
    }
}

/// The toast after an export.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportToast {
    pub setup: String,
    /// How its title names what was exported: "setup top", or "the program" while the setup
    /// is quiet (M2c.10).
    pub named: String,
    pub files: Vec<Written>,
    /// When it was last started (the UI's clock).
    since: Option<f64>,
}

impl ExportToast {
    pub fn title(&self) -> String {
        match self.files.len() {
            1 => format!("Exported {}: 1 file", self.named),
            n => format!(
                "Exported {}: {n} files, one per tool change, in the order to run them",
                self.named
            ),
        }
    }

    /// The folder the files are in (`job.run` writes a split job's files beside each other).
    pub fn folder(&self) -> Option<String> {
        self.files.first().and_then(|f| directory(&f.path))
    }
}

/// Where the program goes once the recalculation passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Via {
    /// The path the save dialog picked before ([`Shell::export`]).
    Path(String),
    /// The save dialog picks it (*Export G-code…*).
    Dialog,
    /// A file in the cache folder for the G-code sender (*Send to machine*, M2k.1).
    Send,
}

/// The open prompt: the setup, why its program is out of date, and where it would go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub setup: String,
    pub why: String,
    pub via: Via,
}

/// The toast and the prompt.
#[derive(Debug, Default)]
pub(crate) struct ExportUi {
    pub toast: Option<ExportToast>,
    pub ask: Option<Ask>,
}

impl Shell {
    /// The export toast, while it shows.
    pub fn export_toast(&self) -> Option<&ExportToast> {
        self.export_ui.toast.as_ref()
    }

    /// The "Program out of date – recalculate?" prompt, while it is open.
    pub fn recalculate_prompt(&self) -> Option<&Ask> {
        self.export_ui.ask.as_ref()
    }

    /// An export wrote `files` (`job.run`'s list): the toast names them.
    pub(crate) fn exported(&mut self, setup: &str, files: &[Value]) {
        let files = files
            .iter()
            .enumerate()
            .map(|(i, f)| Written {
                path: f["path"].as_str().unwrap_or_default().to_owned(),
                name: crate::bottom_panel::file_label(f, i),
                tool: f["tool"]
                    .as_u64()
                    .map_or_else(|| "?".to_owned(), |t| t.to_string()),
                lines: f["lines"].as_u64().unwrap_or_default(),
            })
            .collect();
        self.export_ui.toast = Some(ExportToast {
            setup: setup.to_owned(),
            named: self.setup_words(setup),
            files,
            since: None,
        });
        self.repaint = true;
    }

    /// Opens the prompt: `setup`'s program is out of date for `why`.
    pub(crate) fn ask_recalculate(&mut self, setup: String, why: String, via: Via) {
        self.export_ui.ask = Some(Ask { setup, why, via });
        self.repaint = true;
    }

    /// *Recalculate*: calculates the setup, then exports what the oracle passed; a program
    /// that did not pass exports nothing, and the Messages tab and the program bar say why.
    pub(crate) fn recalculate_and_export(&mut self, ask: Ask) {
        if self.setup.as_deref() != Some(ask.setup.as_str()) {
            // The active setup changed under the prompt (a control request): ask again.
            self.begin(Scope::Export(ask.setup.clone()));
            let text = format!(
                "Export of setup {} stopped: another setup is active now; nothing was exported",
                ask.setup
            );
            self.msgs.push(
                Severity::Error,
                code::EXPORT_LOCKED,
                text.clone(),
                None,
                None,
            );
            self.panel.last_export = Some(Err(text));
            return;
        }
        self.calculate_then(vec![ask.setup.clone()], Some(ask));
    }

    /// The export *Recalculate* asked for, once the calculation is done: what the oracle passed
    /// is exported; otherwise the Messages tab and the program bar say why nothing was.
    pub(crate) fn after_recalculate(&mut self, ask: Ask) {
        self.begin(Scope::Export(ask.setup.clone()));
        match self.export_block() {
            None => match ask.via {
                Via::Path(path) => self.write_export(&ask.setup, &path),
                Via::Dialog => self.export_dialog_now(),
                Via::Send => self.write_send(&ask.setup),
            },
            Some(b) => {
                let text = format!(
                    "Export locked after recalculating: {}; nothing was exported",
                    b.why()
                );
                self.msgs.push(
                    Severity::Error,
                    code::EXPORT_LOCKED,
                    text.clone(),
                    None,
                    None,
                );
                self.panel.last_export = Some(Err(text));
            }
        }
    }

    /// Why *Show folder* is disabled, if it is.
    fn folder_ready(&self, folder: Option<&str>) -> Result<(), String> {
        match (folder, &self.files.folders) {
            (None, _) => Err("The files were written without a folder in their path".to_owned()),
            (Some(dir), None) => Err(format!("No file manager here: the files are in {dir}")),
            (Some(_), Some(_)) => Ok(()),
        }
    }

    /// *Show folder*: the front end's file manager shows the folder of the files exported;
    /// it runs no command. A failure is an error of the export, and the toast goes.
    pub(crate) fn show_folder(&mut self) {
        let Some(t) = self.export_ui.toast.clone() else {
            return;
        };
        let Some(dir) = t.folder() else {
            return;
        };
        let shown = match self.files.folders.as_mut() {
            Some(f) => f.show_folder(&dir),
            None => Err("no file manager is available here".to_owned()),
        };
        self.export_ui.toast = None;
        self.repaint = true;
        if let Err(e) = shown {
            self.begin(Scope::Export(t.setup.clone()));
            self.msgs.push(
                Severity::Error,
                code::SHOW_FOLDER_FAILED,
                format!("{dir}: the folder cannot be shown: {e}"),
                None,
                None,
            );
        }
    }

    /// The export toast over the 3D view's top right corner; an error's toast takes the place
    /// while it shows.
    pub(crate) fn export_toast_ui(&mut self, ctx: &egui::Context, area: egui::Rect) {
        if self.msgs.toast().is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let Some(t) = self.export_ui.toast.as_mut() else {
            return;
        };
        let since = *t.since.get_or_insert(now);
        let left = TOAST_SECONDS - (now - since);
        if left <= 0.0 || !left.is_finite() {
            self.export_ui.toast = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
        let t = t.clone();
        let folder = t.folder();
        let ready = self.folder_ready(folder.as_deref());
        let (mut show, mut dismiss) = (false, false);
        // In the canvas's top right corner, clear of the view's rows above it.
        let at = match self.view.canvas() {
            Some(c) if area.contains_rect(c) => c.right_top() + egui::vec2(-8.0, 8.0),
            _ => area.right_top() + egui::vec2(-8.0, 40.0),
        };
        let shown = egui::Area::new(egui::Id::unique("export_toast"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(at)
            .show(ctx, |ui| {
                // Opaque under the notice's tint: the toast sits over the 3D view.
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .show(ui, |ui| {
                        ui.set_max_width(340.0);
                        theme::notice(ui, theme::Severity::Ok, |ui| {
                            ui.label(
                                egui::RichText::new(t.title())
                                    .strong()
                                    .color(theme::Severity::Ok.color()),
                            );
                            for f in &t.files {
                                theme::label(ui, f.line()).on_hover_text(&f.path);
                            }
                            if let Some(dir) = &folder {
                                theme::hint(ui, format!("in {dir}"));
                            }
                            ui.horizontal(|ui| {
                                let b = ActionButton::new(SHOW_FOLDER).icon(Icon::Open).small();
                                let r = ui.add_enabled(ready.is_ok(), b);
                                let r = match &ready {
                                    Ok(()) => r.on_hover_text(
                                        "Opens the folder in the file manager (runs no command)",
                                    ),
                                    Err(why) => r.on_disabled_hover_text(why),
                                };
                                show = r.clicked();
                                dismiss = ui
                                    .add(ActionButton::new(DISMISS).small())
                                    .on_hover_text("Closes this note (runs no command)")
                                    .clicked();
                            });
                        });
                    });
            });
        // The time starts again while the pointer is on the toast.
        if shown.response.contains_pointer()
            && let Some(t) = self.export_ui.toast.as_mut()
        {
            t.since = Some(now);
        }
        if show {
            self.show_folder();
        } else if dismiss {
            self.export_ui.toast = None;
            self.repaint = true;
        }
    }

    /// The prompt, while it is open: modal, over the whole window.
    pub(crate) fn recalculate_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.export_ui.ask.clone() else {
            return;
        };
        let quiet = self.quiet_setup();
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("recalculate_prompt"))
            .frame(
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                    .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                    .inner_margin(egui::Margin::same(theme::space::L as i8)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, QUESTION);
                ui.add_space(theme::space::S);
                // The setup is named once there are two (M2c.10).
                ui.label(if quiet {
                    format!(
                        "{}. The program shown is from an earlier calculation, and nothing is \
                         exported from it.",
                        capitalized(&ask.why)
                    )
                } else {
                    format!(
                        "Setup {}: {}. The program shown is from an earlier calculation, and \
                         nothing is exported from it.",
                        ask.setup, ask.why
                    )
                });
                theme::hint(
                    ui,
                    "Recalculate generates, posts and verifies the program again and exports \
                     the new one if the verifier passes it. Cancel exports nothing.",
                );
                ui.add_space(theme::space::M);
                ui.horizontal(|ui| {
                    let then = match ask.via {
                        Via::Path(_) => "then job.run with the output file",
                        Via::Dialog => "then the save dialog and job.run with the file",
                        Via::Send => {
                            "then job.run with a file in the cache folder and the G-code \
                             sender started with it"
                        }
                    };
                    if ui
                        .add(
                            ActionButton::new(RECALCULATE)
                                .icon(Icon::Calculate)
                                .primary(),
                        )
                        .on_hover_text(format!(
                            "Calculates {} (job.run: generate, post, verify), {then}, only if \
                             the verifier passes it",
                            if quiet {
                                "the program".to_owned()
                            } else {
                                format!("setup {}", ask.setup)
                            }
                        ))
                        .clicked()
                    {
                        answer = Some(RECALCULATE);
                    }
                    if theme::button(ui, CANCEL)
                        .on_hover_text("Exports nothing; nothing runs")
                        .clicked()
                    {
                        answer = Some(CANCEL);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(CANCEL);
        }
        let Some(answer) = answer else {
            return;
        };
        self.export_ui.ask = None;
        self.repaint = true;
        if answer == RECALCULATE {
            self.recalculate_and_export(ask);
        }
    }
}

/// `text` with its first letter in capitals: "The job changed since…".
fn capitalized(text: &str) -> String {
    let mut c = text.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
