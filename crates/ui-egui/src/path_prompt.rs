//! The path prompt (M2l.14): when the native file dialog fails (on Linux, no XDG desktop portal
//! and no `zenity`), a built-in prompt asks for the file's path instead, for every file action
//! that has a dialog: *Open…*, *Import part…*, *Save as…*, *Export G-code…* and the tool
//! library's *Import library…* and *Export library…*.
//!
//! The dialog's failure is still an error of the action under way (golden rule 2); the prompt
//! opens beside it with the dialog's title, filled with the directory and file name the dialog
//! would have started with. *OK* (or Enter) takes the path as the dialog's answer would have
//! been taken, so the same commands run with the same checks; a path that is not absolute, or
//! that names a folder (it ends with a separator, or is a folder that is there), is refused in
//! the prompt, which stays open. A save path (*Save as…*, *Export G-code…*, *Export
//! library…*) to a file that is there already, once its extension is added, is written only
//! after *Replace it*, as the native save dialog asks first; editing the path asks again.
//! *Cancel* (or Escape) closes it and runs nothing.
//! Tests: `file_tests.rs`.

use crate::Shell;
use crate::files::DialogRequest;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use std::path::Path;

/// The prompt's buttons and field, by their labels.
pub const PATH_OK: &str = "Use this path";
pub const PATH_CANCEL: &str = "Cancel";
pub const PATH_FIELD: &str = "File path";
pub const PATH_REPLACE: &str = "Replace it";

/// What the path is for: the action whose dialog failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathFor {
    /// *Open…*: a job file.
    Open,
    /// *Import part…*: a part or drawing.
    Import,
    /// *Save as…*: where the job goes.
    SaveAs,
    /// *Export G-code…*: where the program goes.
    Export,
    /// The tool library's *Import library…*.
    LibraryImport,
    /// The tool library's *Export library…*.
    LibraryExport,
    /// A part's *Replace file…* (M2n.3): the part's new file, for the part the shell keeps
    /// (`Workspace::replacing`).
    Replace,
}

impl PathFor {
    /// Whether the dialog was a save dialog.
    pub(crate) fn save(self) -> bool {
        matches!(
            self,
            PathFor::SaveAs | PathFor::Export | PathFor::LibraryExport
        )
    }
}

/// The open prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathPrompt {
    pub for_: PathFor,
    /// The dialog's title.
    pub title: &'static str,
    pub text: String,
    /// Why the last path typed was refused.
    pub problem: Option<String>,
    /// The save path, as it would be written, that is there already and waits for *Replace
    /// it*; it goes when the text changes.
    pub replace: Option<String>,
    /// Whether the field still has to take the keyboard focus.
    focus: bool,
}

impl PathPrompt {
    /// The prompt for the failed dialog `request`, filled with its directory and file name.
    pub(crate) fn new(for_: PathFor, request: &DialogRequest) -> PathPrompt {
        let text = match (&request.directory, &request.file_name) {
            (Some(dir), Some(name)) => Path::new(dir).join(name).display().to_string(),
            (Some(dir), None) => {
                let mut d = dir.clone();
                if !d.ends_with(std::path::MAIN_SEPARATOR) {
                    d.push(std::path::MAIN_SEPARATOR);
                }
                d
            }
            (None, Some(name)) => name.clone(),
            (None, None) => String::new(),
        };
        PathPrompt {
            for_,
            title: request.title,
            text,
            problem: None,
            replace: None,
            focus: true,
        }
    }
}

impl Shell {
    /// The path prompt, while one is open.
    pub(crate) fn path_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.files.path_prompt.take() else {
            return;
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("path_prompt"))
            .frame(
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                    .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                    .inner_margin(egui::Margin::same(theme::space::L as i8)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(480.0);
                theme::heading(ui, prompt.title);
                ui.add_space(theme::space::S);
                ui.label(
                    "The system's file dialog could not be shown. Type the file's full path \
                     instead.",
                );
                ui.add_space(theme::space::S);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut prompt.text)
                        .desired_width(f32::INFINITY)
                        .hint_text("/folder/file"),
                );
                let field =
                    field.labelled_by(ui.label(theme::colored(PATH_FIELD, theme::color::HINT)).id);
                if std::mem::take(&mut prompt.focus) {
                    field.request_focus();
                }
                if field.changed() {
                    prompt.replace = None;
                    prompt.problem = None;
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    answer = Some(true);
                }
                if let Some(p) = &prompt.problem {
                    theme::status(ui, theme::Severity::Error, p);
                }
                if let Some(file) = &prompt.replace {
                    theme::status(
                        ui,
                        theme::Severity::Warning,
                        format!("{file} is there already. Replace it?"),
                    );
                }
                ui.add_space(theme::space::M);
                ui.horizontal(|ui| {
                    let ok = if prompt.replace.is_some() {
                        ActionButton::new(PATH_REPLACE).icon(Icon::Save).primary()
                    } else {
                        ActionButton::new(PATH_OK).icon(Icon::Open).primary()
                    };
                    if ui.add(ok).clicked() {
                        answer = Some(true);
                    }
                    if ui.add(ActionButton::new(PATH_CANCEL)).clicked() {
                        answer = Some(false);
                    }
                });
            });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        match answer {
            None => self.files.path_prompt = Some(prompt),
            Some(false) => self.repaint = true,
            Some(true) => {
                self.repaint = true;
                let path = prompt.text.trim().to_owned();
                if !Path::new(&path).is_absolute() {
                    prompt.problem = Some(if path.is_empty() {
                        "Type the file's path.".to_owned()
                    } else {
                        format!("{path} is not a full path: start it at the top folder.")
                    });
                    prompt.focus = true;
                    self.files.path_prompt = Some(prompt);
                    return;
                }
                // A folder is no file to open or write (review of #205): "/w/jobs/" would
                // become the hidden file "/w/jobs/.pcjob.json", "/w/jobs" "/w/jobs.pcjob.json".
                if path.ends_with(['/', '\\']) || self.is_dir(&path) {
                    prompt.problem = Some(format!(
                        "{path} is a folder: type the file's name after it."
                    ));
                    prompt.focus = true;
                    self.files.path_prompt = Some(prompt);
                    return;
                }
                // A file that is there is replaced only once the user said so.
                if prompt.for_.save() {
                    let target = crate::files::save_path(prompt.for_, &path);
                    if prompt.replace.as_deref() != Some(target.as_str()) && self.exists(&target) {
                        prompt.replace = Some(target);
                        self.files.path_prompt = Some(prompt);
                        return;
                    }
                }
                self.begin(match prompt.for_ {
                    PathFor::Open | PathFor::SaveAs => Scope::Job,
                    PathFor::Import => Scope::Import,
                    PathFor::Replace => Scope::Edit(format!(
                        "part:{}",
                        self.ws.replacing.clone().unwrap_or_default()
                    )),
                    PathFor::Export => Scope::Export(self.setup.clone().unwrap_or_default()),
                    PathFor::LibraryImport | PathFor::LibraryExport => crate::tool_library::scope(),
                });
                self.picked(prompt.for_, path);
            }
        }
    }
}
