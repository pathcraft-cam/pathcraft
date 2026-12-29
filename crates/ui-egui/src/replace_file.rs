//! *Replace file…* (M2n.3): the part inspector's button that points the part at another file,
//! a moved or a revised one. The file dialog picks it, and one `part.replace` reads it and
//! changes the job, one undo step: the part keeps its id, placement and anchor, its operations
//! and nesting instances stay, and the picked faces the new file still has stay picked
//! (`pathcraft_engine::commands::replace`). What the new file has lost comes as warnings in
//! the Messages tab, each naming its operation and face. An operation that kept none of its faces
//! is switched off (D169); its editor says why, and what to do, for as long as it stays
//! switched off and selects all of the part (in this session: the job records no reason).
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
use crate::path_prompt::PathFor;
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
        // The part waits with the shell: the path may come from the path prompt later
        // (M2l.14, where the dialog fails).
        self.ws.replacing = Some(id.to_owned());
        if let Some(path) = self.pick(PathFor::Replace, request) {
            self.picked(PathFor::Replace, path);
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
                self.note_lost_selections(part, &v);
                self.remember(path, FileKind::Part);
                // The part's form shows the job's values again (its units may be the file's).
                self.ws.forms.remove(&format!("part:{part}"));
                self.refresh();
            }
            Err(e) => self.msgs.error(&e, "part.replace"),
        }
        self.repaint = true;
    }

    /// Remembers the operations `part.replace`'s result `v` switched off (`selection_lost`),
    /// so that their editors say why ([`Shell::lost_selection_note`]).
    fn note_lost_selections(&mut self, part: &str, v: &Value) {
        let list = v["diagnostics"].as_array().map_or(&[][..], Vec::as_slice);
        for d in list.iter().filter(|d| d["code"] == "selection_lost") {
            // `/setups/<s>/operations/<o>/geometry/select`, in the job as it was.
            let pointer = d["location"]["pointer"].as_str().unwrap_or_default();
            let mut words = pointer.split('/').skip(2);
            let s = words.next().and_then(|w| w.parse::<usize>().ok());
            let o = words.nth(1).and_then(|w| w.parse::<usize>().ok());
            let id = self
                .ws
                .job
                .as_ref()
                .and_then(|j| j.ops(s?).get(o?)?["id"].as_str().map(str::to_owned));
            if let Some(id) = id {
                self.ws.lost_selection.insert(id, part.to_owned());
            }
        }
    }

    /// What the editor of operation `id` (`op`) says while *Replace file…* has it switched
    /// off: why, and what to do. `None` once it is switched on or selects faces again.
    pub(crate) fn lost_selection_note(&self, id: &str, op: &Value) -> Option<String> {
        let part = self.ws.lost_selection.get(id)?;
        if op["enabled"] != false {
            return None;
        }
        if op["geometry"]["select"] == "all" {
            return Some(format!(
                "Switched off by {REPLACE_FILE}: the new file of part {part} has none of the \
                 geometry this operation had selected, so it selects all of the part and cuts \
                 nothing. Choose its geometry again with Select geometry, then switch it on."
            ));
        }
        // A pocket, chamfer or thread on a 3D part keeps its old faces (D171) for as long as
        // they count in another file than the part's.
        let j = self.ws.job.as_ref()?;
        let sha = j
            .position("parts", part)
            .and_then(|i| j.job["parts"][i]["source"]["sha256"].as_str())?;
        let stale = op["geometry"]["faces_sha256"]
            .as_str()
            .is_some_and(|s| s != sha);
        stale.then(|| {
            format!(
                "Switched off by {REPLACE_FILE}: the new file of part {part} has none of the \
                 faces this operation had picked. It still names the old file's faces and \
                 cannot be switched on. Choose its faces again with Select geometry and apply, \
                 then switch it on."
            )
        })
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
