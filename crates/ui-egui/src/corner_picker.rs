//! The origin corner picker (M2b.15, review finding E1): a small drawing of the stock box with
//! its eight corners and the middle of its top, each clickable, in place of three min/max
//! choices. It writes the format's own values (`stock_corner` with `x`, `y` and `z`, or
//! `stock_top_center`); the words are display only ([`crate::labels`]).
//!
//! The box is drawn in an oblique view from the front, the right and above, so that "left",
//! "front" and "top" read as they do standing at the machine: X min is the left side, Y min the
//! front, as the setup editor's hints say. The axes are labelled. The picture is PathCraft's
//! own drawing, made of egui shapes (AGENTS.md rule 8).

use crate::labels;
use crate::theme;
use egui::Pos2;
use egui::Sense;
use egui::Stroke;
use egui::Ui;
use egui::Vec2;
use egui::pos2;
use egui::vec2;

/// The format's values of a corner's X and Y side and of its face (`Side`, `Face`).
pub(crate) const SIDES: [&str; 2] = ["min", "max"];
pub(crate) const FACES: [&str; 2] = ["bottom", "top"];

/// A spot the picker offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    /// A corner: its X and Y side (`min`, `max`) and its face (`top`, `bottom`).
    Corner {
        x: &'static str,
        y: &'static str,
        z: &'static str,
    },
    /// The middle of the stock's top.
    TopCenter,
}

impl Spot {
    /// The spot of a corner given by the format's values, if they are its values.
    pub fn corner(x: &str, y: &str, z: &str) -> Option<Spot> {
        let side = |v: &str| SIDES.into_iter().find(|s| *s == v);
        let face = FACES.into_iter().find(|s| *s == z)?;
        Some(Spot::Corner {
            x: side(x)?,
            y: side(y)?,
            z: face,
        })
    }

    /// The spot's accessibility label, which tests and agents click it by:
    /// "Origin: top front left corner", "Origin: top centre".
    pub fn label(&self) -> String {
        match self {
            Spot::Corner { x, y, z } => format!("Origin: {}", labels::corner(x, y, z)),
            Spot::TopCenter => "Origin: top centre".to_owned(),
        }
    }

    /// Every spot: the eight corners, then the top centre when it is offered.
    pub fn all(top_center: bool) -> Vec<Spot> {
        let mut out = Vec::new();
        for z in FACES {
            for y in SIDES {
                for x in SIDES {
                    out.push(Spot::Corner { x, y, z });
                }
            }
        }
        if top_center {
            out.push(Spot::TopCenter);
        }
        out
    }
}

/// The picture's size.
const SIZE: Vec2 = vec2(196.0, 118.0);
/// The front face's width and height and the depth's offset (oblique, up and to the right).
const W: f32 = 104.0;
const H: f32 = 50.0;
const DEPTH: Vec2 = vec2(44.0, -30.0);
/// How far a click may land from a spot, points.
const HIT: f32 = 9.0;

/// Where a point of the unit box (`x`, `y`, `z` from 0 to 1) is drawn, the box's front bottom
/// left corner at `o`.
fn at(o: Pos2, x: f32, y: f32, z: f32) -> Pos2 {
    pos2(o.x + x * W + y * DEPTH.x, o.y - z * H + y * DEPTH.y)
}

/// Where `spot` is drawn.
fn spot_pos(o: Pos2, spot: &Spot) -> Pos2 {
    match spot {
        Spot::Corner { x, y, z } => at(
            o,
            f32::from(u8::from(*x == "max")),
            f32::from(u8::from(*y == "max")),
            f32::from(u8::from(*z == "top")),
        ),
        Spot::TopCenter => at(o, 0.5, 0.5, 1.0),
    }
}

/// Draws the picker with `current` marked and returns the spot clicked, if any. Every spot is
/// a radio button for accessibility, labelled as [`Spot::label`] says; `id` keeps pickers of
/// different forms apart. The returned response covers the whole picture (to focus and scroll
/// to it).
pub(crate) fn picker(
    ui: &mut Ui,
    id: egui::Id,
    current: Option<Spot>,
    top_center: bool,
) -> (egui::Response, Option<Spot>) {
    let width = SIZE.x.min(ui.available_width().max(120.0));
    let (rect, response) = ui.allocate_exact_size(vec2(width, SIZE.y), Sense::hover());
    // The front bottom left corner, so the box sits in the middle of the picture.
    let o = pos2(rect.center().x - (W + DEPTH.x) / 2.0, rect.bottom() - 22.0);
    let painter = ui.painter_at(rect.expand(2.0));

    // Faces: the top tinted, so it reads as the top.
    let top = [
        at(o, 0.0, 0.0, 1.0),
        at(o, 1.0, 0.0, 1.0),
        at(o, 1.0, 1.0, 1.0),
        at(o, 0.0, 1.0, 1.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        top.to_vec(),
        theme::color::SELECTION.gamma_multiply(0.55),
        Stroke::NONE,
    ));
    let front = [
        at(o, 0.0, 0.0, 0.0),
        at(o, 1.0, 0.0, 0.0),
        at(o, 1.0, 0.0, 1.0),
        at(o, 0.0, 0.0, 1.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        front.to_vec(),
        theme::color::GROUP_STROKE.gamma_multiply(0.35),
        Stroke::NONE,
    ));

    // Edges: the three that meet at the hidden back bottom left corner dashed.
    let edge = Stroke::new(1.4, theme::color::LABEL);
    let hidden = Stroke::new(1.0, theme::color::HINT);
    let corners: Vec<[f32; 3]> = (0..8u8)
        .map(|i| {
            [
                f32::from(i & 1),
                f32::from((i >> 1) & 1),
                f32::from((i >> 2) & 1),
            ]
        })
        .collect();
    for (i, a) in corners.iter().enumerate() {
        for b in corners.iter().skip(i + 1) {
            let differ = (0..3).filter(|&k| a[k] != b[k]).count();
            if differ != 1 {
                continue;
            }
            let (pa, pb) = (at(o, a[0], a[1], a[2]), at(o, b[0], b[1], b[2]));
            let back_bottom_left = |c: &[f32; 3]| c[0] == 0.0 && c[1] == 1.0 && c[2] == 0.0;
            if back_bottom_left(a) || back_bottom_left(b) {
                painter.extend(egui::Shape::dashed_line(&[pa, pb], hidden, 4.0, 3.0));
            } else {
                painter.line_segment([pa, pb], edge);
            }
        }
    }

    // The axes: an arrow beside the edge each runs along, pointing to its max, and its name.
    let small = egui::FontId::proportional(theme::size::SMALL);
    let axis_stroke = Stroke::new(1.2, theme::color::HINT);
    let axis = |from: Pos2, to: Pos2, name: &str, align: egui::Align2, gap: Vec2| {
        painter.arrow(from, to - from, axis_stroke);
        painter.text(to + gap, align, name, small.clone(), theme::color::HINT);
    };
    let x0 = at(o, 0.3, 0.0, 0.0) + vec2(0.0, 9.0);
    axis(
        x0,
        x0 + vec2(W * 0.4, 0.0),
        "X",
        egui::Align2::LEFT_CENTER,
        vec2(3.0, 0.0),
    );
    let y0 = at(o, 1.0, 0.3, 0.0) + vec2(9.0, 4.0);
    axis(
        y0,
        y0 + DEPTH * 0.4,
        "Y",
        egui::Align2::LEFT_BOTTOM,
        vec2(2.0, 0.0),
    );
    let z0 = at(o, 0.0, 0.0, 0.25) - vec2(9.0, 0.0);
    axis(
        z0,
        z0 - vec2(0.0, H * 0.5),
        "Z",
        egui::Align2::CENTER_BOTTOM,
        vec2(0.0, -1.0),
    );

    // The spots, clickable.
    let mut clicked = None;
    for spot in Spot::all(top_center) {
        let p = spot_pos(o, &spot);
        let sid = id.with(spot.label());
        let r = ui.interact(
            egui::Rect::from_center_size(p, Vec2::splat(HIT * 2.0)),
            sid,
            Sense::click(),
        );
        let selected = current == Some(spot);
        let label = spot.label();
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, &label)
        });
        let r = r.on_hover_text(match spot {
            Spot::Corner { x, y, z } => format!(
                "The program's zero on the stock's {}: X {x}, Y {y}, Z {z}",
                labels::corner(x, y, z)
            ),
            Spot::TopCenter => "The program's zero in the middle of the stock's top".to_owned(),
        });
        let (radius, fill, stroke) = if selected {
            (
                6.5,
                theme::color::ACCENT_HIGHLIGHT,
                Stroke::new(2.0, theme::color::HEADING),
            )
        } else if r.hovered() || r.has_focus() {
            (
                6.0,
                theme::color::ACCENT,
                Stroke::new(1.5, theme::color::ACCENT_HIGHLIGHT),
            )
        } else {
            (
                4.5,
                theme::color::FIELD,
                Stroke::new(1.5, theme::color::LABEL),
            )
        };
        painter.circle(p, radius, fill, stroke);
        if r.clicked() {
            clicked = Some(spot);
        }
    }
    (response, clicked)
}

/// The words for what is picked, under the picture.
pub(crate) fn picked_text(current: Option<Spot>) -> String {
    match current {
        Some(Spot::Corner { x, y, z }) => {
            let mut words = labels::corner(x, y, z);
            if let Some(first) = words.get(..1) {
                words = format!("{}{}", first.to_uppercase(), words.get(1..).unwrap_or(""));
            }
            words
        }
        Some(Spot::TopCenter) => "Middle of the stock's top".to_owned(),
        None => "Click a corner of the stock, or the middle of its top".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spot_has_its_own_label_and_place() {
        let spots = Spot::all(true);
        assert_eq!(spots.len(), 9);
        let labels: std::collections::BTreeSet<String> = spots.iter().map(Spot::label).collect();
        assert_eq!(labels.len(), 9);
        let o = pos2(0.0, 0.0);
        for (i, a) in spots.iter().enumerate() {
            for b in spots.iter().skip(i + 1) {
                let d = spot_pos(o, a).distance(spot_pos(o, b));
                assert!(d > HIT * 2.0, "{a:?} and {b:?} are {d} apart");
            }
        }
        assert_eq!(Spot::all(false).len(), 8);
    }

    #[test]
    fn a_corner_is_read_from_the_formats_values_only() {
        assert_eq!(
            Spot::corner("min", "max", "top"),
            Some(Spot::Corner {
                x: "min",
                y: "max",
                z: "top"
            })
        );
        assert_eq!(Spot::corner("left", "max", "top"), None);
        assert_eq!(Spot::corner("min", "max", "middle"), None);
        assert_eq!(
            picked_text(Spot::corner("min", "min", "top")),
            "Top front left corner"
        );
    }
}
