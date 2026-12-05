//! *Lay flat* (M2e.6, M2g.7): the mode the Arrange group's button starts (`crate::arrange`), in
//! which a click on a facet of the selected part's convex hull turns that facet down, its
//! outward normal to −Z of the selected setup's workpiece frame: one `part.transform` with the
//! step `lay_flat` (the engine turns the part about its centre by the shortest way, exactly when
//! the facet is along an axis), one undo step. The mode then ends.
//!
//! The facets offered are those the part rests on stably: near-coplanar hull triangles merged,
//! and of those the ones its centre of mass projects inside with a margin, largest first
//! (`crate::view3d::face`, which works them out with `pathcraft_mesh::hull`, picks the one under
//! the pointer and works out its normal in the scene's frame). A box offers its six faces, a
//! cylinder its ends, an L also the hull's facet across its notch; a side the part would roll or
//! tip off is not offered.
//!
//! While it is on, a banner over the 3D view's canvas names the part and what a click does,
//! with *Cancel*, and says when the part offers no facet and why (a flat part has no hull), and
//! when its centre of mass is only estimated from its surface (an open mesh). The
//! offered facets facing the eye are lit lightly, the one under the pointer strongly, with a
//! label at the pointer; the pointer is a crosshair over the canvas and a hand over an offered
//! facet. A click on another part, beside the parts, on a side of the part that is not offered
//! or while *Part* is unticked runs nothing and says why in the banner; so does a facet that
//! lies down already, and a click while the 3D view is being loaded again (its facets would be
//! the part's old ones). A drag still orbits and pans.
//!
//! Escape (while no text field has the focus, before any shortcut) and *Cancel* end the mode
//! and change nothing. So does leaving the part: another node selected, the job closed, the
//! part removed, or it can no longer be laid flat (`Shell::arrange_why_not`).
//!
//! Rule 7: the face's normal is a direction in the frame the view shows, the selected setup's
//! workpiece frame (the job frame for a job without a setup), and the step names that frame; a
//! click is refused while the view shows another.
//!
//! The mode's state is its own (this module); its sibling mode of the 3D view, *Move / turn*
//! (M2e.7, `crate::move_turn`), keeps to its own module the same way, and the two are never on
//! together.

use crate::Shell;
use crate::arrange::LAY_FLAT;
use crate::theme;
use crate::theme::ActionButton;
use crate::view3d::ViewState;
use crate::view3d::face::FacePick;
use crate::view3d::scene::Frame;
use crate::workspace::Selection;
use serde_json::json;

/// The gesture: a click on an offered facet of the part while the mode is on
/// (`crate::actions`). The UI tests click by this name.
pub const CLICK_FACE: &str = "Click a face to lay it flat";
/// The banner's button, as the accessibility tree names it; it shows "Cancel".
pub const CANCEL: &str = "Cancel lay flat";

/// The banner's tooltip: what the pointer and the keys do.
pub const KEYS: &str = "Click a lit facet of the part to turn it down onto the table: the lit \
                        facets are those the part rests on without tipping over, and the one \
                        under the pointer lights up more. Drag to orbit, as always. Escape or \
                        Cancel ends the mode and changes nothing.";

/// A part being laid flat.
#[derive(Debug, Clone, PartialEq)]
pub struct LayFlatMode {
    /// The part whose faces are clicked.
    pub part: String,
    /// Why the last click ran nothing, for the banner.
    pub note: Option<String>,
}

impl LayFlatMode {
    /// The banner's headline.
    pub fn headline(&self) -> String {
        format!("Lay flat: click a face of {} to turn it down", self.part)
    }
}

impl Shell {
    /// The mode, while a part is laid flat.
    pub fn lay_flat_mode(&self) -> Option<&LayFlatMode> {
        self.lay_flat.as_ref()
    }

    /// *Lay flat*: starts the mode on the selected part when it can be laid flat. Nothing is
    /// sent.
    pub(crate) fn start_lay_flat(&mut self) {
        let Ok(t) = self.arrange_why_not(LAY_FLAT) else {
            return;
        };
        self.lay_flat = Some(LayFlatMode {
            part: t.part,
            note: None,
        });
        self.repaint = true;
    }

    /// Ends the mode; nothing is sent.
    pub(crate) fn end_lay_flat(&mut self) {
        if self.lay_flat.take().is_some() {
            self.view.set_laying(None);
            self.repaint = true;
        }
    }

    /// Before the 3D view is drawn: the mode ends when its part is no longer the selected one
    /// that can be laid flat; otherwise the view picks its faces.
    pub(crate) fn sync_lay_flat(&mut self) {
        let Some(m) = &self.lay_flat else {
            self.view.set_laying(None);
            return;
        };
        let selected = matches!(&self.ws.selection, Selection::Part(id) if *id == m.part);
        let part = m.part.clone();
        // The part and its frame as the Arrange group sees them (not *Lay flat*'s own button,
        // which is disabled while the mode is on).
        let target = self.arrange_target();
        let can = selected
            && target.as_ref().is_ok_and(|t| t.part == part && !t.drawing)
            && self
                .view
                .pick_scene()
                .is_none_or(|s| s.solid_mesh(&part).is_some());
        if can {
            self.view.set_laying(Some(part));
        } else {
            self.end_lay_flat();
        }
    }

    /// The keys of the mode, before any shortcut: Escape ends it.
    pub(crate) fn lay_flat_keys(&mut self, ctx: &egui::Context) {
        if self.lay_flat.is_none() || ctx.text_edit_focused() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.end_lay_flat();
        }
    }

    /// A click in the 3D view while the mode is on: a face of the part is turned down; anything
    /// else runs nothing and says why.
    pub(crate) fn lay_flat_clicks(&mut self) {
        let Some(pick) = self.view.take_face_click() else {
            return;
        };
        if self.lay_flat.is_none() {
            return;
        }
        let note = match pick {
            FacePick::Face(f) => match self.lay_face(f.normal) {
                Ok(()) => return,
                Err(why) => why,
            },
            FacePick::NotOffered => {
                "The part would tip off that side: click a lit facet".to_owned()
            }
            FacePick::OtherPart(other) => {
                format!("That is part {other}; click a face of the part being laid flat")
            }
            FacePick::Nothing => "Nothing there: click a face of the part".to_owned(),
            FacePick::Hidden if self.view.parts_hidden().contains(&m_part(&self.lay_flat)) => {
                "The part is hidden: show it with the eye on its row in the job tree to click a \
                 face"
                    .to_owned()
            }
            FacePick::Hidden => {
                "The parts are hidden: tick Part above the 3D view to click a face".to_owned()
            }
        };
        if let Some(m) = &mut self.lay_flat {
            m.note = Some(note);
        }
        self.repaint = true;
    }

    /// Turns the face of outward normal `normal` (in the frame the 3D view shows) down: one
    /// `part.transform`, and the mode ends; or why it was not sent.
    fn lay_face(&mut self, normal: [f64; 3]) -> Result<(), String> {
        let m = self.lay_flat.as_ref().ok_or("Not laying flat")?;
        let t = self.arrange_target()?;
        if t.part != m.part {
            return Err("Select the part again".to_owned());
        }
        if self.busy() || self.view_stale {
            return Err("The 3D view is being updated: click the face again".to_owned());
        }
        // The normal is in the frame the view shows; the step must name the same one.
        let shown = match self.view.state() {
            ViewState::Ready(l) => match l.frame {
                Frame::Workpiece => Some(l.setup.clone()),
                Frame::Job => None,
            },
            _ => return Err("The 3D view shows no part".to_owned()),
        };
        if shown != t.setup || self.view_setup != self.setup {
            return Err("The 3D view is being updated: click the face again".to_owned());
        }
        if normal == [0.0, 0.0, -1.0] {
            return Err("That facet lies down already; no command was sent".to_owned());
        }
        self.transform_part(&t, json!({ "lay_flat": { "face": normal } }));
        self.end_lay_flat();
        Ok(())
    }

    /// The banner over the top of the 3D view's canvas while the mode is on: the part, what a
    /// click does, why the last click ran nothing, and *Cancel*.
    pub(crate) fn lay_flat_banner_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(m), Some(canvas)) = (&self.lay_flat, self.view.canvas()) else {
            return;
        };
        let headline = m.headline();
        let note = m.note.clone();
        let problem = self.view.laying_problem();
        let estimate = self.view.laying_estimate();
        // Along the top, between the corner triad and the selection filter's button, as the
        // geometry selection's banner (M2d.1).
        let inner = canvas.shrink(theme::space::M);
        let triad = crate::view3d::triad_rect(canvas);
        let filter = crate::view3d::filter_rect(canvas);
        let left = inner.left().max(triad.right() + theme::space::M);
        let right = inner.right().min(filter.left() - theme::space::M);
        let room = (right - left).max(0.0);
        let width = room.min(560.0);
        let x = left + (room - width) / 2.0;
        let builder = egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(
                egui::pos2(x, inner.top()),
                egui::pos2(x + width, inner.bottom()),
            ))
            .layout(egui::Layout::top_down(egui::Align::Min));
        let mut cancel = false;
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(canvas.intersect(ui.clip_rect()));
            let frame = theme::group_frame()
                .fill(theme::color::RIBBON)
                .stroke(egui::Stroke::new(1.0, theme::color::ACCENT_STROKE));
            frame.show(ui, |ui| {
                ui.set_width((ui.max_rect().width() - 2.0 * theme::space::L).max(0.0));
                ui.horizontal(|ui| {
                    theme::icon(
                        ui,
                        crate::icons::Icon::LayFlat,
                        theme::size::ICON,
                        theme::color::ACCENT_HIGHLIGHT,
                    );
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&headline)
                                    .color(theme::color::HEADING)
                                    .size(theme::size::BODY),
                            )
                            .wrap()
                            .sense(egui::Sense::hover()),
                        )
                        .on_hover_text(KEYS);
                        theme::hint(ui, "Escape or Cancel changes nothing");
                        if let Some(e) = &estimate {
                            theme::status(ui, theme::Severity::Info, e.as_str())
                                .on_hover_text(e.as_str());
                        }
                        if let Some(p) = &problem {
                            theme::status(ui, theme::Severity::Warning, p.as_str())
                                .on_hover_text(p.as_str());
                        }
                        if let Some(n) = &note {
                            theme::status(ui, theme::Severity::Warning, n.as_str())
                                .on_hover_text(n.as_str());
                        }
                    });
                });
                let c = ui
                    .add(ActionButton::new("Cancel").named(CANCEL))
                    .on_hover_text("Ends laying flat; the part stays as it is (Escape)");
                cancel = c.clicked();
            });
        });
        if cancel {
            self.end_lay_flat();
        }
    }
}

/// The part being laid flat, or none.
fn m_part(m: &Option<LayFlatMode>) -> String {
    m.as_ref().map(|m| m.part.clone()).unwrap_or_default()
}
