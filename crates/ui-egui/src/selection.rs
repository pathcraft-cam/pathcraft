//! What the 3D view's selection does in the shell (architecture §9.1, M2b.6).
//!
//! Hovering and picking are the view's own state (`view3d::ViewSelection`), never a command.
//! A click shows what it picked: a part or a contour selects its part in the inspector (a
//! contour keeps an operation that is being edited, so its contours can be used), a toolpath
//! segment selects its operation and makes its G-code line the G-code tab's current line, and
//! the job tree selects their nodes and marks what was picked under them (M2b.17). A plain
//! click that picks nothing (empty canvas; a drag orbits or pans and picks nothing) selects
//! nothing, and the inspector shows the job's overview (M2c.11). The one action is
//! [`USE_PICKED_CONTOURS`] in the inspector: it sends `op.update` with the operation's
//! `geometry.part` and `geometry.select: { curves }`, one undo step, like any edit.

use crate::BottomTab;
use crate::Selection;
use crate::Shell;
use crate::form::merge_diff;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use crate::view3d::pick::Picked;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The inspector's button that makes the picked contours the operation's geometry selection.
pub const USE_PICKED_CONTOURS: &str = "Use picked contours";
/// The inspector's button that empties the 3D view's selection; it runs nothing.
pub const CLEAR_PICKS: &str = "Clear picks";

/// Curve indices as the inspector and the left panel list them, numbered from 1 (M2b.15):
/// `[0, 3, 4]` is `1, 4, 5`. The values written stay the format's, from 0.
pub fn curve_list(curves: &[usize]) -> String {
    crate::labels::contour_list(curves)
}

/// The JSON Merge Patch that makes `op` cut the curves `curves` of drawing `part`; `None`
/// when it already does.
pub fn contour_changes(op: &Value, part: &str, curves: &[usize]) -> Option<Value> {
    let mut new = op.clone();
    if !new["geometry"].is_object() {
        new["geometry"] = json!({});
    }
    new["geometry"]["part"] = json!(part);
    new["geometry"]["select"] = json!({ "curves": curves });
    merge_diff(op, &new)
}

impl Shell {
    /// Shows the view's last click in the inspector, the job tree and the G-code tab.
    pub(crate) fn view_clicks(&mut self) {
        let Some(click) = self.view.take_click() else {
            return;
        };
        let has_part = |s: &Shell, id: &str| {
            s.ws.job
                .as_ref()
                .is_some_and(|j| j.position("parts", id).is_some())
        };
        match click.picked {
            // Empty space (M2c.11): nothing selected, the job's overview in the inspector. A
            // Ctrl- or Shift-click there keeps what is selected, as it keeps the picks.
            None => {
                if !click.toggle {
                    self.select_nothing();
                }
            }
            Some(Picked::Part { id }) => {
                if has_part(self, &id) {
                    self.select(Selection::Part(id));
                }
            }
            Some(Picked::Contour { part, .. }) => {
                // An operation being edited stays, so the contours can be used for it.
                if !matches!(self.ws.selection, Selection::Op(_)) && has_part(self, &part) {
                    self.select(Selection::Part(part));
                }
            }
            Some(Picked::Segment(s)) => {
                if let Some(op) = &s.op
                    && self.ws.job.as_ref().and_then(|j| j.find_op(op)).is_some()
                {
                    self.select(Selection::Op(op.clone()));
                }
                let files = self
                    .setup
                    .clone()
                    .map_or(0, |setup| self.program_files(&setup).len());
                if let Some((file, line)) = s.line
                    && file < files
                {
                    self.set_gcode_line(file, line);
                    self.bottom = BottomTab::Gcode;
                }
            }
        }
        // The panels drawn before the view show the new selection.
        self.repaint = true;
    }

    /// Makes the picked contours operation `id`'s geometry selection: one `op.update`.
    pub fn use_picked_contours(&mut self, id: &str) {
        let Some((part, curves)) = self.view.selection().contours.clone() else {
            return;
        };
        let Some(op) = self.ws.job.as_ref().and_then(|j| {
            let (s, o) = j.find_op(id)?;
            j.ops(s).get(o).cloned()
        }) else {
            return;
        };
        self.begin(Scope::Edit(format!("op:{id}")));
        match contour_changes(&op, &part, &curves) {
            Some(changes) => {
                self.edit("op.update", json!({ "id": id, "changes": changes }));
            }
            None => {
                self.msgs.push(
                    Severity::Info,
                    code::NOTHING_CHANGED,
                    format!(
                        "Operation {id} already cuts {} of {part}; no command was sent",
                        crate::labels::contours(&curves).to_lowercase()
                    ),
                    None,
                    None,
                );
            }
        }
    }

    /// The inspector's group for the 3D view's selection, above the editor: what is picked,
    /// Use picked contours (for the operation being edited) and Clear picks.
    pub(crate) fn picks_ui(&mut self, ui: &mut Ui) {
        let sel = self.view.selection().clone();
        if sel.is_empty() {
            return;
        }
        let op = match &self.ws.selection {
            Selection::Op(id) => Some(id.clone()),
            _ => None,
        };
        let mut use_for = None;
        let mut clear = false;
        theme::group_with(ui, Some(Icon::ViewIso), "Picked in the 3D view", |ui| {
            if let Some(id) = &sel.part {
                theme::label(ui, format!("Part {id}"));
            }
            if let Some((part, curves)) = &sel.contours {
                theme::label(ui, format!("{} of {part}", crate::labels::contours(curves)));
                match &op {
                    Some(id) => {
                        let tip = format!(
                            "Runs op.update: operation {id} cuts {} of {part} (geometry.part and geometry.select, counted from 0 in the job)",
                            crate::labels::contours(curves).to_lowercase()
                        );
                        if ui
                            .add(ActionButton::new(USE_PICKED_CONTOURS).icon(Icon::Verified))
                            .on_hover_text(tip)
                            .clicked()
                        {
                            use_for = Some(id.clone());
                        }
                    }
                    None => {
                        theme::hint(
                            ui,
                            "Select an operation in the job tree to use these contours as its geometry selection.",
                        );
                    }
                }
            }
            if let Some(s) = &sel.segment {
                theme::label(ui, Picked::Segment(s.clone()).describe());
            }
            theme::hint(
                ui,
                "Click to pick; Ctrl- or Shift-click adds or removes a contour; click empty space to clear.",
            );
            if ui
                .add(ActionButton::new(CLEAR_PICKS).icon(Icon::Remove))
                .on_hover_text("Empty the 3D view's selection (runs no command)")
                .clicked()
            {
                clear = true;
            }
        });
        if let Some(id) = use_for {
            self.use_picked_contours(&id);
        }
        if clear {
            self.view.clear_selection();
        }
    }

    /// What the job tree marks under a part's row: its picked contours.
    pub(crate) fn picked_note_for_part(&self, id: &str) -> Option<String> {
        let (part, curves) = self.view.selection().contours.as_ref()?;
        (part == id).then(|| format!("Picked in the 3D view: {}", crate::labels::contours(curves)))
    }

    /// What the job tree marks under an operation's row: its picked segment.
    pub(crate) fn picked_note_for_op(&self, id: &str) -> Option<String> {
        let s = self.view.selection().segment.as_ref()?;
        if s.op.as_deref() != Some(id) {
            return None;
        }
        Some(match s.line {
            Some((_, line)) => format!("Picked segment {} · G-code line {line}", s.index),
            None => format!("Picked segment {}", s.index),
        })
    }
}
