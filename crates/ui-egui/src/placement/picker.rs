//! The placement picker (M2c.8, owner's UI review 2, point 9): the part inspector's placement
//! presets as a drawing, in place of nine text buttons, like the origin corner picker of M2b.15
//! ([`crate::corner_picker`]).
//!
//! On the left the stock seen from above, the back at the top, with the part's footprint in
//! each of the 3 × 3 places it can take in X and Y ([`Preset::GRID`]: the four corners, the
//! middles of the four edges and the centre); on the right the stock seen from the front with
//! the part at its three levels in Z ([`Preset::LEVELS`]: top, half height, bottom; a drawing
//! is drawn as a line, being flat). A footprint or level moves the part along its own axes
//! only, as the presets it replaces did ("Front left corner" kept the height, "Top on the stock
//! top" kept X and Y), so each click is still one `job.edit`. A footprint where the part sits
//! now ([`super::sits`]) is filled: each axis is judged on its own, so a part as wide as its
//! stock fills the left, centre and right of a row.
//!
//! Every footprint and level is a button for accessibility (a toggle, set where the part
//! sits), labelled as [`Preset::label`] says, with a tooltip in plain words. The picture is
//! PathCraft's own drawing, made of egui shapes (AGENTS.md rule 8).

use super::Pos;
use super::Preset;
use crate::theme;
use egui::Align2;
use egui::Color32;
use egui::Pos2;
use egui::Rect;
use egui::Sense;
use egui::Stroke;
use egui::Ui;
use egui::Vec2;
use egui::pos2;
use egui::vec2;

/// How the picker is drawn.
pub(crate) struct Look<'a> {
    /// The presets can run (a setup's stock is known and the part's editor holds nothing
    /// unapplied).
    pub enabled: bool,
    /// The part is a drawing: flat, its level a line.
    pub drawing: bool,
    /// Why the presets cannot run, for the tooltips while they cannot.
    pub why: Option<&'a str>,
}

/// The picture's size with the two views side by side, and stacked (the front view under the
/// top view) where the inspector is narrower.
const SIZE: Vec2 = vec2(250.0, 120.0);
const STACKED: Vec2 = vec2(176.0, 238.0);
/// The stock seen from above: its place in the picture and its size.
const TOP_AT: Vec2 = vec2(18.0, 8.0);
const TOP_SIZE: Vec2 = vec2(132.0, 84.0);
/// A footprint in the top view, and its gap to the stock's edges.
const FOOT: Vec2 = vec2(34.0, 20.0);
const INSET: f32 = 5.0;
/// The stock seen from the front: its gap to the top view (beside it, or under it when
/// stacked), and its size.
const SIDE_GAP: f32 = 30.0;
const STACK_GAP: f32 = 34.0;
const SIDE_SIZE: Vec2 = vec2(48.0, 84.0);
/// The part seen from the front: its width and height (a drawing's is a line).
const BAR: Vec2 = vec2(30.0, 14.0);
const LINE: f32 = 3.0;
/// The least height of a level's click area, points.
const HIT: f32 = 18.0;

/// Where `p` (`Min`, `Mid` or `Max`) puts a length `size` in `lo..hi`, inset by `inset`.
fn place(lo: f32, hi: f32, size: f32, inset: f32, p: Pos) -> f32 {
    match p {
        Pos::Min => lo + inset,
        Pos::Mid => (lo + hi - size) / 2.0,
        Pos::Max => hi - inset - size,
    }
}

/// `p` along the picture's y axis, which points down: a high side is drawn at the top.
fn down(p: Pos) -> Pos {
    match p {
        Pos::Min => Pos::Max,
        Pos::Mid => Pos::Mid,
        Pos::Max => Pos::Min,
    }
}

/// The stock's rectangles in the picture whose top left corner is `o`: seen from above, and
/// seen from the front, beside it or `stacked` under it.
fn stocks(o: Pos2, stacked: bool) -> (Rect, Rect) {
    let top = Rect::from_min_size(o + TOP_AT, TOP_SIZE);
    let side_at = if stacked {
        pos2(top.center().x - SIDE_SIZE.x / 2.0, top.bottom() + STACK_GAP)
    } else {
        pos2(top.right() + SIDE_GAP, top.top())
    };
    (top, Rect::from_min_size(side_at, SIDE_SIZE))
}

/// Where `preset` is drawn (its footprint or its level) and the area a click on it takes;
/// `None` for the presets the picker does not draw.
fn cell(o: Pos2, stacked: bool, preset: Preset, drawing: bool) -> Option<(Rect, Rect)> {
    let (top, side) = stocks(o, stacked);
    match preset {
        Preset::Xy { x, y } => {
            let left = place(top.left(), top.right(), FOOT.x, INSET, x);
            // Seen from above the back (Y max) is at the top of the picture.
            let upper = place(top.top(), top.bottom(), FOOT.y, INSET, down(y));
            let r = Rect::from_min_size(pos2(left, upper), FOOT);
            Some((r, r))
        }
        Preset::Z(z) => {
            let h = if drawing { LINE } else { BAR.y };
            let upper = place(side.top(), side.bottom(), h, 0.0, down(z));
            let r = Rect::from_min_size(pos2(side.center().x - BAR.x / 2.0, upper), vec2(BAR.x, h));
            let hit = r.expand2(vec2(0.0, ((HIT - h) / 2.0).max(0.0)));
            Some((r, hit))
        }
        Preset::CentreOnTop | Preset::Origin => None,
    }
}

/// Dims a colour while the presets cannot run.
fn dim(c: Color32, enabled: bool) -> Color32 {
    if enabled { c } else { c.gamma_multiply(0.45) }
}

/// Draws the picker and returns the preset clicked, if any. `at` says whether the part sits
/// where a preset puts it, `tip` a preset's tooltip; `id` keeps the cells apart from other
/// widgets.
pub(crate) fn picker(
    ui: &mut Ui,
    id: egui::Id,
    look: &Look<'_>,
    at: &dyn Fn(Preset) -> bool,
    tip: &dyn Fn(Preset) -> String,
) -> Option<Preset> {
    let stacked = ui.available_width() < SIZE.x;
    let size = if stacked { STACKED } else { SIZE };
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let o = rect.min;
    let painter = ui.painter_at(rect.expand(2.0));
    let on = look.enabled;
    let (top, side) = stocks(o, stacked);

    // The stock, seen from above and from the front; its top tinted, as the origin picker's.
    for r in [top, side] {
        painter.rect(
            r,
            2.0,
            dim(theme::color::SELECTION.gamma_multiply(0.55), on),
            Stroke::new(1.4, dim(theme::color::LABEL, on)),
            egui::StrokeKind::Middle,
        );
    }
    // The half height, dotted, where the middle level sits.
    painter.extend(egui::Shape::dashed_line(
        &[
            pos2(side.left(), side.center().y),
            pos2(side.right(), side.center().y),
        ],
        Stroke::new(1.0, dim(theme::color::HINT, on)),
        3.0,
        3.0,
    ));

    // The axes: X and Y beside the top view, Z beside the front view, and the views' names.
    let small = egui::FontId::proportional(theme::size::SMALL);
    let hint = dim(theme::color::HINT, on);
    let axis_stroke = Stroke::new(1.2, hint);
    let axis = |from: Pos2, to: Pos2, name: &str, align: Align2, gap: Vec2| {
        painter.arrow(from, to - from, axis_stroke);
        painter.text(to + gap, align, name, small.clone(), hint);
    };
    let x0 = pos2(top.left(), top.bottom() + 8.0);
    axis(
        x0,
        x0 + vec2(TOP_SIZE.x * 0.3, 0.0),
        "X",
        Align2::LEFT_CENTER,
        vec2(3.0, 0.0),
    );
    let y0 = pos2(top.left() - 9.0, top.bottom());
    axis(
        y0,
        y0 - vec2(0.0, TOP_SIZE.y * 0.4),
        "Y",
        Align2::CENTER_BOTTOM,
        vec2(0.0, -1.0),
    );
    let z0 = pos2(side.right() + 9.0, side.bottom());
    axis(
        z0,
        z0 - vec2(0.0, SIDE_SIZE.y * 0.4),
        "Z",
        Align2::CENTER_BOTTOM,
        vec2(0.0, -1.0),
    );
    for (view, words) in [(top, "Seen from above"), (side, "From the front")] {
        let (x, caption) = (view.center().x, view.bottom() + 27.0);
        painter.text(
            pos2(x, caption),
            Align2::CENTER_BOTTOM,
            words,
            small.clone(),
            hint,
        );
    }

    // The footprints and levels, clickable.
    let mut clicked = None;
    for preset in Preset::GRID.into_iter().chain(Preset::LEVELS) {
        let Some((shape, hit)) = cell(o, stacked, preset, look.drawing) else {
            continue;
        };
        let label = preset.label();
        let r = ui.interact(hit, id.with(label), Sense::click());
        let selected = at(preset);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, on, selected, label));
        let r = match look.why {
            None => r.on_hover_text(tip(preset)),
            Some(why) => r.on_disabled_hover_text(format!("{}\n{why}", tip(preset))),
        };
        let (fill, stroke) = if selected {
            (
                theme::color::ACCENT,
                Stroke::new(2.0, theme::color::ACCENT_HIGHLIGHT),
            )
        } else if on && (r.hovered() || r.has_focus()) {
            (
                theme::color::ACCENT.gamma_multiply(0.5),
                Stroke::new(1.5, theme::color::ACCENT_HIGHLIGHT),
            )
        } else {
            (
                dim(theme::color::FIELD, on),
                Stroke::new(1.2, dim(theme::color::LABEL, on)),
            )
        };
        painter.rect(shape, 2.0, fill, stroke, egui::StrokeKind::Middle);
        if r.has_focus() {
            painter.rect_stroke(
                hit.expand(2.0),
                3.0,
                Stroke::new(1.0, theme::color::FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        if r.clicked() {
            clicked = Some(preset);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every cell is drawn in its own place inside its stock, its click area apart from the
    /// others' and at least the click size, side by side and stacked; the buttons have no cell.
    #[test]
    fn every_cell_has_its_own_place_on_its_stock() {
        let o = pos2(0.0, 0.0);
        for (stacked, size) in [(false, SIZE), (true, STACKED)] {
            let (top, side) = stocks(o, stacked);
            let canvas = Rect::from_min_size(o, size);
            assert!(canvas.contains_rect(top) && canvas.contains_rect(side));
            assert!(!top.intersects(side));
            for drawing in [false, true] {
                let cells: Vec<(Preset, Rect, Rect)> = Preset::GRID
                    .into_iter()
                    .chain(Preset::LEVELS)
                    .filter_map(|p| cell(o, stacked, p, drawing).map(|(s, h)| (p, s, h)))
                    .collect();
                assert_eq!(cells.len(), 12);
                for (i, (a, shape, hit)) in cells.iter().enumerate() {
                    let stock = if matches!(a, Preset::Z(_)) { side } else { top };
                    assert!(stock.expand(0.01).contains_rect(*shape), "{a:?}");
                    assert!(canvas.contains_rect(*hit), "{a:?}");
                    assert!(hit.height() >= HIT - 0.01 && hit.width() >= HIT, "{a:?}");
                    for (b, _, other) in cells.iter().skip(i + 1) {
                        assert!(!hit.intersects(*other), "{a:?} and {b:?} overlap");
                    }
                }
            }
            for p in Preset::BUTTONS {
                assert_eq!(cell(o, stacked, p, false), None);
            }
            // Seen from above, the back left corner is at the top left; from the front, the
            // top level at the top.
            let none = (Rect::NOTHING, Rect::NOTHING);
            let (bl, _) = cell(o, stacked, Preset::GRID[0], false).unwrap_or(none);
            assert_eq!(Preset::GRID[0].label(), super::super::BACK_LEFT);
            assert_eq!(bl.min, top.min + vec2(INSET, INSET));
            let (t, _) = cell(o, stacked, Preset::LEVELS[0], false).unwrap_or(none);
            assert_eq!(Preset::LEVELS[0].label(), super::super::TOP);
            assert_eq!(t.top(), side.top());
        }
    }
}
