//! What the view draws over the scene for placement (M2b.16, UX-9; review finding V5): the view
//! cube in the canvas's top left corner (M2g.11, [`super::view_cube`]) with the triad's arrows,
//! which show which way the frame's X, Y and Z point however the view is turned, and the
//! shell's notices (D59) as tinted outlines with a short label.
//! The coordinate origin itself, with its arrows at the workpiece frame's zero, is M2b.10's
//! (`View3d::origin_axes`).

use super::ORIGIN_COLORS;
use super::View3d;
use super::ViewState;
use super::scene::Bounds;
use super::view_cube;
use super::view_cube::CubeGeometry;
use super::view_cube::Target;
use crate::theme;
use egui::Ui;

/// A notice the shell shows on the scene: the box to outline (in the scene's frame) and its
/// label beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewNotice {
    pub bounds: Bounds,
    pub label: String,
}

/// The accessibility name of the view cube's square, whose pointer clicks pick the face, edge
/// or corner under the pointer; each of those is a button of its own by its name.
pub const VIEW_CUBE: &str = "View cube";

/// The square the view cube and its triad take in the top left corner of `canvas`, the
/// letters included: what is drawn over the canvas (the selection mode's banner, M2d.1) keeps
/// out of it.
pub fn triad_rect(canvas: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        canvas.left_top(),
        egui::Vec2::splat(view_cube::side(canvas)),
    )
}

/// The least width a banner over the canvas (geometry selection, *Lay flat*, *Move / turn*)
/// takes between the view cube and the selection filter's button; with less room it goes under
/// the cube instead (M2g.11).
pub const BANNER_MIN: f32 = 160.0;

/// Where a banner over `canvas` goes, at most `max_width` wide: along the top between the view
/// cube's square and the selection filter's button, centred in the room there, or under the
/// cube's square across the canvas where that room is narrower than [`BANNER_MIN`]. Its height
/// is the rest of the canvas; the banner takes what it needs from the top.
pub fn banner_rect(canvas: egui::Rect, max_width: f32) -> egui::Rect {
    let m = theme::space::M;
    let inner = canvas.shrink(m);
    let triad = triad_rect(canvas);
    let filter = super::filter_rect(canvas);
    let left = inner.left().max(triad.right() + m);
    let right = inner.right().min(filter.left() - m);
    let room = (right - left).max(0.0);
    let (left, room, top) = if room >= BANNER_MIN.min(max_width) {
        (left, room, inner.top())
    } else {
        (
            inner.left(),
            inner.width().max(0.0),
            (triad.bottom() + m).min(inner.bottom()),
        )
    };
    let width = room.min(max_width);
    let x = left + (room - width) / 2.0;
    egui::Rect::from_min_max(egui::pos2(x, top), egui::pos2(x + width, inner.bottom()))
}

impl View3d {
    /// The shell's notices on the loaded scene; a new scene clears them.
    pub fn set_notices(&mut self, notices: Vec<ViewNotice>) {
        self.notices = notices;
    }

    pub fn notices(&self) -> &[ViewNotice] {
        &self.notices
    }

    /// The corner triad as drawn last frame: its centre and the ends of its X, Y and Z arrows
    /// (`None` for an axis seen end-on). The arrows are the scene frame's own axes as the
    /// camera sees them, foreshortened (rule 7: nothing assumes which is up). `None` without a
    /// scene or before the first frame.
    pub fn corner_triad(&self) -> Option<(egui::Pos2, [Option<egui::Pos2>; 3])> {
        if !matches!(self.state, ViewState::Ready(_)) {
            return None;
        }
        let rect = self.rect?;
        let c = triad_rect(rect).center();
        let g = CubeGeometry::new(&self.camera, c, view_cube::side(rect));
        let ends = [0, 1, 2].map(|i| {
            let v = g.axis(i, g.arrow());
            (v.length() > 2.0 && v.length().is_finite()).then(|| c + v)
        });
        Some((c, ends))
    }

    /// Where each notice's box lands on the canvas as drawn last frame: its edges.
    pub fn notice_edges(&self, notice: &ViewNotice) -> Vec<[egui::Pos2; 2]> {
        let Some(rect) = self.rect else {
            return Vec::new();
        };
        let b = &notice.bounds;
        let corner =
            |k: usize| [0, 1, 2].map(|i| if k >> i & 1 == 1 { b.max[i] } else { b.min[i] });
        let mut out = Vec::new();
        for k in 0..8usize {
            for bit in [1usize, 2, 4] {
                if k & bit == 0
                    && let (Some(a), Some(z)) = (
                        self.to_canvas(rect, corner(k)),
                        self.to_canvas(rect, corner(k | bit)),
                    )
                {
                    out.push([a, z]);
                }
            }
        }
        out
    }

    /// The triad and the notices, over the scene.
    pub(super) fn paint_overlay(&self, ui: &Ui, rect: egui::Rect) {
        let painter = ui.painter().with_clip_rect(rect);
        let font = egui::FontId::proportional(crate::theme::size::SMALL);
        let warn = crate::theme::color::WARNING;
        for n in &self.notices {
            let edges = self.notice_edges(n);
            for e in &edges {
                painter.line_segment(*e, egui::Stroke::new(2.0, warn));
            }
            // The label above the highest corner on screen.
            let Some(top) = edges
                .iter()
                .flatten()
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .copied()
            else {
                continue;
            };
            let galley = painter.layout_no_wrap(n.label.clone(), font.clone(), warn);
            let pos = (top + egui::vec2(6.0, -8.0 - galley.size().y))
                .clamp(rect.min, rect.max - galley.size());
            let frame = egui::Rect::from_min_size(pos, galley.size()).expand(3.0);
            painter.rect_filled(frame, 3.0, crate::theme::color::RIBBON);
            painter.galley(pos, galley, warn);
        }
        let Some((c, ends)) = self.corner_triad() else {
            return;
        };
        let side = view_cube::side(rect);
        let g = CubeGeometry::new(&self.camera, c, side);
        painter.circle_filled(
            c,
            side / 2.0 - 2.0,
            theme::color::RIBBON.gamma_multiply(0.6),
        );
        // The arrows first, so that the cube's faces cover them where they leave it.
        for (end, color) in ends.iter().zip(ORIGIN_COLORS) {
            let Some(end) = end else { continue };
            painter.arrow(c, *end - c, egui::Stroke::new(1.5, color));
        }
        let hover = self.cube_hover;
        let word_font = egui::FontId::proportional(theme::size::SMALL - 2.0);
        for (axis, sign) in g.visible_faces() {
            let corners = g.face_corners(axis, sign);
            // Lighter the more the face looks at the camera.
            let t = g.facing(axis, sign).clamp(0.0, 1.0) as f32;
            let fill = if hover == Some(face_target(axis, sign)) {
                theme::color::ACCENT
            } else {
                lerp(theme::color::GROUP, theme::color::BUTTON, t)
            };
            painter.add(egui::Shape::convex_polygon(
                corners.to_vec(),
                fill,
                egui::Stroke::new(1.0, theme::color::BUTTON_STROKE),
            ));
            if g.word_shown(axis, sign) {
                let mid = corners
                    .iter()
                    .fold(egui::Vec2::ZERO, |a, p| a + p.to_vec2())
                    / 4.0;
                painter.text(
                    mid.to_pos2(),
                    egui::Align2::CENTER_CENTER,
                    view_cube::face_word(axis, sign),
                    word_font.clone(),
                    theme::color::TEXT,
                );
            }
        }
        match hover {
            Some(t) if t.order() == 2 => {
                if let Some([a, b]) = g.edge_ends(t) {
                    painter.line_segment(
                        [a, b],
                        egui::Stroke::new(5.0, theme::color::ACCENT_HIGHLIGHT),
                    );
                }
            }
            Some(t) if t.order() == 3 => {
                let p = g.project(t.0.map(|c| f64::from(c) * 0.5));
                painter.circle_filled(p, 4.5, theme::color::ACCENT_HIGHLIGHT);
            }
            _ => {}
        }
        for ((end, color), name) in ends.into_iter().zip(ORIGIN_COLORS).zip(["X", "Y", "Z"]) {
            let Some(end) = end else { continue };
            painter.text(
                end + (end - c).normalized() * 7.0,
                egui::Align2::CENTER_CENTER,
                name,
                font.clone(),
                color,
            );
        }
    }

    /// The view cube's clicks (M2g.11): a click on its square looks from the face, edge or
    /// corner under the pointer and fits; each of the 26 is also a button by its name
    /// ([`Target::name`]) for the accessibility tree, the tests and agents, which takes no
    /// pointer of its own (the square picks). Nothing without a scene.
    pub(super) fn cube_ui(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let Some((c, _)) = self.corner_triad() else {
            self.cube_hover = None;
            return;
        };
        let g = CubeGeometry::new(&self.camera, c, view_cube::side(rect));
        let square = triad_rect(rect).intersect(rect);
        let id = ui.scope_id().with("view_cube");
        let r = ui.interact(square, id, egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, VIEW_CUBE));
        let hover = r.hover_pos().and_then(|p| g.hit(p));
        self.cube_hover = hover;
        let mut clicked = r
            .clicked()
            .then(|| r.interact_pointer_pos().or(r.hover_pos()))
            .flatten()
            .and_then(|p| g.hit(p));
        if let Some(t) = hover {
            let name = t.name();
            r.on_hover_text(crate::actions::with_shortcut(ui.ctx(), &t.about(), &name));
        }
        // The buttons by name: no pointer reaches them (their clip is empty), so they never
        // take a click from the square.
        let mut names = ui.new_child(egui::UiBuilder::new().max_rect(square));
        names.set_clip_rect(egui::Rect::NOTHING);
        for t in Target::all() {
            let at = egui::Rect::from_center_size(g.anchor(t), egui::Vec2::splat(6.0));
            let b = names.interact(at, id.with(t.0), egui::Sense::CLICK);
            let name = t.name();
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            let about = t.about();
            ui.ctx()
                .accesskit_node_builder(b.id, |node| node.set_description(about));
            if b.clicked() {
                clicked = Some(t);
            }
        }
        if let Some(t) = clicked {
            self.camera.look_from(t.dir());
            self.fit();
        }
    }
}

/// The target of a face.
fn face_target(axis: usize, sign: i8) -> Target {
    let mut d = [0i8; 3];
    if let Some(c) = d.get_mut(axis) {
        *c = sign;
    }
    Target(d)
}

/// `a` towards `b` by `t` (0…1).
fn lerp(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    egui::Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
