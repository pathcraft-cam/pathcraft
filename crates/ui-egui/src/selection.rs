//! What the 3D view's selection does in the shell (architecture §9.1, M2b.6).
//!
//! Hovering and picking are the view's own state (`view3d::ViewSelection`), never a command.
//! A click shows what it picked: a part, an instance of a part placed by nesting (named by its
//! id, its box outlined, M5.20) or a contour selects its part in the inspector (a
//! contour keeps an operation that is being edited, whose editor says how its contours are
//! chosen), a toolpath
//! segment selects its operation and makes its G-code line the G-code tab's current line, and
//! the job tree selects their nodes and marks what was picked under them (M2b.17). A plain
//! click that picks nothing (empty canvas; a drag orbits or pans and picks nothing) selects
//! the Job, and the inspector shows the job's own editor (M2c.11, M2f.3). Picks run no command and
//! change no operation: an operation's contours are chosen in the selection mode its editor's
//! *Select geometry* starts (M2d.1, `crate::geometry_mode`), during which a click goes to the
//! mode alone.
//!
//! One selection state (M2g.6): the shell's [`Selection`] is the view's. A part or an operation
//! selected in the job tree, the inspector or the view is the view's selection every frame
//! ([`crate::view3d::View3d::follow_selection`]): the selected part's body is tinted with the
//! accent and outlined by its silhouette, the hovered part's tinted lighter, and the selected
//! operation's toolpath tinted. The inspector's *Picked in the 3D view* lists the picks that
//! are the view's own (contours, a segment, an instance); *Clear picks* empties those and leaves
//! the selected part.

use crate::BottomTab;
use crate::Selection;
use crate::Shell;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use crate::view3d::pick::Picked;
use egui::Ui;

/// The inspector's button that empties the 3D view's selection; it runs nothing.
pub const CLEAR_PICKS: &str = "Clear picks";

/// Curve indices as the inspector and the left panel list them, numbered from 1 (M2b.15):
/// `[0, 3, 4]` is `1, 4, 5`. The values written stay the format's, from 0.
pub fn curve_list(curves: &[usize]) -> String {
    crate::labels::contour_list(curves)
}

impl Shell {
    /// The shell's selection is the view's (M2g.6): set before the view is drawn.
    pub(crate) fn sync_view_selection(&mut self) {
        let (part, op) = match &self.ws.selection {
            Selection::Part(id) => (Some(id.as_str()), None),
            Selection::Op(id) => (None, Some(id.as_str())),
            _ => (None, None),
        };
        self.view.follow_selection(part, op);
    }

    /// Shows the view's last click in the inspector, the job tree and the G-code tab.
    pub(crate) fn view_clicks(&mut self) {
        let Some(click) = self.view.take_click() else {
            return;
        };
        // Choosing an operation's contours (M2d.1): the click is the mode's alone; anything
        // but a contour of its drawing, empty space too, does nothing.
        if self.geometry_mode.is_some() {
            self.geometry_mode_click(click.picked.as_ref());
            self.repaint = true;
            return;
        }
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
            // A face or an edge is picked only in the geometry mode (above); it would select its
            // part.
            Some(Picked::Part { id })
            | Some(Picked::Instance { part: id, .. })
            | Some(Picked::Face { part: id, .. })
            | Some(Picked::Edge { part: id, .. }) => {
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

    /// The inspector's group for the 3D view's selection, above the editor: what is picked,
    /// where an operation's contours are chosen, and Clear picks.
    pub(crate) fn picks_ui(&mut self, ui: &mut Ui) {
        let sel = self.view.selection().clone();
        // The selected part is the inspector's own subject; the group lists the view's picks.
        if sel.contours.is_none() && sel.segment.is_none() && sel.instance.is_none() {
            return;
        }
        let op = matches!(self.ws.selection, Selection::Op(_));
        let mut clear = false;
        // How picking works, and where an operation's contours are chosen, in the title's
        // tooltip (M2d.3).
        let about = format!(
            "Click to pick; Ctrl- or Shift-click adds or removes a contour; click empty space to \
             clear. {}",
            if op {
                "Select geometry in the operation's editor chooses its contours."
            } else {
                "An operation's contours are chosen with Select geometry in its editor."
            }
        );
        theme::group_about(
            ui,
            Some(Icon::ViewIso),
            "Picked in the 3D view",
            Some(&about),
            |ui| {
                if let Some((part, curves)) = &sel.contours {
                    theme::label(ui, format!("{} of {part}", crate::labels::contours(curves)));
                }
                if let Some(s) = &sel.segment {
                    theme::label(ui, Picked::Segment(s.clone()).describe());
                }
                if let Some((part, instance)) = &sel.instance {
                    let p = Picked::Instance {
                        part: part.clone(),
                        instance: instance.clone(),
                    };
                    theme::label(ui, p.describe());
                }
                if ui
                    .add(ActionButton::new(CLEAR_PICKS).icon(Icon::Remove))
                    .on_hover_text("Empty the 3D view's selection (runs no command)")
                    .clicked()
                {
                    clear = true;
                }
            },
        );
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
        // Its file by the name `job.run` gives it, where the scene says.
        Some(match (s.line, &s.file) {
            (Some((_, line)), Some(file)) => {
                format!("Picked segment {} · G-code {file} line {line}", s.index)
            }
            (Some((_, line)), None) => format!("Picked segment {} · G-code line {line}", s.index),
            (None, _) => format!("Picked segment {}", s.index),
        })
    }
}
