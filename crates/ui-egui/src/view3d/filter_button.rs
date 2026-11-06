//! The selection filter's button over the canvas and its popover (M2c.12, [`super::filter`]):
//! a funnel in the canvas's top right corner; a click opens a popover under it with one
//! checkbox per kind, which stays open while they are ticked and closes on a click beside it
//! or Escape. The button is drawn in the accent with a dot, and its accessibility description
//! (its tooltip) says what a click picks, while a kind that could be picked is off.

use super::View3d;
use super::filter::PickKind;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use egui::Ui;

/// The button's accessibility name (and tooltip heading).
pub const FILTER: &str = "Selection filter";

/// The square the filter button takes in the top right corner of `canvas`: what is drawn over
/// the canvas (the selection mode's banner, M2d.1) keeps out of it.
pub fn filter_rect(canvas: egui::Rect) -> egui::Rect {
    // Room for the theme's icon button (its padding and least height) about the icon.
    let side = theme::size::ICON + 2.0 * theme::space::L;
    egui::Rect::from_min_size(
        egui::pos2(
            canvas.right() - theme::space::M - side,
            canvas.top() + theme::space::M,
        ),
        egui::Vec2::splat(side),
    )
}

impl View3d {
    /// The filter button over the canvas `rect`, and its popover while it is open.
    pub(super) fn filter_ui(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let at = filter_rect(rect);
        if !rect.contains_rect(at) {
            return;
        }
        let filtering = self.filter.is_filtering();
        let describe = self.filter.describe();
        let mut button = ActionButton::icon_only(Icon::Filter, FILTER);
        if filtering {
            button = button.primary();
        }
        let r = ui.put(at, button).on_hover_text(describe);
        if filtering {
            // The mark: a dot in the corner, beside the funnel.
            let c = r.rect.right_top() + egui::vec2(-5.0, 5.0);
            ui.painter().circle_filled(c, 2.5, egui::Color32::WHITE);
        }
        let op = self.choosing.as_ref().map(|c| c.op.clone());
        egui::Popup::from_toggle_button_response(&r)
            .align(egui::RectAlign::BOTTOM_END)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.filter_popover(ui, op.as_deref()));
    }

    /// The popover: a checkbox per kind; while an operation's geometry is chosen, the kinds it
    /// cannot use greyed out.
    fn filter_popover(&mut self, ui: &mut Ui, op: Option<&str>) {
        ui.set_max_width(280.0);
        theme::label(ui, "Pick in the 3D view");
        let usable = self.filter.usable();
        for kind in PickKind::ALL {
            let mut on = self.filter.kinds().contains(kind);
            let can = usable.contains(kind);
            let r = ui.add_enabled(can, egui::Checkbox::new(&mut on, kind.label()));
            let shown = on;
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, can, shown, kind.name())
            });
            // One tooltip, so the accessibility description is the one that applies.
            let r = if can {
                r.on_hover_text(format!(
                    "A click and the hover highlight pick {} while this is ticked",
                    kind.words()
                ))
            } else {
                // A disabled widget's tooltip is not its description by itself.
                let why = format!(
                    "{} cannot use {}: while its geometry is chosen, only {} can be picked",
                    op.unwrap_or("The operation"),
                    kind.words(),
                    usable.words()
                );
                let text = why.clone();
                ui.ctx()
                    .accesskit_node_builder(r.id, |node| node.set_description(text));
                r.on_disabled_hover_text(why)
            };
            if r.changed() {
                self.filter.set(kind, on);
            }
        }
        if let Some(op) = op {
            theme::hint(
                ui,
                format!(
                    "While the geometry of {op} is chosen: what it can use. The filter from \
                     before comes back when the choosing ends."
                ),
            );
        }
    }
}
