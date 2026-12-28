//! *Replace file…* (M2n.3): the part inspector's button that points the part at another file,
//! a moved or a revised one. The file dialog picks it, and one `part.replace` reads it and
//! changes the job, one undo step: the part keeps its id, placement and anchor, its operations
//! and nesting instances stay, and the picked faces the new file still has stay picked
//! (`pathcraft_engine::commands::replace`). What the new file has lost comes as warnings in
//! the Messages tab, each naming its operation and face.
//!
//! `part.replace` reads and tessellates the file, so it runs off the UI thread with *Cancel*
//! ([`crate::busy`]); a cancelled or failed replacement changes nothing. The part's context
//! menu offers the same button ([`crate::context_menu`]). Tests: `replace_file/tests.rs`.

use crate::Shell;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use crate::files::DialogRequest;
use crate::files::FileKind;
use crate::files::PART_FILTERS;
use crate::files::directory;
use crate::files::file_name;
use crate::messages::Scope;
use egui::Ui;
use pathcraft_engine::CommandError;
use serde_json::Value;
use serde_json::json;
use std::path::Path;

/// The button's label, in the part inspector and the part's context menu.
pub const REPLACE_FILE: &str = "Replace file…";

impl Shell {
    /// Why *Replace file…* cannot run now for a part whose editor holds unapplied values
    /// (`dirty`).
    pub(crate) fn replace_file_why_not(&self, dirty: bool) -> Result<(), String> {
        if let Some(why) = self.busy_reason() {
            return Err(why);
        }
        self.dialog_ready().map_err(str::to_owned)?;
        if dirty {
            return Err("Apply the part's changed fields first (Apply part)".to_owned());
        }
        Ok(())
    }

    /// The part inspector's *Replace file…* for part `id`.
    pub(crate) fn replace_file_ui(&mut self, ui: &mut Ui, id: &str, dirty: bool) {
        let ready = self.replace_file_why_not(dirty);
        let tip = format!(
            "Reads the part from another file: the same model moved, or a revised one. The part \
             keeps its place, its operations and its copies on the stock; a picked face stays \
             picked when the new file has it unchanged, and each one it has not is named in the \
             Messages tab. One step to undo.\n{}",
            crate::actions::tooltip(REPLACE_FILE).unwrap_or_default()
        );
        let r = ui.add_enabled(ready.is_ok(), egui::Button::new(REPLACE_FILE));
        let r = match &ready {
            Ok(()) => r.on_hover_text(tip),
            Err(why) => r.on_disabled_hover_text(format!("{tip}\n{why}")),
        };
        if r.clicked() {
            self.replace_file_dialog(id);
        }
    }

    /// The dialog picks the new file of part `id`, starting beside the file it reads now.
    pub(crate) fn replace_file_dialog(&mut self, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(i) = j.position("parts", id) else {
            return;
        };
        let now = j.job["parts"][i]["source"]["path"]
            .as_str()
            .unwrap_or_default();
        // A relative path is beside the job file.
        let beside = if Path::new(now).is_absolute() {
            directory(now)
        } else {
            j.path.as_deref().and_then(directory)
        };
        self.begin(Scope::Edit(format!("part:{id}")));
        let request = DialogRequest {
            title: "Replace the part's file",
            filters: PART_FILTERS,
            directory: beside
                .or_else(|| self.pref_folder(FileKind::Part))
                .or_else(|| self.start_dir(FileKind::Part)),
            file_name: None,
        };
        if let Some(path) = self.pick(false, request) {
            self.replace_file(id, &path);
        }
    }

    /// `part.replace` of part `id` with the file at `path`, off the UI thread.
    pub(crate) fn replace_file(&mut self, id: &str, path: &str) {
        self.drive(Next::Run(Run {
            id: "part.replace".to_owned(),
            params: json!({ "part": id, "path": path }),
            doing: format!("Reading {} for part {id}", file_name(path)),
            then: Task::Replace {
                part: id.to_owned(),
                path: path.to_owned(),
            },
        }));
    }

    /// Applies `part.replace`'s result: its warnings and notes in the Messages tab, the job and
    /// the 3D view read again; its error in the Messages tab.
    pub(crate) fn replace_resume(
        &mut self,
        part: &str,
        path: &str,
        result: Result<Value, CommandError>,
    ) {
        match result {
            Ok(v) => {
                self.msgs.diagnostics(&v, "part.replace");
                self.remember(path, FileKind::Part);
                // The part's form shows the job's values again (its units may be the file's).
                self.ws.forms.remove(&format!("part:{part}"));
                self.refresh();
            }
            Err(e) => self.msgs.error(&e, "part.replace"),
        }
        self.repaint = true;
    }

    /// A cancelled `part.replace`: nothing changed.
    pub(crate) fn replace_cancelled(&mut self, part: &str) {
        self.cancel_note(format!(
            "Replacing the file cancelled: part {part} reads the file it read before"
        ));
    }
}

#[cfg(test)]
#[path = "replace_file/tests.rs"]
mod tests;
