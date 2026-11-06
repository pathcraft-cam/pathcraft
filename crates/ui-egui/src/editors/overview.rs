//! The job's overview (M2c.11, owner review 2, point 14): what the inspector shows while nothing
//! is selected, in place of the last item clicked. A click into empty space of the job tree or
//! of the 3D view, or Escape in the tree, gets here ([`Shell::select_nothing`]).
//!
//! From the top:
//!
//! * the job's name, the one field of the view (M2c.9's job editor: "Job name" and *Apply job*,
//!   one `job.validate` and one `job.edit` of `/meta`);
//! * the machine: its id, its name and its controller's dialect from the machine library, or
//!   that the job holds it inline, or that the library lacks it;
//! * the parts: how many, and their names;
//! * the setups: how many, and each setup's program in the Verify tab's words (`not
//!   calculated`, `out of date`, `passed with 2 warnings`, `failed with 20 blocking findings`;
//!   [`crate::job_tree::ProgramState::status`]); with one setup (M2c.10), its stock and its
//!   program, without the word "setup";
//! * the next step: the job tree's next placeholder (M2b.18) as a button that selects it, as
//!   its row does (the inspector shows where the step is done, the ribbon its tab); why it is
//!   needed and where it is done are in the button's tooltip.
//!
//! The view carries no notes (M2d.3): how the inspector is used is the tooltip of the
//! Overview group's title.
//!
//! Everything but the name is read-only and comes from what the shell holds already (the job
//! as `job.get` returned it, the machine library, the calculations): the view runs no command
//! of its own, and its next-step button only selects ([`crate::actions::LOCAL_PREFIXES`]).

use crate::Shell;
use crate::icons::Icon;
use crate::job_tree::Status;
use crate::job_tree::TodoItem;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use egui::Ui;

/// The start of the label of the overview's next-step button: "Next: import a part".
pub const NEXT: &str = "Next: ";

/// The overview of the open job, as its lines read.
#[derive(Debug, Clone, PartialEq)]
pub struct Overview {
    /// "Machine: generic-grbl-300x300 · Generic GRBL router 300x300 · grbl-1.1".
    pub machine: String,
    /// "Parts: none", "Parts (2): plate, block".
    pub parts: String,
    /// "Setups (2):"; with one setup or none (M2c.10), the stock: "Stock: aluminium · box 80 ×
    /// 60 × 15 mm", "Stock and origin: not chosen yet".
    pub setups: String,
    /// One line per setup, its program's state: "Setup top: not calculated"; with one setup
    /// (M2c.10), "Program: not calculated".
    pub programs: Vec<(String, Status)>,
    /// The next step (the job tree's next placeholder); `None` when nothing is missing.
    pub next: Option<TodoItem>,
    /// The job's one setup is quiet (M2c.10).
    pub quiet: bool,
}

/// What the overview says when no step is missing.
pub const NOTHING_MISSING: &str = "Nothing missing: each program's state is above";

impl Overview {
    /// Its lines, top to bottom, as the inspector shows them (the next step as its button's
    /// label); the tests read them.
    #[cfg(test)]
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![
            self.machine.clone(),
            self.parts.clone(),
            self.setups.clone(),
        ];
        out.extend(self.programs.iter().map(|(l, _)| l.clone()));
        out.push(match &self.next {
            Some(i) => next_label(i, self.quiet),
            None => NOTHING_MISSING.to_owned(),
        });
        out
    }
}

/// The label of the next-step button: "Next: import a part", "Next: calculate (setup top)";
/// with `quiet` (one setup, M2c.10) without the setup: "Next: calculate".
pub fn next_label(item: &TodoItem, quiet: bool) -> String {
    match item.todo.setup() {
        Some(s) if !quiet => format!("{NEXT}{} (setup {s})", item.what),
        _ => format!("{NEXT}{}", item.what),
    }
}

/// `n` things and their names: "Parts: none", "Parts (2): plate, block".
fn listed(what: &str, names: &[String]) -> String {
    if names.is_empty() {
        format!("{what}: none")
    } else {
        format!("{what} ({}): {}", names.len(), names.join(", "))
    }
}

impl Shell {
    /// The overview of the open job; `None` without one.
    pub(crate) fn overview(&self) -> Option<Overview> {
        let j = self.ws.job.as_ref()?;
        let id = j.machine_id().unwrap_or_default();
        let inline = &j.job["machine"]["inline"];
        let machine = if id.is_empty() {
            "Machine: none".to_owned()
        } else if inline.is_object() {
            match inline["controller"]["dialect"].as_str() {
                Some(d) => format!("Machine: {id} (inline in the job) · {d}"),
                None => format!("Machine: {id} (inline in the job)"),
            }
        } else {
            match self.ws.machines.iter().find(|m| m["id"] == id) {
                Some(m) => {
                    let mut line = format!("Machine: {id}");
                    for k in ["name", "dialect"] {
                        if let Some(t) = m[k].as_str().filter(|t| !t.is_empty()) {
                            line.push_str(" · ");
                            line.push_str(t);
                        }
                    }
                    line
                }
                None => format!("Machine: {id} (not in the machine library)"),
            }
        };
        let setups = j.ids("setups");
        // One setup is quiet (M2c.10): its stock and its program, as the job's.
        let quiet = self.quiet_setup();
        let programs = setups
            .iter()
            .map(|s| {
                let st = self.program_state(s).status();
                if quiet {
                    (format!("Program: {}", st.text), st)
                } else {
                    (format!("Setup {s}: {}", st.text), st)
                }
            })
            .collect();
        let setups = match (quiet, j.setups().first()) {
            (true, Some(s)) => format!(
                "Stock: {}",
                crate::job_tree::stock_text(&s["stock"], self.units())
            ),
            (true, None) => "Stock and origin: not chosen yet".to_owned(),
            (false, _) => format!("Setups ({}):", setups.len()),
        };
        Some(Overview {
            machine,
            parts: listed("Parts", &j.ids("parts")),
            setups,
            programs,
            next: self.todos().into_iter().next(),
            quiet,
        })
    }

    /// The inspector while nothing is selected: the job's name, then its overview.
    pub(super) fn overview_ui(&mut self, ui: &mut Ui) {
        let Some(o) = self.overview() else {
            theme::label(ui, "Nothing selected");
            theme::hint(ui, "No job open: create or open one in the Job tab.");
            return;
        };
        self.job_editor(ui);
        let mut select = None;
        // How the inspector is used, in the title's tooltip (M2d.3).
        let about = "Select a node of the job tree, or click a part, a contour or a toolpath \
                     segment in the 3D view, to see it here; a click into empty space comes back \
                     to this overview.";
        theme::group_about(ui, Some(Icon::Info), "Overview", Some(about), |ui| {
            theme::icon_text(ui, Icon::Machine, theme::color::LABEL, &o.machine);
            theme::icon_text(ui, Icon::Part, theme::color::LABEL, &o.parts);
            let icon = if o.quiet { Icon::Stock } else { Icon::Setup };
            theme::icon_text(ui, icon, theme::color::LABEL, &o.setups);
            for (line, st) in &o.programs {
                ui.horizontal(|ui| {
                    ui.add_space(theme::space::L);
                    theme::icon_text(ui, st.icon, st.color, line);
                });
            }
        });
        theme::group_with(ui, Some(Icon::ChevronRight), "Next step", |ui| {
            match &o.next {
                Some(i) => {
                    let label = next_label(i, o.quiet);
                    if ui
                        .add(ActionButton::new(&label).icon(i.icon()).primary())
                        .on_hover_text(format!(
                            "{}\n{}\nSelects its place in the job tree (runs no command)",
                            i.why, i.place
                        ))
                        .clicked()
                    {
                        select = Some(Selection::Todo(i.todo.clone()));
                    }
                }
                None => {
                    theme::label(ui, NOTHING_MISSING);
                }
            }
        });
        if let Some(s) = select {
            self.select(s);
        }
    }
}

#[cfg(test)]
mod tests;
