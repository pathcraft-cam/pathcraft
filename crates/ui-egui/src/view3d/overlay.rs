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

/// The view cube's arrows (M2g.12), by their accessibility names: a turn of 90° about the
/// frame's Z either way, a tilt of 90° towards the top or the bottom.
pub const TURN_LEFT: &str = "Turn left";
pub const TURN_RIGHT: &str = "Turn right";
pub const TILT_UP: &str = "Tilt up";
pub const TILT_DOWN: &str = "Tilt down";
/// The button that opens the view cube's menu, and the menu's entries (M2g.12).
pub const VIEW_OPTIONS: &str = "View options";
pub const ISOMETRIC: &str = "Isometric";
pub const FIT_ALL: &str = "Fit all";
pub const FIT_SELECTION: &str = "Fit selection";

/// Below this canvas width, points, the view cube's arrows and menu show only while the
/// pointer is over its square (M2g.13), so a small canvas keeps its room for the scene.
pub const COMPACT_WIDTH: f32 = 480.0;

/// How long an eased move of the camera takes, in egui's animation times (M2g.12): about
/// 150 ms at egui's default; none where animations are off (the test harness).
const MOVE_ANIMATIONS: f32 = 1.8;

/// An eased move of the camera to a view cube's target or by an arrow (M2g.12).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CubeMove {
    from: [f64; 2],
    to: [f64; 2],
    start: f64,
    duration: f64,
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
/// takes right of the view cube; with less room it goes under the cube instead (M2g.11).
pub const BANNER_MIN: f32 = 160.0;

/// Where a banner over `canvas` goes, at most `max_width` wide: along the top between the view
/// cube's square and the canvas's right edge, centred in the room there, or under the cube's
/// square across the canvas where that room is narrower than [`BANNER_MIN`]. Its height
/// is the rest of the canvas; the banner takes what it needs from the top.
pub fn banner_rect(canvas: egui::Rect, max_width: f32) -> egui::Rect {
    let m = theme::space::M;
    let inner = canvas.shrink(m);
    let triad = triad_rect(canvas);
    let left = inner.left().max(triad.right() + m);
    let right = inner.right();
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

    /// The fixtures of the setup shown (M2l.6, `crate::fixtures`), outlined with their names.
    /// The shell sets them every frame.
    pub fn set_fixtures(&mut self, fixtures: Vec<ViewNotice>) {
        self.fixtures = fixtures;
    }

    pub fn fixtures(&self) -> &[ViewNotice] {
        &self.fixtures
    }

    /// The stock box a setup's form gives while it is edited (M2l.5), in the scene's frame:
    /// outlined dashed until it is applied. The shell sets it every frame (`None` with no such
    /// form open).
    pub fn set_draft_stock(&mut self, b: Option<Bounds>) {
        self.draft_stock = b;
    }

    pub fn draft_stock(&self) -> Option<Bounds> {
        self.draft_stock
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
        self.box_edges(&notice.bounds)
    }

    /// Where box `b` (the scene's frame) lands on the canvas as drawn last frame: its edges.
    pub fn box_edges(&self, b: &Bounds) -> Vec<[egui::Pos2; 2]> {
        let Some(rect) = self.rect else {
            return Vec::new();
        };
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

    /// The triad, the fixtures and the notices, over the scene.
    pub(super) fn paint_overlay(&self, ui: &Ui, rect: egui::Rect) {
        let painter = ui.painter().with_clip_rect(rect);
        let font = egui::FontId::proportional(crate::theme::size::SMALL);
        let warn = crate::theme::color::WARNING;
        // The stock as edited, dashed as a stock plane a move snaps to is.
        if let Some(b) = &self.draft_stock {
            let (width, dash, gap) = super::handles::DASH;
            let stroke = egui::Stroke::new(width, theme::color::INFO);
            for e in self.box_edges(b) {
                painter.add(egui::Shape::dashed_line(&e, stroke, dash, gap));
            }
        }
        let fixture = crate::theme::color::LABEL;
        let outlined = self
            .fixtures
            .iter()
            .map(|n| (n, fixture))
            .chain(self.notices.iter().map(|n| (n, warn)));
        for (n, color) in outlined {
            let edges = self.notice_edges(n);
            for e in &edges {
                painter.line_segment(*e, egui::Stroke::new(2.0, color));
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
            let galley = painter.layout_no_wrap(n.label.clone(), font.clone(), color);
            let pos = (top + egui::vec2(6.0, -8.0 - galley.size().y))
                .clamp(rect.min, rect.max - galley.size());
            let frame = egui::Rect::from_min_size(pos, galley.size()).expand(3.0);
            painter.rect_filled(frame, 3.0, crate::theme::color::RIBBON);
            painter.galley(pos, galley, color);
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
        // The arrows and the menu (M2g.13): on a narrow canvas only while the pointer is in the
        // square or the menu is open; hidden, they are still buttons in the accessibility tree
        // (an empty clip, as the targets' names), so a screen reader and the keys reach them.
        let pointer_in = ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| square.contains(p));
        let shown = rect.width() >= COMPACT_WIDTH || pointer_in || self.cube_menu_open;
        self.cube_controls_shown = shown;
        let mut controls = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("view_cube_controls")
                .max_rect(square),
        );
        controls.set_clip_rect(if shown { rect } else { egui::Rect::NOTHING });
        let ui = &mut controls;
        // The arrows on the square's sides, over the square so they take its clicks there.
        let half = square.width() / 2.0 - 7.0;
        let arrows = [
            (TURN_LEFT, egui::vec2(-1.0, 0.0), (-90.0, 0.0)),
            (TURN_RIGHT, egui::vec2(1.0, 0.0), (90.0, 0.0)),
            (TILT_UP, egui::vec2(0.0, -1.0), (0.0, 90.0)),
            (TILT_DOWN, egui::vec2(0.0, 1.0), (0.0, -90.0)),
        ];
        let mut turn = None;
        for (name, dir, by) in arrows {
            let at = c + dir * half;
            let b = ui.interact(
                egui::Rect::from_center_size(at, egui::Vec2::splat(14.0)),
                id.with(name),
                egui::Sense::click(),
            );
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let colour = if b.hovered() || b.has_focus() {
                theme::color::ACCENT_HIGHLIGHT
            } else {
                theme::color::HINT
            };
            // A triangle pointing out of the square.
            let side = egui::vec2(-dir.y, dir.x);
            let tip = at + dir * 5.0;
            let back = at - dir * 3.0;
            ui.painter().add(egui::Shape::convex_polygon(
                vec![tip, back + side * 5.0, back - side * 5.0],
                colour,
                egui::Stroke::NONE,
            ));
            let words = match name {
                TURN_LEFT => "Turns the view 90° about Z: from the front to the left",
                TURN_RIGHT => "Turns the view 90° about Z: from the front to the right",
                TILT_UP => "Tilts the view 90° towards the top: from the front to the top",
                _ => "Tilts the view 90° towards the bottom: from the top to the front",
            };
            if b.on_hover_text(words).clicked() {
                turn = Some(self.camera.turned(by.0, by.1));
            }
        }
        // The menu, in the square's bottom right corner.
        let at = egui::Rect::from_center_size(
            square.right_bottom() - egui::vec2(11.0, 11.0),
            egui::Vec2::splat(20.0),
        );
        // A stable id, so the menu stays open from frame to frame whatever was drawn before.
        let menu = ui
            .push_id("view_cube_menu", |ui| {
                ui.put(
                    at,
                    crate::theme::ActionButton::icon_only(crate::icons::Icon::Menu, VIEW_OPTIONS)
                        .small(),
                )
            })
            .inner
            .on_hover_text("The view's options: the isometric view and fitting");
        let mut chosen = None;
        let has_selection = self.selection_bounds().is_some();
        let popup = egui::Popup::from_toggle_button_response(&menu)
            .align(egui::RectAlign::BOTTOM_START)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                // The keys in the tooltips, as everywhere: a button's shortcut text would
                // change its accessibility name.
                let ctx = ui.ctx().clone();
                let tip = |text: &str, key: &str| crate::actions::with_shortcut(&ctx, text, key);
                let entry = |ui: &mut Ui, label: &'static str, on: bool| {
                    ui.add_enabled(on, egui::Button::new(label))
                };
                if entry(ui, ISOMETRIC, true)
                    .on_hover_text(tip(
                        "Looks at the part from the top, the front and the right",
                        view_cube::ISO,
                    ))
                    .clicked()
                {
                    chosen = Some(ISOMETRIC);
                }
                if entry(ui, FIT_ALL, true)
                    .on_hover_text(tip(
                        "The part, the stock and the toolpath fill the view (or double-click \
                         the view)",
                        FIT_ALL,
                    ))
                    .clicked()
                {
                    chosen = Some(FIT_ALL);
                }
                let r = entry(ui, FIT_SELECTION, has_selection);
                let r = if has_selection {
                    r.on_hover_text("The selected part or operation fills the view")
                } else {
                    r.on_disabled_hover_text("Select a part or an operation first")
                };
                if r.clicked() {
                    chosen = Some(FIT_SELECTION);
                }
                if chosen.is_some() {
                    ui.close();
                }
            });
        self.cube_menu_open = popup.is_some() && chosen.is_none();
        match chosen {
            Some(ISOMETRIC) => {
                clicked = Some(Target([1, -1, 1]));
            }
            Some(FIT_ALL) => self.fit(),
            Some(_) => self.fit_selection(),
            None => {}
        }
        if let Some(t) = clicked {
            let mut to = self.camera;
            to.look_from(t.dir());
            turn = Some((to.yaw, to.pitch));
            self.fit();
        }
        if let Some((yaw, pitch)) = turn {
            self.turn_to(ui.ctx(), yaw, pitch);
        }
    }

    /// Turns the camera to `yaw` and `pitch`, eased over [`MOVE_ANIMATIONS`] of egui's
    /// animation time, at once where animations are off.
    pub(super) fn turn_to(&mut self, ctx: &egui::Context, yaw: f64, pitch: f64) {
        let duration = f64::from(ctx.global_style().animation_time * MOVE_ANIMATIONS);
        if !duration.is_finite() || duration <= 0.0 {
            self.camera.yaw = yaw;
            self.camera.pitch = pitch;
            self.cube_move = None;
            return;
        }
        self.cube_move = Some(CubeMove {
            from: [self.camera.yaw, self.camera.pitch],
            to: [yaw, pitch],
            start: ctx.input(|i| i.time),
            duration,
        });
        ctx.request_repaint();
    }

    /// Moves the camera along the eased move under way, if one is (each frame, before the
    /// view draws); a drag of the view ends it where it is.
    pub(super) fn step_cube_move(&mut self, ctx: &egui::Context) {
        let Some(m) = self.cube_move else {
            return;
        };
        let t = (ctx.input(|i| i.time) - m.start) / m.duration;
        let [yaw, pitch] = super::camera::eased(m.from, m.to, t);
        self.camera.yaw = yaw;
        self.camera.pitch = pitch;
        if t >= 1.0 || !t.is_finite() {
            self.cube_move = None;
        } else {
            ctx.request_repaint();
        }
    }

    /// The box of what is selected: the selected part's, else the selected operation's
    /// toolpath; `None` without a scene or a selection.
    pub fn selection_bounds(&self) -> Option<Bounds> {
        let ViewState::Ready(l) = &self.state else {
            return None;
        };
        if let Some(part) = &self.selection.part {
            return l.parts.iter().find(|p| &p.id == part).map(|p| p.bounds);
        }
        let op = self.selected_op.as_deref()?;
        let path = self.pick_scene()?.toolpath.as_ref()?;
        let tips = path
            .blocks
            .iter()
            .filter(|b| b.op == op)
            .flat_map(|b| {
                let end = b.first.saturating_add(b.count);
                path.points
                    .get(b.first..=end.min(path.points.len().saturating_sub(1)))
                    .unwrap_or(&[])
            })
            .map(|p| p.tip.map(f64::from));
        Bounds::of(tips)
    }

    /// Fits the camera to [`View3d::selection_bounds`], keeping the whole scene between the
    /// near and far planes; nothing without a selection.
    pub fn fit_selection(&mut self) {
        let Some(b) = self.selection_bounds() else {
            return;
        };
        if let ViewState::Ready(l) = &self.state {
            let scene = l.buffers.bounds;
            self.camera.fit(&b, self.aspect);
            self.camera.cover(&scene);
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
