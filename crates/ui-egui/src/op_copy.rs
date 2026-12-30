//! Copies of an operation (M2l.16): *Duplicate operation* and *Copy to setup…*, the ribbon's
//! Toolpaths tab's Operation group (their home, D62: the ribbon creates), with the operation's
//! context menu and *Ctrl+D* (Duplicate) as the secondary routes.
//!
//! * *Duplicate operation* adds a copy of the selected operation right after it in its setup,
//!   named `<id>-copy` (`<id>-copy-2`, … where that is taken), one `op.add`, one undo step; the
//!   copy is selected.
//! * *Copy to setup…* opens a prompt that lists the job's other setups; *Copy into setup
//!   <id>* adds a copy at the end of that setup's run order, named as a duplicate is (an
//!   operation's id is unique in the job), one `op.add`; its *Cancel* runs nothing.
//!
//! Both are disabled with the reason while no operation is selected; *Copy to setup…* is not
//! offered while the job has one setup, which says "setup" nowhere but *Add setup* (M2c.10). A copy is the operation as the job holds it: its tool, part,
//! geometry choice and every value come with it (a choice of contours of a part that another
//! setup does not hold is the validator's to report).

use crate::Shell;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use serde_json::Value;
use serde_json::json;

/// The Operation group's buttons.
pub const DUPLICATE: &str = "Duplicate operation";
pub const COPY_TO_SETUP: &str = "Copy to setup…";
/// The start of a setup's button in the *Copy to setup…* prompt, before the setup's id.
pub const COPY_INTO: &str = "Copy into setup ";
/// The prompt's *Cancel*.
pub const CANCEL: &str = "Cancel copy";

/// How many names [`free_id`] tries before it gives up (a job holds far fewer operations).
const MAX_TRIES: usize = 10_000;

/// `<base>-copy`, `<base>-copy-2`, … the first that no operation of `job` has; `None` when none
/// of them is free.
fn free_id(job: &crate::workspace::JobState, base: &str) -> Option<String> {
    let taken = |id: &str| job.find_op(id).is_some();
    let first = format!("{base}-copy");
    if !taken(&first) {
        return Some(first);
    }
    (2..MAX_TRIES)
        .map(|n| format!("{base}-copy-{n}"))
        .find(|id| !taken(id))
}

impl Shell {
    /// The selected operation, or why the Operation group cannot act (M2l.16).
    pub fn op_copy_source(&self) -> Result<String, String> {
        if self.ws.job.is_none() {
            return Err("Open a job first".to_owned());
        }
        match &self.ws.selection {
            Selection::Op(id) => Ok(id.clone()),
            _ => Err("Select an operation in the job tree first".to_owned()),
        }
    }

    /// Why *Copy to setup…* cannot act: [`Shell::op_copy_source`]'s reason, or a job of one
    /// setup.
    pub fn copy_to_setup_ready(&self) -> Result<String, String> {
        let id = self.op_copy_source()?;
        let setups = self.ws.job.as_ref().map_or(0, |j| j.setups().len());
        if setups < 2 {
            return Err("The job has one setup: add another to copy into".to_owned());
        }
        Ok(id)
    }

    /// *Duplicate operation*: a copy of operation `id` right after it, selected. Whether it was
    /// added.
    pub(crate) fn duplicate_op(&mut self, id: &str) -> bool {
        let Some(j) = &self.ws.job else { return false };
        let Some((s, o)) = j.find_op(id) else {
            return false;
        };
        let (Some(setup), Some(op)) = (
            j.setups()
                .get(s)
                .and_then(|x| x["id"].as_str())
                .map(str::to_owned),
            j.ops(s).get(o).cloned(),
        ) else {
            return false;
        };
        let Some(new) = free_id(j, id) else {
            return false;
        };
        self.add_copy(op, &new, &setup, Some(o.saturating_add(1)))
    }

    /// *Copy into setup `setup`*: a copy of operation `id` at the end of `setup`'s run order,
    /// selected. Whether it was added.
    pub(crate) fn copy_op_to(&mut self, id: &str, setup: &str) -> bool {
        let Some(j) = &self.ws.job else { return false };
        let Some(op) = j.find_op(id).and_then(|(s, o)| j.ops(s).get(o).cloned()) else {
            return false;
        };
        let Some(new) = free_id(j, id) else {
            return false;
        };
        self.add_copy(op, &new, setup, None)
    }

    fn add_copy(&mut self, mut op: Value, new: &str, setup: &str, index: Option<usize>) -> bool {
        op["id"] = Value::String(new.to_owned());
        let mut params = json!({ "setup": setup, "op": op });
        if let Some(i) = index {
            params["index"] = json!(i);
        }
        if self.edit("op.add", params).is_none() {
            return false;
        }
        self.select(Selection::Op(new.to_owned()));
        true
    }

    /// The Toolpaths tab's Operation group (M2l.16).
    pub(crate) fn operation_group(&mut self, ui: &mut egui::Ui) {
        use crate::ribbon::Size;
        let dup = self.op_copy_source();
        let copy = self.copy_to_setup_ready();
        if crate::ribbon::ribbon_button(
            ui,
            DUPLICATE,
            Size::Small,
            dup.as_ref().map(|_| ()).map_err(String::as_str),
        ) && let Ok(id) = &dup
        {
            self.duplicate_op(id);
        }
        // A job of one setup says "setup" nowhere but *Add setup* (M2c.10): it offers no copy
        // to another.
        if !self.quiet_setup()
            && crate::ribbon::ribbon_button(
                ui,
                COPY_TO_SETUP,
                Size::Small,
                copy.as_ref().map(|_| ()).map_err(String::as_str),
            )
            && let Ok(id) = copy
        {
            self.ws.copy_op = Some(id);
        }
    }

    /// The *Copy to setup…* prompt while it is open: a button per other setup, and *Cancel*.
    pub(crate) fn copy_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.ws.copy_op.clone() else {
            return;
        };
        let (Some(j), Ok(_)) = (&self.ws.job, self.copy_to_setup_ready()) else {
            self.ws.copy_op = None;
            return;
        };
        let own = j
            .find_op(&id)
            .and_then(|(s, _)| j.setups().get(s))
            .and_then(|s| s["id"].as_str())
            .map(str::to_owned);
        let others: Vec<String> = j
            .setups()
            .iter()
            .filter_map(|s| s["id"].as_str())
            .filter(|s| Some(*s) != own.as_deref())
            .map(str::to_owned)
            .collect();
        let mut answer: Option<Option<String>> = None;
        let modal = egui::Modal::new(egui::Id::unique("copy_to_setup_prompt"))
            .frame(crate::tool_library::prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, format!("Copy operation {id} to which setup?"));
                ui.add_space(theme::space::S);
                theme::hint(
                    ui,
                    "The copy goes last in that setup's run order, with every value of the \
                     operation; Undo takes it back.",
                );
                ui.add_space(theme::space::M);
                ui.horizontal_wrapped(|ui| {
                    for s in &others {
                        let label = format!("{COPY_INTO}{s}");
                        if ui
                            .add(ActionButton::new(s).named(&label))
                            .on_hover_text(format!(
                                "Adds the copy at the end of setup {s} (runs op.add)"
                            ))
                            .clicked()
                        {
                            answer = Some(Some(s.clone()));
                        }
                    }
                    if theme::button(ui, CANCEL)
                        .on_hover_text("Copies nothing; nothing runs")
                        .clicked()
                    {
                        answer = Some(None);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(None);
        }
        if let Some(a) = answer {
            self.ws.copy_op = None;
            if let Some(setup) = a {
                self.copy_op_to(&id, &setup);
            }
        }
    }
}
