//! Context menus (M2f.5, D62): a right click on a job tree row, or on a part, a toolpath segment
//! or empty space in the 3D view, opens the menu of that node ([`Shell::node_menu`]). The menu
//! is a **secondary route**: it offers only actions that have a home button elsewhere, each
//! under that button's name and running that button's code, disabled with the same reason
//! (architecture §9.1, "One role per area"). No action lives in a menu alone.
//!
//! What a node's menu offers, from the homes of its actions:
//!
//! * an operation: the bin (*Remove operation pocket*), the eye (*Hide operation pocket*, *Show
//!   …*, M2g.2), the *In program* switch (*Switch off operation pocket*, *Switch on …*) and the
//!   run order (*Move operation up*, *Move operation down*) of the job tree, the 3D view's
//!   *Operations shown* (*Show only this operation*, *Show all operations*), the Toolpaths tab's
//!   *Duplicate operation* and *Copy to setup…* (M2l.16), and for a
//!   V-carving its editor's *Make an inlay plug…* (M5.40);
//! * a part: its bin, its eye (*Hide part plate*, *Show part plate*) and its inspector's
//!   *Replace file…* (M2n.3);
//! * a tool, a laser, a setup (with two or more): its bin;
//! * the Tools heading: *Add tool*, *Add laser head* on a machine with a laser head (the New tool
//!   editor's, M2m.3) and *Tool library…*; the Parts heading: *Import part…*; a
//!   setup's Operations: the Toolpaths tab's *Add …* buttons; the Job: *Add setup* (the ribbon's
//!   creators, which create in them);
//! * a Program: the program bar's actions in its state (*Calculate setup* or, with one setup,
//!   *Calculate all*; *Simulate* and *Export G-code…*; M2g.10), and its inspector's links to
//!   the G-code and Verify tabs.
//!
//! The machine, a setup's properties and items, a new item and a placeholder have no menu. A
//! right click in the 3D view first selects what it is on, as a left click does, so the menu
//! is the selected node's; while an operation's contours are chosen (M2d.1) there is none.
//! Tests: `context_menu_tests.rs`.

use crate::Shell;
use crate::job_tree;
use crate::workspace::Selection;
use egui::Ui;

/// One entry of a node's menu: the home button's label, and why it is disabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub disabled: Option<String>,
}

impl Entry {
    fn on(label: impl Into<String>) -> Entry {
        Entry {
            label: label.into(),
            disabled: None,
        }
    }

    fn when(label: impl Into<String>, enabled: Result<(), String>) -> Entry {
        Entry {
            label: label.into(),
            disabled: enabled.err(),
        }
    }
}

impl Shell {
    /// The entries of `node`'s menu, top to bottom; empty for a node without one.
    pub fn menu_entries(&self, node: &Selection) -> Vec<Entry> {
        let busy = self.busy_reason();
        let ready = |e: Result<(), String>| match &busy {
            Some(why) => Err(why.clone()),
            None => e,
        };
        let has_job = || {
            self.ws
                .job
                .as_ref()
                .map(|_| ())
                .ok_or_else(|| "Open a job first".to_owned())
        };
        let bin = |node: &Selection| {
            job_tree::bin_of(node)
                .map(|(start, id, _)| Entry::when(format!("{start}{id}"), ready(Ok(()))))
        };
        // The eye (M2g.2): view state, so it works while a command runs too.
        let eye = |node: &Selection| {
            let hidden = self.eye_hidden(node)?;
            job_tree::eye_label(node, hidden)
                .map(|(start, id, _)| Entry::on(format!("{start}{id}")))
        };
        let mut out = Vec::new();
        match node {
            Selection::Op(id) => {
                let j = self.ws.job.as_ref();
                let place = j.and_then(|j| {
                    let (s, o) = j.find_op(id)?;
                    Some((o, j.ops(s).len(), j.ops(s).get(o)?["enabled"] != false))
                });
                let (index, count, on) = place.unwrap_or((0, 0, true));
                out.extend(bin(node));
                out.extend(eye(node));
                let switch = if on {
                    job_tree::SWITCH_OFF_OP
                } else {
                    job_tree::SWITCH_ON_OP
                };
                out.push(Entry::when(format!("{switch}{id}"), ready(Ok(()))));
                let first = (index == 0).then(|| "It runs first in its setup".to_owned());
                let last = (index + 1 >= count).then(|| "It runs last in its setup".to_owned());
                out.push(Entry::when(
                    job_tree::MOVE_UP,
                    ready(first.map_or(Ok(()), Err)),
                ));
                out.push(Entry::when(
                    job_tree::MOVE_DOWN,
                    ready(last.map_or(Ok(()), Err)),
                ));
                // The Toolpaths tab's Operation group (M2l.16), for this operation.
                // A job of one setup offers no copy to another (M2c.10).
                out.push(Entry::when(crate::op_copy::DUPLICATE, ready(Ok(()))));
                if !self.quiet_setup() {
                    out.push(Entry::when(crate::op_copy::COPY_TO_SETUP, ready(Ok(()))));
                }
                // The 3D view's Operations shown (M2b.21), for this operation.
                let drawn = self.view.operations().iter().any(|o| o.op == *id);
                let why = "Calculate first: the 3D view has no toolpath of this operation";
                out.push(Entry::when(
                    crate::view3d::SHOW_ONLY_OP,
                    if drawn { Ok(()) } else { Err(why.to_owned()) },
                ));
                // A V-carving's *Make an inlay plug…* (M5.40), its editor's button.
                let carving = j.is_some_and(|j| {
                    j.find_op(id)
                        .and_then(|(s, o)| j.ops(s).get(o))
                        .is_some_and(|op| {
                            op["kind"]["vcarve"].is_object()
                                && crate::inlay::plug_of(&j.job, op).is_none()
                        })
                });
                if let (true, Some(j)) = (carving, j) {
                    let why = crate::inlay::can_be_pocket(&j.job, id);
                    out.push(Entry::when(crate::inlay::MAKE_PLUG, ready(why)));
                }
                out.push(Entry::when(
                    crate::view3d::SHOW_ALL_OPS,
                    match self.view.focus() {
                        Some(_) => Ok(()),
                        None => Err("All operations are shown".to_owned()),
                    },
                ));
            }
            Selection::Part(id) => {
                out.extend(bin(node));
                out.extend(eye(node));
                // The part inspector's *Replace file…* (M2n.3).
                let dirty = self
                    .ws
                    .forms
                    .get(&format!("part:{id}"))
                    .is_some_and(|f| f.changed());
                out.push(Entry::when(
                    crate::replace_file::REPLACE_FILE,
                    self.replace_file_why_not(dirty),
                ));
            }
            Selection::Tool(_) | Selection::Laser(_) => {
                out.extend(bin(node));
            }
            Selection::Setup(_) => {
                out.extend(bin(node));
                out.extend(eye(node));
            }
            Selection::Tools => {
                out.push(Entry::when("Add tool", ready(has_job())));
                // A laser on a machine with a laser head (M2m.3).
                if self.machine_has_laser() {
                    out.push(Entry::when(
                        crate::editors::lasers::ADD_LASER,
                        ready(has_job()),
                    ));
                }
                out.push(Entry::on(crate::tool_library::OPEN));
            }
            Selection::Parts => {
                let dialog = has_job().and(self.dialog_ready().map_err(str::to_owned));
                out.push(Entry::when("Import part…", ready(dialog)));
                out.extend(eye(node));
            }
            Selection::Group(setup, crate::workspace::SetupGroup::Operations) => {
                let ok = ready(has_job()).and(
                    self.ws
                        .job
                        .as_ref()
                        .and_then(|j| j.setup_index(setup))
                        .map(|_| ())
                        .ok_or_else(|| "Choose the stock and origin first".to_owned()),
                );
                for (kind, label) in crate::ribbon::OP_KINDS {
                    let why = self.kind_unusable(kind).map_or(Ok(()), Err);
                    out.push(Entry::when(label, ok.clone().and(why)));
                }
                out.extend(eye(node));
            }
            Selection::Program(s) => {
                for (label, why) in self
                    .program_bar_of(s)
                    .map(|b| b.actions)
                    .unwrap_or_default()
                {
                    out.push(Entry::when(label, ready(why)));
                }
                out.push(Entry::on(crate::editors::SHOW_GCODE));
                out.push(Entry::on(crate::editors::SHOW_REPORT));
            }
            Selection::None if self.ws.job.is_some() => {
                out.push(Entry::when("Add setup", ready(Ok(()))));
            }
            _ => {}
        }
        out
    }

    /// Draws `node`'s menu ([`Shell::menu_entries`]) and runs the entry clicked, as its home
    /// button does. Each entry's tooltip says what it does and the commands it runs, as its
    /// button's.
    pub(crate) fn node_menu(&mut self, ui: &mut Ui, node: &Selection) {
        let entries = self.menu_entries(node);
        if entries.is_empty() {
            ui.close();
            return;
        }
        let mut chosen = None;
        for e in &entries {
            let r = ui.add_enabled(e.disabled.is_none(), egui::Button::new(&e.label));
            let runs = crate::ribbon::runs(&e.label);
            let r = match &e.disabled {
                Some(why) => r.on_disabled_hover_text(format!("{why}\n{runs}")),
                None => r.on_hover_text(runs),
            };
            if r.clicked() {
                chosen = Some(e.label.clone());
            }
        }
        if let Some(label) = chosen {
            ui.close();
            self.run_entry(node, &label);
        }
    }

    /// Runs the menu entry `label` of `node`: the code its home button runs.
    pub(crate) fn run_entry(&mut self, node: &Selection, label: &str) {
        use crate::view3d::OperationFocus;
        if label.starts_with(job_tree::REMOVE_OP)
            || label.starts_with(job_tree::REMOVE_TOOL)
            || label.starts_with(job_tree::REMOVE_LASER)
            || label.starts_with(job_tree::REMOVE_PART)
            || label.starts_with(job_tree::REMOVE_SETUP)
        {
            self.remove_node(node);
            return;
        }
        if job_tree::EYES.iter().any(|p| label.starts_with(p)) {
            self.hide_node(node);
            return;
        }
        if let Selection::Op(id) = node {
            if label.starts_with(job_tree::SWITCH_OFF_OP)
                || label.starts_with(job_tree::SWITCH_ON_OP)
            {
                self.switch_operation(id);
                return;
            }
            match label {
                job_tree::MOVE_UP | job_tree::MOVE_DOWN => {
                    if self.ws.selection != *node {
                        self.select(node.clone());
                    }
                    self.step_operation(label == job_tree::MOVE_DOWN);
                    return;
                }
                crate::view3d::SHOW_ONLY_OP => {
                    self.view.set_focus(Some(OperationFocus { op: id.clone() }));
                    return;
                }
                crate::view3d::SHOW_ALL_OPS => {
                    self.view.set_focus(None);
                    return;
                }
                crate::op_copy::DUPLICATE => {
                    self.duplicate_op(id);
                    return;
                }
                crate::op_copy::COPY_TO_SETUP => {
                    self.select(node.clone());
                    self.ws.copy_op = Some(id.clone());
                    return;
                }
                crate::inlay::MAKE_PLUG => {
                    self.ws.forms.remove(crate::editors::inlay_form::KEY);
                    self.select(Selection::NewInlay(id.clone()));
                    return;
                }
                _ => {}
            }
        }
        // The node first, as a click on its row selects it: a setup's group or program makes
        // that setup the active one, which new operations, Calculate setup and export follow.
        if self.ws.selection != *node {
            self.select(node.clone());
        }
        match label {
            "Add tool" => {
                self.ws.forms.remove("new-tool");
                self.select(Selection::NewTool);
            }
            crate::editors::lasers::ADD_LASER => self.open_new_laser(),
            "Add setup" => {
                self.ws.forms.remove("new-setup");
                self.select(Selection::NewSetup);
            }
            "Import part…" => self.import_dialog(),
            l if l == crate::replace_file::REPLACE_FILE => {
                if let Selection::Part(id) = node {
                    self.replace_file_dialog(id);
                }
            }
            "Calculate all" => {
                let setups = self.setups.clone();
                self.calculate(setups);
            }
            "Calculate setup" => {
                if let Selection::Program(s) = node {
                    self.calculate(vec![s.clone()]);
                }
            }
            "Export G-code…" => self.export_dialog(),
            crate::view3d::SIMULATE => self.start_playback(),
            crate::editors::SHOW_GCODE => self.show_tab(crate::BottomTab::Gcode),
            crate::editors::SHOW_REPORT => self.show_tab(crate::BottomTab::Verify),
            l if l == crate::tool_library::OPEN => self.open_library_window(),
            l => {
                if let Some((kind, _)) = crate::ribbon::OP_KINDS.iter().find(|(_, b)| *b == l) {
                    self.ws.forms.remove("new-op");
                    self.select(Selection::NewOp((*kind).to_owned()));
                }
            }
        }
    }
}
