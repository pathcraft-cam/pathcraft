//! Keyboard shortcuts (M2b.14, architecture §9.1): each key of
//! [`crate::actions::SHORTCUTS`] runs the code its button runs, so the same commands, and its
//! buttons name it in their tooltips.
//!
//! A key fires only where it cannot mean something else ([`crate::actions::When`]): while a
//! text field has focus, only *Ctrl+N*, *Ctrl+O*, *Ctrl+W*, *Ctrl+S* and *Ctrl+Shift+S* (a
//! field has no use for them) and *Enter* (it applies the editor of the field); *Ctrl+Z* and *Ctrl+Y* are
//! the field's own undo there, and *Alt+Up* and *Alt+Down* (which move the selected
//! operation in its setup's run order, M2c.7) fire only while no text field has focus, where
//! they would move the text cursor. The plain keys (*F*, *1*–*4*, *Space*, and the left and right
//! arrows, which step an open playback back and on) fire only while no widget has keyboard
//! focus, so a focused button keeps *Space* and *Enter*; *Delete* and *H* (which switches the
//! selected operation off or on, M2d.4) also while a row of the job tree has it, whose arrow keys, Home, End and Enter are the tree's (M2b.24). *Ctrl+,* opens
//! the Preferences (M2c.4) while no text field has focus. The view's camera keys (*F*, *1*–*4*)
//! fire only while the pointer is over the 3D view's canvas or the canvas has focus (M2m.15). None fires while the unsaved edits
//! prompt, the "Program out of date" prompt (D61) or the Preferences dialog is open. While an
//! operation's contours are chosen in the 3D view (M2d.1), Up, Down, Escape, and Space and
//! Enter are the selection mode's first (`crate::geometry_mode`).

use crate::Shell;
use crate::actions::SHORTCUTS;
use crate::actions::Shortcut;
use crate::actions::When;
use crate::view3d::camera::StandardView;
use egui::Key;

/// Where the next undo and redo steps are kept for the ribbon's tooltips (in the context's
/// temporary data, written every frame).
fn history_id() -> egui::Id {
    egui::Id::unique("pathcraft_history_next")
}

impl Shell {
    /// The keys pressed this frame, before anything is drawn.
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        self.basics.enter = None;
        ctx.data_mut(|d| d.insert_temp(history_id(), self.history_next()));
        // Nor while Export asks to recalculate (D61, M2b.23).
        // Nor while the Preferences dialog is open (M2c.4), nor one of the tool library's
        // prompts (M2d.7, M2d.8, M2d.9, M2i.5). Its window is not modal (M2i.5): the job behind
        // it keeps its keys.
        let library = &self.library;
        let library_open = library.import.is_some()
            || library.feeds.is_some()
            || library.delete.is_some()
            || library.leaving;
        if self.basics.prompt.is_some()
            || self.export_ui.ask.is_some()
            || self.prefs_open()
            || library_open
        {
            return;
        }
        // While an operation's contours are chosen (M2d.1), its keys come first.
        self.geometry_mode_keys(ctx);
        // While a part is laid flat (M2e.6), Escape ends it.
        self.lay_flat_keys(ctx);
        // While a part is moved and turned (M2e.7), Escape ends it.
        self.move_turn_keys(ctx);
        let typing = ctx.text_edit_focused();
        let focused = ctx.memory(|m| m.focused());
        // The view's camera keys want the view (M2m.15): the pointer over its canvas, or the
        // canvas focused.
        let canvas_focused =
            focused.is_some() && focused == self.view.canvas_response().map(|r| r.id);
        let over_canvas = self
            .view
            .canvas()
            .zip(ctx.input(|i| i.pointer.hover_pos()))
            .is_some_and(|(r, p)| r.contains(p));
        let mut fired: Option<Shortcut> = None;
        for s in SHORTCUTS {
            let allowed = match s.when {
                When::Always => true,
                When::NotTyping => !typing,
                When::Unfocused => focused.is_none(),
                When::UnfocusedOrTree => focused.is_none() || focused == self.ws.tree_focus,
                When::InView => canvas_focused || (focused.is_none() && over_canvas),
                When::InEditorField => {
                    // The field keeps the key: the editor whose field it is applies, when it
                    // is drawn (`Shell::enter_applies`).
                    if typing && ctx.input(|i| i.modifiers.is_none() && i.key_pressed(Key::Enter)) {
                        self.basics.enter = focused;
                    }
                    false
                }
            };
            if allowed && ctx.input_mut(|i| i.consume_shortcut(&s.key)) {
                fired = Some(*s);
                break;
            }
        }
        if let Some(s) = fired {
            // Delete on the focused row: the row that takes its place keeps the focus.
            self.ws.tree_take_focus = focused.is_some() && focused == self.ws.tree_focus;
            self.run_shortcut(&s);
            self.repaint = true;
        }
    }

    /// Runs what the shortcut's button runs, where that button could run it.
    fn run_shortcut(&mut self, s: &Shortcut) {
        let Some(&first) = s.actions.first() else {
            return;
        };
        // While a long command runs, a key whose button would run a command says why it did
        // not (M2e.8); the view's, the panels' and playback's own keys work.
        let local = matches!(
            first,
            crate::view3d::FIT_ALL
                | "Top"
                | "Front"
                | "Right"
                | "Iso"
                | "Back"
                | crate::prefs::PREFERENCES
        ) || first == crate::view3d::playback::FORWARD
            || crate::panels::Pane::of_label(first).is_some()
            || first == crate::job_tree::HIDE_OP
            || (first == "Play" && self.view.playback().is_some());
        if !local && self.refused(first) {
            return;
        }
        let job = self.ws.job.is_some();
        match first {
            "New job" => self.new_job(),
            "Open…" => self.open_dialog(),
            crate::ribbon::CLOSE_JOB => self.close_job(),
            "Save" if job => {
                if self.ws.job.as_ref().is_some_and(|j| j.path.is_some()) {
                    self.save_job();
                } else {
                    self.save_as_dialog();
                }
            }
            "Save as…" if job => self.save_as_dialog(),
            "Undo" => self.undo(),
            crate::prefs::PREFERENCES => self.open_prefs(),
            "Redo" => self.redo(),
            crate::job_tree::REMOVE_OP => self.delete_selected(),
            crate::job_tree::SWITCH_OFF_OP => self.switch_selected_operation(),
            crate::job_tree::HIDE_OP => self.hide_selected(),
            crate::job_tree::MOVE_UP => self.step_operation(false),
            crate::op_copy::DUPLICATE => {
                if let Ok(id) = self.op_copy_source() {
                    self.duplicate_op(&id);
                }
            }
            crate::job_tree::MOVE_DOWN => self.step_operation(true),
            crate::view3d::FIT_ALL => self.view.fit(),
            "Top" => self.standard_view(StandardView::Top),
            "Front" => self.standard_view(StandardView::Front),
            "Right" => self.standard_view(StandardView::Right),
            "Iso" => self.standard_view(StandardView::Iso),
            // A panel's key collapses it, or expands it when it is collapsed (M2b.9).
            label if crate::panels::Pane::of_label(label).is_some() => {
                if let Some((pane, _)) = crate::panels::Pane::of_label(label) {
                    let collapsed = self.is_collapsed(pane);
                    self.set_collapsed(pane, !collapsed);
                }
            }
            "Play" => {
                if let Some(p) = self.view.playback_mut() {
                    p.player.toggle();
                } else if self.simulate_offered() {
                    // Space opens a playback only while the program bar offers Simulate
                    // (M2g.10): no action only on a secondary route.
                    self.start_playback();
                }
            }
            "Back" => {
                if let Some(p) = self.view.playback_mut() {
                    p.player.step_back();
                }
            }
            crate::view3d::playback::FORWARD => {
                if let Some(p) = self.view.playback_mut() {
                    p.player.step_forward();
                }
            }
            _ => {}
        }
    }

    /// One of the 3D view's standard views, fitted, as its button does.
    fn standard_view(&mut self, v: StandardView) {
        if matches!(self.view.state(), crate::view3d::ViewState::Ready(_)) {
            self.view.camera_mut().set_view(v);
            self.view.fit();
        }
    }
}

/// True once, in the frame Enter was pressed in the text field `enter` (the shell's, taken
/// at the start of the frame) when it was drawn inside `rect` of `ui`'s layer: the editor
/// drawn there applies.
pub(crate) fn enter_in(enter: &mut Option<egui::Id>, ui: &egui::Ui, rect: egui::Rect) -> bool {
    let Some(id) = *enter else {
        return false;
    };
    let inside = ui
        .ctx()
        .read_response(id)
        .is_some_and(|r| r.layer_id == ui.layer_id() && rect.contains(r.rect.center()));
    if inside {
        *enter = None;
    }
    inside
}

/// The lines a ribbon button's tooltip adds for the keyboard (M2b.14): the step Undo or Redo
/// would take, and the keys that run it.
pub(crate) fn hover_extra(ui: &mut egui::Ui, label: &str) {
    let next: Option<(Option<String>, Option<String>)> =
        ui.ctx().data(|d| d.get_temp(history_id()));
    let (undo, redo) = next.unwrap_or_default();
    let step = match label {
        "Undo" => undo,
        "Redo" => redo,
        _ => None,
    };
    if let Some(s) = step.filter(|s| !s.trim().is_empty()) {
        ui.label(format!("Next: {s}"));
    }
    if let Some(k) = crate::actions::shortcut_text(ui.ctx(), label) {
        ui.label(egui::RichText::new(format!("Shortcut: {k}")).color(crate::theme::color::LABEL));
    }
}
