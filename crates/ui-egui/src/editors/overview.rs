//! The Job's inspector (M2f.3, D62): what the inspector shows while the job tree's first row,
//! the Job, is selected, which it is while no other node is ([`crate::Selection::None`]). A
//! click on that row, into empty space of the job tree or of the 3D view, or Escape in the tree
//! gets here ([`Shell::select_nothing`]).
//!
//! It is the job's own editor and nothing else: its name ("Job name" and *Apply job*, one
//! `job.validate` and one `job.edit` of `/meta`). The inspector shows the selected element
//! only (D62): the machine, the parts, the setups and their programs are rows of the job tree
//! with their states, what the job still needs its placeholder rows, and the job-wide state the
//! status bar's. Without a job open it says so.

use crate::Shell;
use crate::theme;
use egui::Ui;

impl Shell {
    /// The inspector while the Job is selected: the job's own editor; without a job, that
    /// none is open.
    pub(super) fn job_inspector(&mut self, ui: &mut Ui) {
        if self.ws.job.is_none() {
            theme::label(ui, "Nothing selected");
            theme::hint(ui, "No job open: create or open one in the Job tab.");
            return;
        }
        self.job_editor(ui);
    }
}

#[cfg(test)]
mod tests;
