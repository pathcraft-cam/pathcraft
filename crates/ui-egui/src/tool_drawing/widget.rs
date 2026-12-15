//! The tool drawing on the screen (M2i.4): [`show`] paints a [`Drawing`] with egui's painter,
//! one scale for both directions (to scale), the tip down.
//!
//! * The cutter, the shank and the holder's sections are filled bands between the outline's
//!   points, mirrored about the axis, with the outline stroked over them.
//! * The lengths along the axis (flute length, stickout) stand on lanes to the right, their
//!   texts turned along them; a thread mill's pitch and neck length on lanes to the left. The
//!   cutter diameter is under the tip. What is too small to write into (the shank, tip and neck
//!   diameters, a corner radius, an angle) is marked where it is and named at the left, a
//!   leader between the two.
//! * Every dimension is a node for accessibility ("Dimension: Flute length 20 mm"), marked as
//!   selected while it is highlighted. [`Shown::hovered`] names the field of the dimension
//!   under the pointer, and `lit` the field whose dimension to highlight: the tool's editor
//!   passes the one to its form and takes the other from it (`crate::form::Form::hover` and
//!   `lit`), so a field and its dimension light up together.
//! * In the picture's place stands the sentence why there is none ([`super::drawing`]'s
//!   `Err`), and under it the drawing's notes, one more when the cutter is thinner than a
//!   line at this scale, and one for each dimension that is not marked because its points lie
//!   far outside the picture ([`Frame::reaches`]: the flanks of a very slender cone meet far
//!   under its tip). Every coordinate the painter gets is finite ([`Frame::len`]).

use super::Dim;
use super::Dimension;
use super::Drawing;
use super::Point;
use super::Span;
use crate::theme;
use crate::theme::color;
use crate::units;
use crate::units::Units;
use egui::Align2;
use egui::Color32;
use egui::FontId;
use egui::Pos2;
use egui::Rect;
use egui::Response;
use egui::RichText;
use egui::Role;
use egui::Sense;
use egui::Shape;
use egui::Stroke;
use egui::Ui;
use egui::Vec2;
use egui::WidgetInfo;
use egui::pos2;
use egui::vec2;
use pathcraft_geom::m;

/// The picture's height in points.
pub const HEIGHT: f32 = 240.0;
/// The room left of the tool for the names of what is marked in place.
const LEFT: f32 = 120.0;
/// The room right of the tool for the two lanes of lengths.
const RIGHT: f32 = 48.0;
const TOP: f32 = 8.0;
/// The room under the tip for the cutter diameter.
const BOTTOM: f32 = 36.0;
/// From the tool's side to the first lane, and from lane to lane.
const LANE_GAP: f32 = 12.0;
const LANE_STEP: f32 = 17.0;
/// Half the length of a dimension line's end tick.
const TICK: f32 = 3.0;
/// The furthest from the tip a length is drawn, in points.
const FAR_POINTS: f64 = 1.0e6;
/// How many times the picture's larger side a dimension's points may lie from its centre.
pub const REACH: f32 = 8.0;

/// How the mm of a [`Drawing`] lie on the screen: the tip's place and the points per mm, the
/// same in both directions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub tip: Pos2,
    pub scale: f64,
}

impl Frame {
    /// The frame that fits `d` into `rect`, the margins for the dimensions kept; `None` for a
    /// rectangle too small to draw in.
    pub fn fit(d: &Drawing, rect: Rect) -> Option<Frame> {
        let w = rect.width() - LEFT - RIGHT;
        let h = rect.height() - TOP - BOTTOM;
        if !(w >= 8.0 && h >= 8.0) {
            return None;
        }
        let scale = (f64::from(w) / (2.0 * d.radius)).min(f64::from(h) / d.height);
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        Some(Frame {
            tip: pos2(rect.left() + LEFT + w / 2.0, rect.bottom() - BOTTOM),
            scale,
        })
    }

    /// A length in mm in points, never further than [`FAR_POINTS`] and never not a number: what
    /// the painter is given is finite whatever the tool's values.
    pub fn len(&self, mm: f64) -> f32 {
        let points = mm * self.scale;
        if points.is_finite() {
            // Within f32's range by the clamp.
            points.clamp(-FAR_POINTS, FAR_POINTS) as f32
        } else {
            0.0
        }
    }

    /// Whether every point of `span` lies within [`REACH`] times `rect`'s larger side of its
    /// centre: a dimension that does not (a cone so slender that its flanks meet far under
    /// the tip) is not marked, with a note.
    pub fn reaches(&self, span: &Span, rect: Rect) -> bool {
        let bound = f64::from(REACH * rect.width().max(rect.height()));
        let (cx, cy) = (f64::from(rect.center().x), f64::from(rect.center().y));
        span.points().iter().all(|p| {
            let x = f64::from(self.tip.x) + p[0] * self.scale - cx;
            let y = f64::from(self.tip.y) - p[1] * self.scale - cy;
            // A NaN compares false.
            x.abs() <= bound && y.abs() <= bound
        })
    }

    /// Where the point `p` of the side view lies.
    pub fn at(&self, p: Point) -> Pos2 {
        pos2(self.tip.x + self.len(p[0]), self.tip.y - self.len(p[1]))
    }
}

/// A dimension's text in the picture: short, the value in `units` ("Shank Ø 6 mm", "90°").
pub fn label(d: &Dimension, units: Units) -> String {
    let len = || units.len(d.value);
    match d.dim {
        Dim::Diameter => format!("D {}", len()),
        Dim::FluteLength => format!("Flute length {}", len()),
        Dim::ShankDiameter => format!("Shank Ø {}", len()),
        Dim::Stickout => format!("Stickout {}", len()),
        Dim::Angle => format!("{}°", units::trimmed(d.value, 3)),
        Dim::CornerRadius => format!("R {}", len()),
        Dim::TipDiameter => format!("Tip Ø {}", len()),
        Dim::NeckDiameter => format!("Neck Ø {}", len()),
        Dim::NeckLength => format!("Neck {}", len()),
        Dim::Pitch => format!("Pitch {}", len()),
    }
}

/// A dimension as accessibility reads it and its tooltip shows it: its field's name and its
/// value in `units` ("Flute length 20 mm").
pub fn spoken(d: &Dimension, units: Units) -> String {
    if d.is_angle() {
        format!("{} {}°", d.name, units::trimmed(d.value, 3))
    } else {
        format!("{} {}", d.name, units.len(d.value))
    }
}

/// The accessibility name of a dimension's node.
pub fn node_name(d: &Dimension, units: Units) -> String {
    format!("Dimension: {}", spoken(d, units))
}

/// The accessibility name of the picture.
pub const PICTURE: &str = "Tool drawing, to scale";

/// What [`show`] drew.
pub struct Shown {
    /// The picture's response (the refusal's label when there is no picture).
    pub response: Response,
    /// The field ([`Dimension::field`]) of the dimension under the pointer.
    pub hovered: Option<&'static str>,
}

/// A dimension laid out: its lines, its text and where the pointer finds it.
struct Placed {
    lines: Vec<[Pos2; 2]>,
    /// The dimension's own line, wider when highlighted.
    main: Vec<Pos2>,
    text: String,
    /// The text's rectangle on the screen (turned or not).
    text_rect: Rect,
    turned: bool,
    /// Around what is marked in place, for the pointer.
    mark: Rect,
}

fn font() -> FontId {
    FontId::proportional(theme::size::SMALL)
}

/// The size of `text` in the dimensions' font.
fn text_size(ui: &Ui, text: &str) -> Vec2 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font(), color::LABEL)
        .size()
}

/// A tick across a horizontal (`upright`) or a vertical dimension line's end at `p`.
fn tick(p: Pos2, upright: bool) -> [Pos2; 2] {
    if upright {
        [p + vec2(-TICK, TICK), p + vec2(TICK, -TICK)]
    } else {
        [p + vec2(-TICK, -TICK), p + vec2(TICK, TICK)]
    }
}

/// A length along the axis on a lane beside the tool: lane 0 nearest it, on the right
/// (`right`) or on the left.
fn along(
    ui: &Ui,
    f: &Frame,
    d: &Drawing,
    rect: Rect,
    text: String,
    span: [f64; 3],
    (right, lane): (bool, u8),
) -> Placed {
    let [h0, h1, rho] = span;
    let side = if right { 1.0 } else { -1.0 };
    let edge = f.tip.x + side * f.len(d.radius);
    let x = edge + side * (LANE_GAP + LANE_STEP * f32::from(lane));
    let (p0, p1) = (f.at([rho, h0]), f.at([rho, h1]));
    let from = |p: Pos2| pos2(f.tip.x + side * (p.x - f.tip.x) + side * 2.0, p.y);
    let (a, b) = (pos2(x, p0.y), pos2(x, p1.y));
    let size = text_size(ui, &text);
    // The text turned to read upwards, beside the line, inside the picture.
    let mid = ((a.y + b.y) / 2.0).clamp(
        rect.top() + size.x / 2.0 + 2.0,
        (rect.bottom() - size.x / 2.0 - 2.0).max(rect.top() + size.x / 2.0 + 2.0),
    );
    let left = if side > 0.0 {
        x + 3.0
    } else {
        x - 3.0 - size.y
    };
    let text_rect = Rect::from_min_size(pos2(left, mid - size.x / 2.0), vec2(size.y, size.x));
    Placed {
        lines: vec![
            [from(p0), pos2(x + side * TICK, p0.y)],
            [from(p1), pos2(x + side * TICK, p1.y)],
            tick(a, false),
            tick(b, false),
        ],
        main: vec![a, b],
        text,
        text_rect,
        turned: true,
        mark: Rect::from_two_pos(a, b).expand(TICK),
    }
}

/// The cutter diameter under the tip.
fn below(ui: &Ui, f: &Frame, text: String, r: f64, h: f64) -> Placed {
    let y = f.tip.y + 12.0;
    let (pa, pb) = (f.at([-r, h]), f.at([r, h]));
    let (a, b) = (pos2(pa.x, y), pos2(pb.x, y));
    let size = text_size(ui, &text);
    let text_rect = Rect::from_min_size(pos2(f.tip.x - size.x / 2.0, y + 5.0), size);
    Placed {
        lines: vec![
            [pa + vec2(0.0, 2.0), a + vec2(0.0, TICK)],
            [pb + vec2(0.0, 2.0), b + vec2(0.0, TICK)],
            tick(a, true),
            tick(b, true),
        ],
        main: vec![a, b],
        text,
        text_rect,
        turned: false,
        mark: Rect::from_two_pos(a, b).expand(TICK),
    }
}

/// What is marked in place and named at the left: the mark's lines and where its leader ends.
fn in_place(f: &Frame, d: &Dimension) -> (Vec<Pos2>, Vec<[Pos2; 2]>, Pos2) {
    match d.span {
        Span::Across { r, h } => {
            // Under the tip for the tip's flat, across the shank or the neck otherwise.
            let drop = if d.dim == Dim::TipDiameter { 4.0 } else { 0.0 };
            let (a, b) = (
                f.at([-r, h]) + vec2(0.0, drop),
                f.at([r, h]) + vec2(0.0, drop),
            );
            let end = |p: Pos2| [p - vec2(0.0, TICK), p + vec2(0.0, TICK)];
            (vec![a, b], vec![end(a), end(b)], a)
        }
        Span::Radius { centre, r } => {
            // From the rounding's centre to its middle, on the left corner.
            let c = f.at([-centre[0], centre[1]]);
            let reach = f.len(r) * std::f32::consts::FRAC_1_SQRT_2;
            let e = c + vec2(-reach, reach);
            (vec![c, e], Vec::new(), e)
        }
        Span::Angle { apex, a, b } => {
            // On the left when the apex is off the axis (a thread mill's tooth).
            let p = f.at([-apex[0], apex[1]]);
            let (ra, rb) = (f.at([-a[0], a[1]]) - p, f.at([-b[0], b[1]]) - p);
            let reach = ra.length().min(rb.length());
            let radius = (0.75 * reach).clamp(6.0, 40.0);
            let angle = |v: Vec2| m::atan2(f64::from(v.y), f64::from(v.x)) as f32;
            let (ta, tb) = (angle(ra), angle(rb));
            let mut sweep = tb - ta;
            if sweep > std::f32::consts::PI {
                sweep -= std::f32::consts::TAU;
            } else if sweep < -std::f32::consts::PI {
                sweep += std::f32::consts::TAU;
            }
            const STEPS: u8 = 16;
            let arc: Vec<Pos2> = (0..=STEPS)
                .map(|i| {
                    let t = ta + sweep * f32::from(i) / f32::from(STEPS);
                    p + radius * unit(t)
                })
                .collect();
            let ray = |t: f32| [p, p + (radius + 4.0) * unit(t)];
            let anchor = arc
                .iter()
                .copied()
                .min_by(|m, n| m.x.total_cmp(&n.x))
                .unwrap_or(p);
            (arc, vec![ray(ta), ray(tb)], anchor)
        }
        Span::Along { h0, rho, .. } => {
            let p = f.at([-rho, h0]);
            (vec![p], Vec::new(), p)
        }
    }
}

/// The unit vector at the angle `t` (radians, from +x towards +y).
fn unit(t: f32) -> Vec2 {
    let t = f64::from(t);
    // On the screen: a few dozen points long, f32 holds it.
    vec2(
        pathcraft_geom::m::cos(t) as f32,
        pathcraft_geom::m::sin(t) as f32,
    )
}

/// What is marked in place, waiting for its name's place in the column: the dimension, its
/// mark, the mark's other lines, where the leader ends, and its text.
type Named = (Dimension, Vec<Pos2>, Vec<[Pos2; 2]>, Pos2, String);

/// The rectangle around `points`.
fn bounds(points: &[Pos2]) -> Rect {
    let mut rect = Rect::NOTHING;
    for p in points {
        rect.extend_with(*p);
    }
    rect
}

/// Lays the dimensions out in `rect`.
fn place(
    ui: &Ui,
    f: &Frame,
    d: &Drawing,
    rect: Rect,
    units: Units,
) -> (Vec<(Dimension, Placed)>, Vec<String>) {
    let mut out = Vec::new();
    // Marked in place: the mark, where the leader ends, the text.
    let mut named: Vec<Named> = Vec::new();
    // The lanes at the left: a thread mill's pitch and neck length.
    let left_lanes = if d.dims.iter().any(|x| x.dim == Dim::NeckLength) {
        2.0
    } else {
        0.0
    };
    let mut far = Vec::new();
    for dim in &d.dims {
        if !f.reaches(&dim.span, rect) {
            far.push(far_note(dim));
            continue;
        }
        let text = label(dim, units);
        match (dim.dim, dim.span) {
            (Dim::Diameter, Span::Across { r, h }) => out.push((*dim, below(ui, f, text, r, h))),
            (Dim::FluteLength, Span::Along { h0, h1, rho }) => {
                out.push((*dim, along(ui, f, d, rect, text, [h0, h1, rho], (true, 0))));
            }
            (Dim::Stickout, Span::Along { h0, h1, rho }) => {
                out.push((*dim, along(ui, f, d, rect, text, [h0, h1, rho], (true, 1))));
            }
            (_, Span::Along { h0, h1, rho }) => {
                out.push((
                    *dim,
                    along(
                        ui,
                        f,
                        d,
                        rect,
                        text,
                        [h0, h1, rho],
                        (false, u8::from(dim.dim == Dim::NeckLength)),
                    ),
                ));
            }
            _ => {
                let (main, lines, anchor) = in_place(f, dim);
                named.push((*dim, main, lines, anchor, text));
            }
        }
    }
    // The names in a column at the left, from the top down, none on another.
    named.sort_by(|a, b| a.3.y.total_cmp(&b.3.y));
    let line = theme::size::SMALL + 3.0;
    let column = f.tip.x
        - f.len(d.radius)
        - (14.0 + left_lanes * LANE_STEP + if left_lanes > 0.0 { LANE_GAP } else { 0.0 });
    let mut ys: Vec<f32> = Vec::with_capacity(named.len());
    let mut next = rect.top() + TOP;
    for n in &named {
        let y = n.3.y.max(next);
        ys.push(y);
        next = y + line;
    }
    // Back up from the bottom where the column ran out of the picture.
    let mut limit = rect.bottom() - line / 2.0 - 2.0;
    for y in ys.iter_mut().rev() {
        *y = y.min(limit);
        limit = *y - line;
    }
    for ((dim, main, mut lines, anchor, text), y) in named.into_iter().zip(ys) {
        let size = text_size(ui, &text);
        let right = column.max(rect.left() + 4.0 + size.x);
        let text_rect = Rect::from_min_size(pos2(right - size.x, y - size.y / 2.0), size);
        lines.push([pos2(right + 3.0, y), anchor]);
        let mut marked: Vec<Pos2> = main.clone();
        marked.push(anchor);
        out.push((
            dim,
            Placed {
                mark: bounds(&marked).expand(TICK),
                lines,
                main,
                text,
                text_rect,
                turned: false,
            },
        ));
    }
    (out, far)
}

/// A band of the tool between two points of its half outline and their mirror images.
fn band(mesh: &mut egui::Mesh, f: &Frame, a: Point, b: Point, fill: Color32) {
    let Ok(base) = u32::try_from(mesh.vertices.len()) else {
        return;
    };
    for p in [[-a[0], a[1]], a, b, [-b[0], b[1]]] {
        mesh.colored_vertex(f.at(p), fill);
    }
    mesh.add_triangle(base, base.saturating_add(1), base.saturating_add(2));
    mesh.add_triangle(base, base.saturating_add(2), base.saturating_add(3));
}

/// A solid of revolution's side view from its half outline: filled, its outline stroked.
fn solid(shapes: &mut Vec<Shape>, f: &Frame, half: &[Point], fill: Color32, stroke: Stroke) {
    let mut mesh = egui::Mesh::default();
    for pair in half.windows(2) {
        if let [a, b] = *pair {
            band(&mut mesh, f, a, b, fill);
        }
    }
    shapes.push(Shape::mesh(mesh));
    let right = half.iter().map(|p| f.at(*p));
    let left = half.iter().rev().map(|p| f.at([-p[0], p[1]]));
    shapes.push(Shape::closed_line(right.chain(left).collect(), stroke));
}

/// The tool itself: the holder's sections, the shank, the cutter, the axis and the holder's
/// face.
fn body(f: &Frame, d: &Drawing) -> Vec<Shape> {
    let mut shapes = Vec::new();
    let edge = Stroke::new(1.2, color::LABEL);
    for s in &d.holder {
        let half = [[s.r0, s.h0], [s.r1, s.h1]];
        solid(&mut shapes, f, &half, color::GROUP_STROKE, edge);
    }
    if let Some(r) = d.shank {
        let half = [[r, d.cutter_top], [r, d.stickout]];
        solid(&mut shapes, f, &half, color::BUTTON, edge);
    }
    solid(&mut shapes, f, &d.cutter, color::BUTTON_HIGHLIGHT, edge);
    // The holder's face, where the stickout is measured from.
    let reach = f.len(d.radius) + 6.0;
    let face = f.at([0.0, d.stickout]);
    shapes.extend(Shape::dashed_line(
        &[face - vec2(reach, 0.0), face + vec2(reach, 0.0)],
        Stroke::new(1.0, color::HINT),
        5.0,
        3.0,
    ));
    // The axis.
    shapes.extend(Shape::dashed_line(
        &[
            f.tip + vec2(0.0, 6.0),
            f.at([0.0, d.height]) - vec2(0.0, 4.0),
        ],
        Stroke::new(1.0, color::FIELD_STROKE),
        8.0,
        3.0,
    ));
    shapes
}

/// The note for a dimension that is not marked because its points lie far outside the picture.
pub fn far_note(d: &Dimension) -> String {
    format!(
        "{} is not marked: at this scale its mark lies far outside the picture",
        d.name
    )
}

/// The note for a cutter that is thinner than a line at the frame's scale.
fn thin_note(f: &Frame, d: &Drawing) -> Option<&'static str> {
    let width = d
        .dims
        .iter()
        .find(|x| x.dim == Dim::Diameter)
        .map(|x| x.value * f.scale)?;
    (width < 1.0).then_some(
        "To scale, the cutter is thinner than a line on the screen: check the lengths and \
         the holder",
    )
}

/// Draws `drawing` in the user's `units`, the dimension of the field `lit` highlighted, or the
/// sentence why there is no drawing; the notes follow under it (module docs).
pub fn show(
    ui: &mut Ui,
    drawing: &Result<Drawing, String>,
    units: Units,
    lit: Option<&str>,
) -> Shown {
    // In a scope of its own: the picture, its notes and the refusal are different numbers of
    // widgets, and the widgets after the drawing take their ids from their place among their
    // siblings. Without the scope a field under the drawing would lose the keyboard focus the
    // moment a typed value adds a note or takes the picture away.
    ui.push_id("tool-drawing-scope", |ui| show_in(ui, drawing, units, lit))
        .inner
}

/// [`show`], in the drawing's own scope.
fn show_in(
    ui: &mut Ui,
    drawing: &Result<Drawing, String>,
    units: Units,
    lit: Option<&str>,
) -> Shown {
    let d = match drawing {
        Ok(d) => d,
        Err(why) => {
            let text = RichText::new(format!("No drawing: {why}"))
                .size(theme::size::SMALL)
                .color(color::WARNING);
            let response = ui.add(egui::Label::new(text).wrap());
            return Shown {
                response,
                hovered: None,
            };
        }
    };
    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, PICTURE));
    let mut hovered = None;
    let mut thin = None;
    let mut far = Vec::new();
    if let Some(f) = Frame::fit(d, rect) {
        thin = thin_note(&f, d);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, color::FIELD);
        painter.extend(body(&f, d));
        let pointer = ui
            .rect_contains_pointer(rect)
            .then(|| ui.input(|i| i.pointer.hover_pos()))
            .flatten();
        let id = ui.scope_id().with("tool-drawing");
        let (placed, far_notes) = place(ui, &f, d, rect, units);
        far = far_notes;
        for (dim, p) in placed {
            // The text is the node; the mark in the picture counts as the dimension too.
            let hit = p.text_rect.expand(2.0).intersect(rect);
            let r = ui.interact(hit, id.with(dim.field), Sense::hover());
            let on = lit == Some(dim.field);
            let over = r.hovered() || pointer.is_some_and(|at| p.mark.contains(at));
            let name = node_name(&dim, units);
            r.widget_info(|| WidgetInfo::selected(Role::Label, true, on || over, &name));
            r.on_hover_text(spoken(&dim, units));
            if over {
                hovered = Some(dim.field);
            }
            let (stroke, ink) = if on || over {
                (Stroke::new(2.0, color::ACCENT_HIGHLIGHT), color::HEADING)
            } else {
                (Stroke::new(1.0, color::HINT), color::LABEL)
            };
            let thin_stroke = Stroke::new(1.0, stroke.color);
            for line in &p.lines {
                painter.line_segment(*line, thin_stroke);
            }
            painter.add(Shape::line(p.main.clone(), stroke));
            let galley = painter.layout_no_wrap(p.text.clone(), font(), ink);
            if p.turned {
                // Turned a quarter to the left about the text's lower left corner.
                let at = p.text_rect.left_bottom();
                painter.add(
                    egui::epaint::TextShape::new(at, galley, ink)
                        .with_angle(-std::f32::consts::FRAC_PI_2),
                );
            } else {
                painter.galley(p.text_rect.min, galley, ink);
            }
        }
    } else {
        ui.painter_at(rect).text(
            rect.center(),
            Align2::CENTER_CENTER,
            "No room for the drawing",
            font(),
            color::HINT,
        );
    }
    let notes = d.notes.iter().chain(&far).map(String::as_str);
    for note in notes.chain(thin) {
        theme::hint(ui, note);
    }
    Shown { response, hovered }
}
