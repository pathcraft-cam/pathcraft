//! Editing the library in its window (M2i.5): the window's state, the form of each library
//! tool, and the actions over them. How it is drawn is `editors::library_ui`'s.
//!
//! A library is addressed by its name ([`LibraryView::key`], the string a job's `library`
//! names): [`Shell::libraries`] lists them and [`Shell::store_library_tools`] stores one's
//! tools, the two places that know how many libraries there are (one, [`MY_TOOLS`]).
//!
//! **Editing.** Every value of a library tool is a field of its form
//! (`editors::library_tool_fields_in`: a job tool's fields, an optional T number, the folder,
//! the notes, and the feed presets, which the window draws as a table). *Apply library tool*
//! builds the tool from the form and checks the whole library with it in place
//! (`tools.check`); a problem is marked beside its field and listed in the Messages tab, and
//! nothing is stored. A library that passes is stored as every change of it is. *Reset
//! library tool* puts the form back and runs nothing.
//!
//! **Unapplied edits are never lost unseen** (golden rule 2). A form with edits stays with its
//! tool while another tool is shown and while the window is closed: its row carries a mark,
//! and closing the window with such forms says so in the Messages tab. Closing PathCraft with
//! unapplied library edits asks first ([`Shell::library_leave_ui`]): *Apply library edits*
//! applies each (and stays open if one is refused), *Don't apply* drops them, *Keep
//! PathCraft open* goes back. A tool that changes in the library under an edited form (an
//! import that takes the file's tool) drops that form's edits with a notice naming the tool.
//!
//! **The other actions.** *Add library tool* offers the cutter kinds; a kind starts a new tool
//! of it, in the folder selected, that is in no library until its first *Apply*. *Duplicate*
//! stores a copy under a free id (`flat6-2`) and shows it. *Delete* asks first, naming the
//! tool and its library, since the library is outside the job's undo.

use super::Origin;
use super::free_id;
use super::window::LibraryView;
use super::window::Node;
use super::window::Sort;
use crate::Shell;
use crate::form::Field;
use crate::form::Form;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;

/// The name of the user's library while there is one.
pub const MY_TOOLS: &str = "My tools";

/// The id the window shows the new, not yet stored tool under; no tool id (ids have no `+`).
pub const NEW_TOOL: &str = "+new";

/// The buttons of the tool shown.
pub const APPLY: &str = "Apply library tool";
pub const RESET_EDIT: &str = "Reset library tool";
pub const DUPLICATE: &str = "Duplicate library tool";
pub const DELETE: &str = "Delete library tool";
/// The delete prompt's answers.
pub const CONFIRM_DELETE: &str = "Delete the library tool";
pub const CANCEL_DELETE: &str = "Keep the library tool";
/// *Add library tool* shows the kinds; a kind's button starts with [`NEW_KIND`].
pub const ADD: &str = "Add library tool";
pub const NEW_KIND: &str = "New library tool: ";
/// The window's search field.
pub const SEARCH: &str = "Search the tool library";
/// How a sort button's label starts: "Sort by Name".
pub const SORT_BY: &str = "Sort by ";
/// How a tree row's label starts: "Show My tools, Flat end mills (4)".
pub const SHOW_NODE: &str = "Show ";
/// The answers of the prompt before PathCraft closes with unapplied library edits.
pub const APPLY_EDITS: &str = "Apply library edits";
pub const DROP_EDITS: &str = "Don't apply";
pub const STAY_OPEN: &str = "Keep PathCraft open";

/// The label of the button that starts a new tool of `kind`.
pub fn new_kind_label(kind: &str) -> String {
    format!("{NEW_KIND}{}", super::window::kind_words(kind))
}

/// The tool library window's state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WindowState {
    /// The node of the tree whose tools the list shows.
    pub node: Node,
    pub search: String,
    pub sort: Sort,
    /// The tool shown beside the list: its id, or [`NEW_TOOL`].
    pub shown: Option<String>,
    /// *Add library tool* shows the kinds.
    pub adding: bool,
}

/// The key of the form of tool `id` of `library`.
pub(crate) fn form_key(library: &str, id: &str) -> String {
    format!("{library}\n{id}")
}

/// A new library tool of `kind`, as its form starts: every dimension to be typed in, not
/// centre cutting until the user says so, in `group` when the tree's folder is selected.
fn template(kind: &str, group: Option<&str>) -> Value {
    let mut t = json!({
        "tool": { "cutter": { "kind": kind }, "center_cutting": false }
    });
    if let Some(g) = group {
        t["group"] = json!(g);
    }
    t
}

/// The pointer of a `tools.check` problem inside tool `i` of the library, if it is in it.
fn inside_tool<'a>(location: Option<&'a Location>, i: usize) -> Option<&'a str> {
    let Some(Location::Param { pointer }) = location else {
        return None;
    };
    let rest = pointer.strip_prefix(&format!("/library/tools/{i}"))?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

impl Shell {
    /// The libraries, in the order the window's tree shows them.
    pub fn libraries(&self) -> Vec<LibraryView> {
        vec![LibraryView {
            key: MY_TOOLS.to_owned(),
            name: MY_TOOLS.to_owned(),
            tools: self.library.tools.clone(),
        }]
    }

    /// Checks `tools` as the library `library` (`tools.check`) and stores them; the library
    /// shown changes only when it is stored. `done` is what the Messages tab then says.
    pub(crate) fn store_library_tools(
        &mut self,
        library: &str,
        tools: Vec<Value>,
        done: String,
    ) -> bool {
        if library != MY_TOOLS {
            self.msgs.push(
                Severity::Error,
                code::LIBRARY_NOT_SAVED,
                format!("there is no tool library named {library}"),
                None,
                None,
            );
            return false;
        }
        self.store_library(tools, done)
    }

    /// The tool library window's state, while it is open.
    pub fn library_window(&self) -> Option<&WindowState> {
        self.library.window.as_ref()
    }

    /// The fields of a library tool's form: those the form draws, and the feed presets' list,
    /// which the window draws as a table.
    pub(crate) fn library_fields(&self) -> (Vec<Field>, Field) {
        crate::editors::library_tool_fields_in(self.units())
    }

    /// The fields a library tool's form loads and builds: the drawn ones and the presets.
    pub(crate) fn library_fields_all(&self) -> Vec<Field> {
        let (mut all, presets) = self.library_fields();
        all.push(presets);
        all
    }

    /// The tool `id` of `library` as its form loads it: the library's, or the new tool's
    /// start for [`NEW_TOOL`].
    pub(crate) fn library_source(&self, library: &str, id: &str) -> Option<Value> {
        if id == NEW_TOOL {
            return self.library.draft.clone();
        }
        self.libraries()
            .into_iter()
            .find(|l| l.key == library)?
            .tools
            .into_iter()
            .find(|t| t["id"] == id)
    }

    /// The form of tool `id` of `library`: the one kept, or a new one loaded from the tool. A
    /// tool that changed in the library under a form with edits takes the form with it, with
    /// a notice (module docs).
    pub(crate) fn library_form(&mut self, library: &str, id: &str) -> Option<&mut Form> {
        let source = self.library_source(library, id)?;
        let all = self.library_fields_all();
        let units = self.units();
        let key = form_key(library, id);
        let stale = self
            .library
            .forms
            .get(&key)
            .is_some_and(|f| f.source != source || (f.units != units && !f.changed()));
        if stale {
            let lost = self.library.forms.remove(&key).is_some_and(|f| f.changed());
            if lost {
                self.notice(format!(
                    "the edits of library tool {id} that were not applied were dropped: the \
                     tool changed in the library {library}"
                ));
            }
        }
        Some(
            self.library
                .forms
                .entry(key)
                .or_insert_with(|| Form::load_in(&all, &source, units)),
        )
    }

    /// The tools with edits that are not applied, as (library, id), the new tool as
    /// [`NEW_TOOL`]; a form whose tool is gone counts no more.
    pub fn library_unapplied(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (key, form) in &self.library.forms {
            let Some((library, id)) = key.split_once('\n') else {
                continue;
            };
            let there = self.library_source(library, id).is_some();
            if there && (form.changed() || id == NEW_TOOL) {
                out.push((library.to_owned(), id.to_owned()));
            }
        }
        out
    }

    /// Whether tool `id` of `library` has edits that are not applied.
    pub fn library_edited(&self, library: &str, id: &str) -> bool {
        self.library
            .forms
            .get(&form_key(library, id))
            .is_some_and(|f| f.changed() || id == NEW_TOOL)
    }

    /// Shows tool `id` beside the window's list.
    pub(crate) fn show_library_tool(&mut self, id: &str) {
        if let Some(w) = self.library.window.as_mut() {
            w.shown = Some(id.to_owned());
        }
        self.repaint = true;
    }

    /// *Apply library tool*: the form of tool `id` of `library` built, checked with the whole
    /// library (`tools.check`) and stored. Returns whether it was stored.
    pub(crate) fn apply_library_tool(&mut self, library: &str, id: &str) -> bool {
        let all = self.library_fields_all();
        let Some(old) = self.library_source(library, id) else {
            return false;
        };
        let Some(form) = self.library_form(library, id) else {
            return false;
        };
        let Some(mut entry) = form.build(&all) else {
            let n = form.errors.len();
            self.msgs.push(
                Severity::Error,
                pathcraft_engine::code::INVALID_VALUE,
                format!(
                    "The library tool was not applied: {n} of its fields {} not read (see the \
                     marked fields)",
                    if n == 1 { "does" } else { "do" }
                ),
                None,
                None,
            );
            return false;
        };
        // A demo tool or preset whose values the user changed is the user's; its T number,
        // which only says how a job calls it, is no such value.
        let physical = |t: &Value| {
            let mut tool = t["tool"].clone();
            if let Some(m) = tool.as_object_mut() {
                m.remove("number");
            }
            tool
        };
        if physical(&old) != physical(&entry)
            && let Some(m) = entry.as_object_mut()
        {
            m.remove("demo");
        }
        entry = super::presets_changed_lose_demo(&old, &entry);
        if entry["presets"].as_array().is_some_and(Vec::is_empty)
            && let Some(m) = entry.as_object_mut()
        {
            m.remove("presets");
        }
        let Some(view) = self.libraries().into_iter().find(|l| l.key == library) else {
            return false;
        };
        let mut tools = view.tools;
        let at = match tools.iter().position(|t| id != NEW_TOOL && t["id"] == id) {
            Some(i) => {
                if let Some(slot) = tools.get_mut(i) {
                    *slot = entry.clone();
                }
                i
            }
            None => {
                tools.push(entry.clone());
                tools.len().saturating_sub(1)
            }
        };
        // Checked first, so that each problem stands beside its field; the store checks again.
        let file = self.library.file(&tools);
        if let Err(e) = self.call("tools.check", json!({ "library": file })) {
            let key = form_key(library, id);
            if let Some(form) = self.library.forms.get_mut(&key) {
                for d in &e.diagnostics {
                    if let Some(rel) = inside_tool(d.location.as_ref(), at) {
                        form.mark(&all, rel, &d.message);
                    }
                }
            }
            self.msgs.error(&e, "tools.check");
            return false;
        }
        let new_id = entry["id"].as_str().unwrap_or_default().to_owned();
        let done = if id == NEW_TOOL {
            format!("tool {new_id} added to the tool library {library}")
        } else if new_id == id {
            format!("library tool {id} applied")
        } else {
            format!("library tool {id} applied as {new_id}")
        };
        if !self.store_library_tools(library, tools, done) {
            return false;
        }
        self.library.forms.remove(&form_key(library, id));
        if id == NEW_TOOL {
            self.library.draft = None;
        }
        self.show_library_tool(&new_id);
        true
    }

    /// *Reset library tool*: the form back to the tool as the library holds it; a new tool is
    /// dropped. It runs nothing.
    pub(crate) fn reset_library_tool(&mut self, library: &str, id: &str) {
        self.library.forms.remove(&form_key(library, id));
        if id == NEW_TOOL {
            self.library.draft = None;
            if let Some(w) = self.library.window.as_mut() {
                w.shown = None;
            }
        }
        self.repaint = true;
    }

    /// A kind's button under *Add library tool*: a new tool of `kind` in the library and
    /// folder selected, shown and in no library until it is applied.
    pub(crate) fn new_library_tool(&mut self, kind: &str) {
        let Some(w) = self.library.window.as_mut() else {
            return;
        };
        let library = w.node.library.clone();
        // In the folder selected, when it is one of this kind.
        let group = w
            .node
            .group
            .clone()
            .filter(|_| w.node.kind.as_deref() == Some(kind));
        w.adding = false;
        w.shown = Some(NEW_TOOL.to_owned());
        self.library.draft = Some(template(kind, group.as_deref()));
        self.library.forms.remove(&form_key(&library, NEW_TOOL));
        self.repaint = true;
    }

    /// *Duplicate library tool*: tool `id` of `library` as the library holds it, stored again
    /// under a free id and shown. The copy is the user's: no demo mark of its own.
    pub(crate) fn duplicate_library_tool(&mut self, library: &str, id: &str) {
        let Some(view) = self.libraries().into_iter().find(|l| l.key == library) else {
            return;
        };
        let Some(mut copy) = view.tools.iter().find(|t| t["id"] == id).cloned() else {
            return;
        };
        let taken: BTreeSet<String> = view
            .tools
            .iter()
            .filter_map(|t| t["id"].as_str().map(str::to_owned))
            .collect();
        // The id is taken, so the first free one is `<id>-2` or later.
        let new_id = free_id(id, &taken);
        copy["id"] = json!(new_id);
        let mut tools = view.tools;
        tools.push(copy);
        let done = format!("library tool {id} duplicated as {new_id}");
        if self.store_library_tools(library, tools, done) {
            self.show_library_tool(&new_id);
        }
    }

    /// *Delete library tool*: asks first.
    pub(crate) fn ask_delete_library_tool(&mut self, library: &str, id: &str) {
        self.library.delete = Some((library.to_owned(), id.to_owned()));
        self.repaint = true;
    }

    /// The tool waiting on the delete prompt, as (library, id).
    pub fn library_delete_prompt(&self) -> Option<(&str, &str)> {
        self.library
            .delete
            .as_ref()
            .map(|(l, i)| (l.as_str(), i.as_str()))
    }

    /// The delete prompt's answer: *Delete the library tool* stores the library without it,
    /// *Keep the library tool* (or Escape) does nothing.
    pub(crate) fn answer_delete(&mut self, delete: bool) {
        let Some((library, id)) = self.library.delete.take() else {
            return;
        };
        self.repaint = true;
        if !delete {
            return;
        }
        let Some(view) = self.libraries().into_iter().find(|l| l.key == library) else {
            return;
        };
        let tools: Vec<Value> = view.tools.into_iter().filter(|t| t["id"] != id).collect();
        let done = format!("tool {id} deleted from the tool library {library}");
        if self.store_library_tools(&library, tools, done) {
            self.library.forms.remove(&form_key(&library, &id));
            if let Some(w) = self.library.window.as_mut()
                && w.shown.as_deref() == Some(id.as_str())
            {
                w.shown = None;
            }
        }
    }

    /// The delete prompt, while a tool waits on it: modal, over the window.
    pub(crate) fn delete_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some((library, id)) = self.library.delete.clone() else {
            return;
        };
        let kept = self.library_kept();
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("library_delete_prompt"))
            .frame(super::prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                theme::heading(ui, format!("Delete {id} from the tool library {library}?"));
                ui.add_space(theme::space::S);
                ui.label(
                    "The tool and its feed presets leave the library. Undo does not bring it \
                     back; jobs keep their own copies.",
                );
                ui.add_space(theme::space::M);
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(
                        kept.is_ok(),
                        ActionButton::new(CONFIRM_DELETE).icon(crate::icons::Icon::Remove),
                    );
                    let r = match kept {
                        Err(why) => r.on_disabled_hover_text(why),
                        Ok(()) => r.on_hover_text("Stores the library without it (tools.check)"),
                    };
                    if r.clicked() {
                        answer = Some(true);
                    }
                    if theme::button(ui, CANCEL_DELETE)
                        .on_hover_text("Deletes nothing (Escape does too)")
                        .clicked()
                    {
                        answer = Some(false);
                    }
                });
            });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        if let Some(a) = answer {
            self.answer_delete(a);
        }
    }

    /// Whether closing PathCraft must ask about library edits first: there are some, and the
    /// prompt has not answered this close. Opens the prompt.
    pub(crate) fn library_asks_before_close(&mut self) -> bool {
        if self.library.left || self.library_unapplied().is_empty() {
            return false;
        }
        self.library.leaving = true;
        self.repaint = true;
        true
    }

    /// A close request was handled: the library prompt's answer, which let it through, holds
    /// for that request only (the job's prompt may still cancel the close).
    pub(crate) fn library_close_asked(&mut self) {
        self.library.left = false;
    }

    /// Whether the prompt before closing with unapplied library edits is open.
    pub fn library_leave_prompt(&self) -> bool {
        self.library.leaving
    }

    /// The prompt's answer. `Some(true)` applies every edit and goes on closing when each was
    /// stored (a refused one stays, shown in the window, and PathCraft stays open);
    /// `Some(false)` drops them and goes on closing; `None` keeps PathCraft open.
    pub(crate) fn answer_library_leave(&mut self, ctx: &egui::Context, apply: Option<bool>) {
        self.library.leaving = false;
        self.repaint = true;
        let Some(apply) = apply else {
            return;
        };
        if apply {
            for (library, id) in self.library_unapplied() {
                if !self.apply_library_tool(&library, &id) {
                    self.open_library_window();
                    self.show_library_tool(&id);
                    return;
                }
            }
        } else {
            self.library.forms.clear();
            self.library.draft = None;
        }
        // The close goes on: the job's own prompt asks next, if it has unsaved edits.
        self.library.left = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The prompt before PathCraft closes with library edits that are not applied (module
    /// docs): modal.
    pub(crate) fn library_leave_ui(&mut self, ctx: &egui::Context) {
        if !self.library.leaving {
            return;
        }
        let edits = self.library_unapplied();
        if edits.is_empty() {
            self.library.leaving = false;
            return;
        }
        let names: Vec<String> = edits
            .iter()
            .take(super::MAX_NAMED)
            .map(|(_, id)| {
                if id == NEW_TOOL {
                    "a new tool".to_owned()
                } else {
                    id.clone()
                }
            })
            .collect();
        let more = edits.len().saturating_sub(names.len());
        let kept = self.library_kept();
        let mut answer = None;
        let mut answered = false;
        let modal = egui::Modal::new(egui::Id::unique("library_leave_prompt"))
            .frame(super::prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, "Apply the edits to your tool library?");
                ui.add_space(theme::space::S);
                ui.label(format!(
                    "Closing PathCraft drops edits of library tools that are not applied: \
                     {}{}.",
                    names.join(", "),
                    if more > 0 {
                        format!(" and {more} more")
                    } else {
                        String::new()
                    }
                ));
                ui.add_space(theme::space::M);
                ui.horizontal_wrapped(|ui| {
                    let r = ui.add_enabled(
                        kept.is_ok(),
                        ActionButton::new(APPLY_EDITS)
                            .icon(crate::icons::Icon::Save)
                            .primary(),
                    );
                    let r = match kept {
                        Err(why) => r.on_disabled_hover_text(why),
                        Ok(()) => r.on_hover_text(
                            "Applies each (tools.check), then closes; a tool that is refused \
                             stays open in the library window",
                        ),
                    };
                    if r.clicked() {
                        answer = Some(true);
                        answered = true;
                    }
                    if theme::button(ui, DROP_EDITS)
                        .on_hover_text("Drops the edits and closes")
                        .clicked()
                    {
                        answer = Some(false);
                        answered = true;
                    }
                    if theme::button(ui, STAY_OPEN)
                        .on_hover_text("Closes nothing (Escape does too)")
                        .clicked()
                    {
                        answered = true;
                    }
                });
            });
        if modal.should_close() {
            answered = true;
        }
        if answered {
            self.answer_library_leave(ctx, answer);
        }
    }

    /// Whether the library shown came from a store it can go back to.
    pub(crate) fn library_origin(&self) -> Origin {
        self.library.origin
    }
}
