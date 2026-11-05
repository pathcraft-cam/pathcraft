//! What the view draws over the scene for placement (M2b.16, UX-9; review finding V5): a triad
//! in the canvas's top left corner that shows which way the frame's X, Y and Z point however
//! the view is turned, and the shell's notices (D59) as tinted outlines with a short label.
//! The coordinate origin itself, with its arrows at the workpiece frame's zero, is M2b.10's
//! (`View3d::origin_axes`).

use super::ORIGIN_COLORS;
use super::View3d;
use super::ViewState;
use super::scene::Bounds;
use egui::Ui;

/// A notice the shell shows on the scene: the box to outline (in the scene's frame) and its
/// label beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewNotice {
    pub bounds: Bounds,
    pub label: String,
}

/// How long the triad's arrows are at most, and how far its centre is from the canvas's
/// corner, points.
pub const TRIAD_ARROW: f32 = 22.0;
pub const TRIAD_MARGIN: f32 = 34.0;

/// The square the corner triad takes in the top left corner of `canvas`, its letters
/// included: what is drawn over the canvas (the selection mode's banner, M2d.1) keeps out of
/// it.
pub fn triad_rect(canvas: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(canvas.left_top(), egui::Vec2::splat(2.0 * TRIAD_MARGIN))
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
        let c = rect.left_top() + egui::vec2(TRIAD_MARGIN, TRIAD_MARGIN);
        let (r, u, _) = self.camera.basis();
        let ends = [0, 1, 2].map(|i| {
            let v = egui::vec2(r[i] as f32, -(u[i] as f32)) * TRIAD_ARROW;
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
        painter.circle_filled(
            c,
            TRIAD_ARROW + 10.0,
            crate::theme::color::RIBBON.gamma_multiply(0.6),
        );
        for ((end, color), name) in ends.into_iter().zip(ORIGIN_COLORS).zip(["X", "Y", "Z"]) {
            let Some(end) = end else { continue };
            painter.arrow(c, end - c, egui::Stroke::new(1.5, color));
            painter.text(
                end + (end - c).normalized() * 7.0,
                egui::Align2::CENTER_CENTER,
                name,
                font.clone(),
                color,
            );
        }
    }
}
