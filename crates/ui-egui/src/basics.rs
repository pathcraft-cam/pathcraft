//! The basics (M2b.14, architecture §9.1): the prompt before unsaved edits are replaced, undo
//! and redo that say what they took back, the job in the window title, and the actions the
//! ribbon, the inspector and the keyboard share ([`crate::shortcuts`]).
//!
//! **The prompt.** A new job, a job opened (typed, with the dialog, a recent one, an example,
//! a dropped one), *Close job* or closing the window would replace a job with unsaved
//! edits (`job.get`'s `modified`; the engine refuses the replacing command without `discard: true`). The shell
//! asks first, *Save changes* / *Don't save* / *Cancel*, and does nothing else meanwhile:
//!
//! * *Save changes* runs `job.save` (or *Save as…*'s dialog when the job has no file); once
//!   the job is saved, it does what was asked. A save that fails or a dialog that is cancelled
//!   stops there, with the job as it was (the failure is in the Messages tab).
//! * *Don't save* does what was asked with `discard: true`, the same command the CLI and MCP
//!   send.
//! * *Cancel* (or Escape, or a click beside the prompt) does nothing.
//!
//! Each of them runs the code its button runs; there is no command of the prompt's own.

use crate::Shell;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use serde_json::Value;
use serde_json::json;

/// The prompt's buttons.
pub const SAVE_CHANGES: &str = "Save changes";
pub const DONT_SAVE: &str = "Don't save";
pub const CANCEL: &str = "Cancel";

/// How long the undo and redo toast stays, in seconds of the UI's clock.
pub const NOTE_SECONDS: f64 = 4.0;

/// The mark of unsaved edits in the window title.
pub const UNSAVED_MARK: &str = "•";

/// What would replace a job with unsaved edits: what the prompt does after *Save changes* or
/// *Don't save*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replace {
    /// *New job*, for the first machine of the library.
    NewJob,
    /// A job file opened (typed, picked in the dialog, recent, an example).
    Open(String),
    /// Files dropped onto the window, among them a job file: the whole drop waits.
    Drop(Vec<Result<String, String>>),
    /// *Close job* (the ribbon's button and Ctrl+W).
    CloseJob,
    /// The window's close button.
    Close,
}

impl Replace {
    /// What it does, as the prompt says it.
    fn doing(&self) -> String {
        match self {
            Replace::NewJob => "Starting a new job closes this one".to_owned(),
            Replace::Open(p) => format!("Opening {} closes this job", crate::files::file_name(p)),
            Replace::Drop(_) => "Opening the dropped job file closes this one".to_owned(),
            Replace::CloseJob => "Closing the job".to_owned(),
            Replace::Close => "Closing PathCraft closes the job".to_owned(),
        }
    }
}

/// A short note over the 3D view: what an undo or redo took back or made again.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub text: String,
    /// When it was first drawn (the UI's clock).
    since: Option<f64>,
}

/// The state of the basics.
#[derive(Debug, Default)]
pub(crate) struct Basics {
    /// The open prompt and what waits on it.
    pub prompt: Option<Replace>,
    /// The prompt answered a close: the next close request is not cancelled.
    pub closing: bool,
    /// The undo or redo note shown.
    pub note: Option<Note>,
    /// The window title last sent.
    pub title: Option<String>,
    /// The text field that had focus when Enter was pressed this frame: the editor holding it
    /// applies ([`crate::shortcuts`]).
    pub enter: Option<egui::Id>,
}

/// The window title for a job: its file's name (or, without a file, its name), the mark of
/// unsaved edits, and PathCraft's name; the job's name too when it is not the file's.
pub fn window_title(name: Option<&str>, path: Option<&str>, modified: bool) -> String {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    let mut s = match (path.map(crate::files::file_name), name) {
        (Some(file), Some(name)) if file_stem(file) != name => format!("{name} ({file})"),
        (Some(file), _) => file.to_owned(),
        (None, Some(name)) => format!("{name} (not saved yet)"),
        (None, None) => "New job (not saved yet)".to_owned(),
    };
    if modified {
        s.push(' ');
        s.push_str(UNSAVED_MARK);
    }
    s.push_str(" — PathCraft");
    s
}

/// A job file's name without `.pcjob.json` or `.json`.
fn file_stem(file: &str) -> &str {
    file.strip_suffix(".pcjob.json")
        .or_else(|| file.strip_suffix(".json"))
        .unwrap_or(file)
}

impl Shell {
    /// The unsaved edits prompt, when it is open: what waits on it.
    pub fn unsaved_prompt(&self) -> Option<&Replace> {
        self.basics.prompt.as_ref()
    }

    /// The undo or redo note shown over the 3D view ("Undid: move pocket").
    pub fn history_note(&self) -> Option<&str> {
        self.basics.note.as_ref().map(|n| n.text.as_str())
    }

    /// The window title: the open job and its unsaved mark, or PathCraft alone.
    pub fn window_title(&self) -> String {
        match &self.ws.job {
            None => "PathCraft".to_owned(),
            Some(j) => window_title(
                j.job["meta"]["name"].as_str(),
                j.path.as_deref(),
                j.modified,
            ),
        }
    }

    /// The window title last sent to the window (`None` before the first frame).
    pub fn sent_title(&self) -> Option<&str> {
        self.basics.title.as_deref()
    }

    /// True when doing `then` now would replace unsaved edits: the prompt opens and `then`
    /// waits on it. False when it may go ahead (nothing unsaved, or the prompt answered
    /// *Don't save* or *Save changes* for it).
    pub(crate) fn ask_first(&mut self, then: Replace) -> bool {
        let unsaved = self.ws.job.as_ref().is_some_and(|j| j.modified);
        if !unsaved || self.ws.discard {
            return false;
        }
        self.basics.prompt = Some(then);
        true
    }

    /// *New job* (the ribbon's button, the start screen's *Start a new job* and Ctrl+N):
    /// `job.new` for the Preferences' default machine, else the library's first, without a
    /// name, after the prompt when the open job has unsaved edits. The job tree's Machine node
    /// changes the machine and the Job's inspector names it (M2c.9, M2f.3).
    pub(crate) fn new_job(&mut self) {
        if self.ws.new_machine.is_empty() || self.ask_first(Replace::NewJob) {
            return;
        }
        let mut p = json!({
            "machine": self.ws.new_machine,
            "discard": self.ws.discard,
        });
        // The Preferences' default tool libraries (M2i.9): names, never tools.
        let libraries = self.new_job_libraries();
        if !libraries.is_empty() {
            p["libraries"] = json!(libraries);
        }
        self.open_job("job.new", p);
    }

    /// *Close job* (the ribbon's button and Ctrl+W): `job.close`, after the prompt when the
    /// job has unsaved edits; afterwards no job is open and the start screen shows. Nothing
    /// without a job.
    pub(crate) fn close_job(&mut self) {
        if self.ws.job.is_none() || self.ask_first(Replace::CloseJob) {
            return;
        }
        self.begin(Scope::Job);
        if self
            .act("job.close", json!({ "discard": self.ws.discard }))
            .is_none()
        {
            return;
        }
        self.job_replaced(false);
    }

    /// *Undo* (the ribbon's button and Ctrl+Z): `job.undo`, and a note naming the step.
    pub(crate) fn undo(&mut self) {
        self.history_step(true);
    }

    /// *Redo* (the ribbon's button, Ctrl+Y and Ctrl+Shift+Z): `job.redo`, and a note naming
    /// the step.
    pub(crate) fn redo(&mut self) {
        self.history_step(false);
    }

    fn history_step(&mut self, back: bool) {
        let Some(j) = &self.ws.job else {
            return;
        };
        let list = if back { &j.undo } else { &j.redo };
        // The summary the edit was recorded with (`job.get`'s history, next step first).
        let Some(summary) = list.first().cloned() else {
            return;
        };
        self.begin(Scope::History);
        let id = if back { "job.undo" } else { "job.redo" };
        if self.edit(id, json!({})).is_some() {
            let verb = if back { "Undid" } else { "Redid" };
            let what = if summary.trim().is_empty() {
                "the last edit".to_owned()
            } else {
                summary
            };
            self.basics.note = Some(Note {
                text: format!("{verb}: {what}"),
                since: None,
            });
        }
    }

    /// An operation's removal (the bin on its row in the job tree, and Delete, M2c.7):
    /// `op.remove`.
    pub(crate) fn remove_operation(&mut self, id: &str) {
        self.begin(Scope::Edit(format!("op:{id}")));
        self.edit("op.remove", json!({ "id": id }));
    }

    /// The operation `id` moved to `index` of its setup's run order, counted without it (a drag
    /// in the job tree, *Alt+Up* and *Alt+Down*, M2c.7): `op.move`, one undo step.
    pub(crate) fn move_operation(&mut self, id: &str, index: usize) {
        self.begin(Scope::Edit(format!("op:{id}")));
        self.edit("op.move", json!({ "id": id, "index": index }));
    }

    /// The *In program* switch on an operation's row in the job tree and in its inspector, and
    /// its key on the selected operation (M2d.4, M2g.2): the operation switched off, or on
    /// again, with one `op.update` of its `enabled` (one undo step). The setup is out of date
    /// then; the 3D view hides a switched-off operation's toolpath at once by a mask
    /// ([`crate::view3d::View3d::set_ops_hidden`]), and the next calculation leaves it out.
    /// Unapplied edits in the operation's editor stay: its form takes the new `enabled` into
    /// the value it edits (the switch is no field of the form).
    pub(crate) fn switch_operation(&mut self, id: &str) {
        let op_of = |s: &Self| -> Option<Value> {
            let j = s.ws.job.as_ref()?;
            let (s, o) = j.find_op(id)?;
            j.ops(s).get(o).cloned()
        };
        let Some(op) = op_of(self) else {
            return;
        };
        let on = op["enabled"] != false;
        let key = format!("op:{id}");
        self.begin(Scope::Edit(key.clone()));
        if self
            .edit(
                "op.update",
                json!({ "id": id, "changes": { "enabled": !on } }),
            )
            .is_none()
        {
            return;
        }
        let new = op_of(self);
        if let (Some(form), Some(new)) = (self.ws.forms.get_mut(&key), new) {
            let mut was = form.source.clone();
            was["enabled"] = json!(!on);
            if was == new {
                form.source = new;
            }
        }
    }

    /// The switch's key (M2d.4, M2g.2): the selected operation switched off or on
    /// ([`Shell::switch_operation`]); nothing with no operation selected.
    pub(crate) fn switch_selected_operation(&mut self) {
        if let Selection::Op(id) = self.ws.selection.clone() {
            self.switch_operation(&id);
        }
    }

    /// The eye on a row in the job tree, its menu entry and *H* on the selected node (M2g.2):
    /// an operation's toolpath, a part, a setup's stock or a group (everything under it)
    /// hidden in the 3D view, or shown again. View state only: no command, no undo step, no
    /// change of the job or of any status; the view hides it at once by a mask. A group's eye
    /// leaves the eyes under it as they are. Nothing for a node without an eye.
    pub(crate) fn hide_node(&mut self, node: &Selection) {
        if crate::job_tree::eye_label(node, false).is_none() {
            return;
        }
        let (set, id) = match node {
            Selection::Op(id) => (&mut self.ws.hidden_ops, id.clone()),
            Selection::Part(id) => (&mut self.ws.hidden_parts, id.clone()),
            _ => match crate::job_tree::label(node) {
                Some(l) => (&mut self.ws.hidden_rows, l),
                None => return,
            },
        };
        if !set.remove(&id) {
            set.insert(id);
        }
        self.sync_hidden();
        self.repaint = true;
    }

    /// A click on move class `c`'s entry in the 3D view's colour key (M2i.2): those moves
    /// hidden in the view, or shown again. View state as an eye's: no command, no undo step.
    pub(crate) fn toggle_class(&mut self, c: pathcraft_engine::preview::MoveClass) {
        let key = class_key(c);
        if !self.ws.hidden_rows.remove(&key) {
            self.ws.hidden_rows.insert(key);
        }
        self.sync_hidden();
        self.repaint = true;
    }

    /// *H* (M2g.2): the selected node hidden or shown by its eye ([`Shell::hide_node`]).
    pub(crate) fn hide_selected(&mut self) {
        let node = self.ws.selection.clone();
        self.hide_node(&node);
    }

    /// *Alt+Up* and *Alt+Down* (M2c.7): the selected operation one place earlier, or `later`;
    /// nothing at either end of its setup or with no operation selected.
    pub(crate) fn step_operation(&mut self, later: bool) {
        let Selection::Op(id) = self.ws.selection.clone() else {
            return;
        };
        let Some(j) = self.ws.job.as_ref() else {
            return;
        };
        let Some((s, o)) = j.find_op(&id) else {
            return;
        };
        let to = if later {
            o.checked_add(1)
        } else {
            o.checked_sub(1)
        };
        if let Some(to) = to.filter(|t| *t < j.ops(s).len()) {
            self.move_operation(&id, to);
        }
    }

    /// A part's removal (the bin on its row and Delete, M2f.2): `job.edit` removing it.
    pub(crate) fn remove_part(&mut self, id: &str) {
        let Some(i) = self.ws.job.as_ref().and_then(|j| j.position("parts", id)) else {
            return;
        };
        self.begin(Scope::Edit(format!("part:{id}")));
        self.edit(
            "job.edit",
            json!({
                "patch": [{ "op": "remove", "path": format!("/parts/{i}") }],
                "summary": format!("remove part {id}"),
            }),
        );
    }

    /// Setup `id` and its operations removed with one `job.edit`: the bin on its row and
    /// Delete (M2f.2).
    pub(crate) fn remove_setup_named(&mut self, id: &str) {
        let Some(i) = self.ws.job.as_ref().and_then(|j| j.setup_index(id)) else {
            return;
        };
        self.begin(Scope::Edit(format!("setup:{id}")));
        self.edit(
            "job.edit",
            json!({
                "patch": [{ "op": "remove", "path": format!("/setups/{i}") }],
                "summary": format!("remove setup {id}"),
            }),
        );
    }

    /// Delete: removes the node selected in the job tree, as the bin on its row does
    /// ([`Shell::remove_node`]).
    pub(crate) fn delete_selected(&mut self) {
        let node = self.ws.selection.clone();
        self.remove_node(&node);
    }

    /// Removes `node` (M2f.2, D62: deleting is the job tree's): an operation (`op.remove`), a
    /// part, a tool of the job or a setup with its operations (one `job.edit` each); one undo
    /// step, no question. A node without a bin on its row ([`crate::job_tree::bin_of`]: the
    /// machine, a program, a heading, a setup's properties, a new item, a placeholder) removes
    /// nothing.
    pub(crate) fn remove_node(&mut self, node: &Selection) {
        let (key, id) = match node {
            Selection::Op(id) => (format!("op:{id}"), id),
            Selection::Part(id) => (format!("part:{id}"), id),
            Selection::Tool(id) => (format!("tool:{id}"), id),
            Selection::Laser(id) => (format!("laser:{id}"), id),
            Selection::Setup(id) => (format!("setup:{id}"), id),
            _ => return,
        };
        let before = self.ws.job.as_ref().map(|j| j.job.clone());
        match node {
            Selection::Op(_) => self.remove_operation(id),
            Selection::Part(_) => self.remove_part(id),
            Selection::Tool(_) => self.remove_tool(id),
            Selection::Laser(_) => self.remove_laser(id),
            _ => self.remove_setup_named(id),
        }
        // Removed: its editor's edits go with it and choosing its contours ends (M2d.1), so an
        // undo brings the item back as it is in the job. A removal the engine refused keeps
        // them (its error is in the Messages tab).
        if self.ws.job.as_ref().map(|j| &j.job) != before.as_ref() {
            self.cancel_geometry_mode_of(&key);
            self.ws.forms.remove(&key);
        }
    }

    /// Does what waited on the prompt, `discard` as answered.
    fn go_on(&mut self, ctx: &egui::Context, then: Replace, discard: bool) {
        self.ws.discard = discard;
        match then {
            Replace::NewJob => self.new_job(),
            Replace::Open(path) => self.open_job_file(&path),
            Replace::Drop(paths) => self.open_dropped(paths),
            Replace::CloseJob => self.close_job(),
            Replace::Close => {
                self.basics.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.ws.discard = false;
        self.repaint = true;
    }

    /// A close request of the window (eframe's close button, or the system's): with unsaved
    /// edits it is cancelled and the prompt asks; *Save changes* or *Don't save* close it.
    pub(crate) fn close_request(&mut self, ctx: &egui::Context) {
        let asked = ctx.input(|i| i.viewport().close_requested());
        // A machine of the machine library with edits that are not applied holds the close
        // (M2n.1, a message says so). Library edits that are not applied come next (M2i.5):
        // their prompt goes on with the close, which then asks about the job.
        if asked
            && !self.basics.closing
            && (self.machine_library_holds_close()
                || self.library_asks_before_close()
                || self.ask_first(Replace::Close))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if asked {
            // The library's answer holds for this close only.
            self.library_close_asked();
        }
    }

    /// The prompt, while it is open: modal, over the whole window.
    pub(crate) fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(then) = self.basics.prompt.clone() else {
            return;
        };
        let (file, has_file) = match &self.ws.job {
            Some(j) => match &j.path {
                Some(p) => (crate::files::file_name(p).to_owned(), true),
                None => (
                    j.job["meta"]["name"]
                        .as_str()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or("the new job")
                        .to_owned(),
                    false,
                ),
            },
            // The job went away meanwhile (a control request): nothing to save.
            None => {
                self.basics.prompt = None;
                self.go_on(ctx, then, false);
                return;
            }
        };
        let mut answer = None;
        let busy = self.busy_reason();
        let modal = egui::Modal::new(egui::Id::unique("unsaved_prompt"))
            .frame(
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                    .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                    .inner_margin(egui::Margin::same(theme::space::L as i8)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                theme::heading(ui, format!("Save the changes to {file}?"));
                ui.add_space(theme::space::S);
                ui.label(format!(
                    "{}. Its unsaved edits are lost unless you save them first.",
                    then.doing()
                ));
                if !has_file {
                    theme::hint(ui, "The job has no file yet: saving asks where to put it.");
                }
                ui.add_space(theme::space::M);
                ui.horizontal(|ui| {
                    // Saving waits while a long command runs (M2e.8), and so does going on
                    // without saving to anything but closing, which runs no command.
                    let save = ui
                        .add_enabled(
                            busy.is_none(),
                            ActionButton::new(SAVE_CHANGES).icon(Icon::Save).primary(),
                        )
                        .on_hover_text(if has_file {
                            "Runs job.save, then goes on"
                        } else {
                            "Asks where to save the job (Save as…), runs job.save, then goes on"
                        });
                    let save = match &busy {
                        Some(why) => save.on_disabled_hover_text(why.as_str()),
                        None => save,
                    };
                    if save.clicked() {
                        answer = Some(SAVE_CHANGES);
                    }
                    let skip_waits = busy.as_ref().filter(|_| then != Replace::Close);
                    let skip = ui
                        .add_enabled(
                            skip_waits.is_none(),
                            ActionButton::new(DONT_SAVE).icon(Icon::Remove),
                        )
                        .on_hover_text("Goes on without saving: the edits are discarded");
                    let skip = match skip_waits {
                        Some(why) => skip.on_disabled_hover_text(why.as_str()),
                        None => skip,
                    };
                    if skip.clicked() {
                        answer = Some(DONT_SAVE);
                    }
                    if theme::button(ui, CANCEL)
                        .on_hover_text("Keeps the job open as it is; nothing runs")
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
        self.basics.prompt = None;
        self.repaint = true;
        match answer {
            SAVE_CHANGES => {
                if has_file {
                    self.save_job();
                } else {
                    self.save_as_dialog();
                }
                let saved = self.ws.job.as_ref().is_some_and(|j| !j.modified);
                if saved {
                    self.go_on(ctx, then, false);
                }
            }
            DONT_SAVE => self.go_on(ctx, then, true),
            _ => {}
        }
    }

    /// The undo or redo note over the top of the 3D view, for [`NOTE_SECONDS`].
    pub(crate) fn note_ui(&mut self, ctx: &egui::Context, area: egui::Rect) {
        let now = ctx.input(|i| i.time);
        let Some(note) = self.basics.note.as_mut() else {
            return;
        };
        let since = *note.since.get_or_insert(now);
        let left = NOTE_SECONDS - (now - since);
        if left <= 0.0 || !left.is_finite() {
            self.basics.note = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
        let text = note.text.clone();
        // At the top of the canvas, clear of the view's rows above it.
        let at = match self.view.canvas() {
            Some(c) if area.contains_rect(c) => c.center_top() + egui::vec2(0.0, 12.0),
            _ => area.center_top() + egui::vec2(0.0, 40.0),
        };
        egui::Area::new(egui::Id::unique("history_note"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .show(ui, |ui| {
                        ui.set_max_width(360.0);
                        theme::notice(ui, theme::Severity::Info, |ui| {
                            ui.add(egui::Label::new(text).wrap());
                        });
                    });
            });
    }

    /// Sends the window title when it changed ([`Shell::window_title`]).
    pub(crate) fn title_ui(&mut self, ctx: &egui::Context) {
        let title = self.window_title();
        if self.basics.title.as_deref() != Some(title.as_str()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.basics.title = Some(title);
        }
    }

    /// The next undo and redo steps, for the Undo and Redo tooltips
    /// ([`crate::shortcuts::hover_extra`]).
    pub(crate) fn history_next(&self) -> (Option<String>, Option<String>) {
        match &self.ws.job {
            Some(j) => (j.undo.first().cloned(), j.redo.first().cloned()),
            None => (None, None),
        }
    }
}

/// The key under which a hidden move class is kept among the workspace's hidden rows
/// (M2h.10, M2i.2): "Rapid moves".
pub(crate) fn class_key(c: pathcraft_engine::preview::MoveClass) -> String {
    format!("{} moves", crate::view3d::class_label(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_names_the_file_the_job_and_unsaved_edits() {
        let t = |name, path, modified| window_title(name, path, modified);
        assert_eq!(
            t(Some("plate"), Some("/w/plate.pcjob.json"), true),
            "plate.pcjob.json • — PathCraft"
        );
        assert_eq!(
            t(Some("plate"), Some("/w/plate.json"), false),
            "plate.json — PathCraft"
        );
        assert_eq!(
            t(Some("07-pocket-rect"), Some("/w/job.json"), false),
            "07-pocket-rect (job.json) — PathCraft"
        );
        assert_eq!(
            t(Some("bracket"), None, true),
            "bracket (not saved yet) • — PathCraft"
        );
        assert_eq!(
            t(Some("  "), None, true),
            "New job (not saved yet) • — PathCraft"
        );
    }
}
