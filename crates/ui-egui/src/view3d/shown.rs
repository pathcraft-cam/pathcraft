//! Curves of a drawing that a message is about, and places on them, shown on the scene: the
//! closed curves that cross or touch (`crossing_curves`, issue 467) drawn in the error's
//! colour with a mark at every place they meet.
//!
//! What is shown stays until the scene loads again (the job changed, so the curves' indices
//! may count something else) or another message's curves take its place.

use super::Picked;
use super::View3d;
use super::ViewState;
use super::scene::Bounds;

/// Most curves and places drawn: what a message can list is far below it, and a list from a
/// control client is cut here.
pub const MAX_SHOWN: usize = 256;

/// Curves of a drawing and places on them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShownCurves {
    /// The drawing's part id; the scene's only drawing when `None`.
    pub part: Option<String>,
    /// Indices over every curve of the drawing, as the scene counts them.
    pub curves: Vec<usize>,
    /// Points in the scene's frame (the setup's workpiece frame), mm.
    pub points: Vec<[f64; 3]>,
}

impl View3d {
    /// Shows `what` on the loaded scene and moves the view to it: centred on its first place
    /// (the first curve's start without one), zoomed in to at most a quarter of the scene's
    /// size, the orientation kept. Returns false, and changes nothing, when no scene is
    /// loaded, when the scene has no such drawing, or when nothing of `what` is in it (no
    /// finite point and no curve of the drawing).
    pub fn show_curves(&mut self, what: ShownCurves) -> bool {
        if !matches!(self.state, ViewState::Ready(_)) {
            return false;
        }
        let Some(scene) = &self.pick else {
            return false;
        };
        let part = match &what.part {
            Some(id) => scene.drawing(id).map(|d| d.id.clone()),
            None => scene.only_drawing().map(|d| d.id.clone()),
        };
        let mut curves: Vec<usize> = Vec::new();
        let mut bounds: Option<Bounds> = None;
        let mut start = None;
        let mut include = |p: [f64; 3]| match bounds.as_mut() {
            Some(b) => b.include(p),
            None => bounds = Some(Bounds::point(p)),
        };
        if let Some(part) = &part {
            for &curve in what.curves.iter().take(MAX_SHOWN) {
                let outline = scene.outline(&Picked::Contour {
                    part: part.clone(),
                    curve,
                });
                if outline.is_empty() || curves.contains(&curve) {
                    continue;
                }
                start = start.or(outline.first().map(|c| c[0]));
                for [a, b] in outline {
                    include(a);
                    include(b);
                }
                curves.push(curve);
            }
        }
        let points: Vec<[f64; 3]> = what
            .points
            .iter()
            .filter(|p| p.iter().all(|c| c.is_finite()))
            .take(MAX_SHOWN)
            .copied()
            .collect();
        for p in &points {
            include(*p);
        }
        let Some(at) = points.first().copied().or(start) else {
            return false;
        };
        if !self.look_at(at) {
            return false;
        }
        // The first place is marked as every place is, not by the ring of a located point.
        self.marker = None;
        if let Some(b) = bounds {
            self.camera.cover(&b);
        }
        self.shown = Some(ShownCurves {
            part,
            curves,
            points,
        });
        true
    }

    /// What [`View3d::show_curves`] shows, as it is drawn: the curves the scene has, the finite
    /// points.
    pub fn shown_curves(&self) -> Option<&ShownCurves> {
        self.shown.as_ref()
    }

    /// Shows no message's curves any more.
    pub fn clear_shown_curves(&mut self) {
        self.shown = None;
    }

    /// The shown curves over the scene, in the error's colour, and a cross in a ring at each
    /// place.
    pub(super) fn paint_shown(&self, ui: &egui::Ui, rect: egui::Rect) {
        let (Some(shown), Some(scene)) = (&self.shown, &self.pick) else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect);
        let color = crate::theme::color::ERROR;
        if let Some(part) = &shown.part {
            let stroke = egui::Stroke::new(3.0, color);
            for &curve in &shown.curves {
                let contour = Picked::Contour {
                    part: part.clone(),
                    curve,
                };
                for [a, b] in scene.outline(&contour) {
                    if let (Some(a), Some(b)) = (self.to_canvas(rect, a), self.to_canvas(rect, b)) {
                        painter.line_segment([a, b], stroke);
                    }
                }
            }
        }
        let halo = egui::Stroke::new(4.0, crate::theme::color::APP);
        let ring = egui::Stroke::new(2.0, color);
        for p in &shown.points {
            let Some(at) = self.to_canvas(rect, *p) else {
                continue;
            };
            let r = 8.0;
            painter.circle_stroke(at, r, halo);
            painter.circle_stroke(at, r, ring);
            let d = r * 0.5;
            for (a, b) in [
                (egui::vec2(-d, -d), egui::vec2(d, d)),
                (egui::vec2(-d, d), egui::vec2(d, -d)),
            ] {
                painter.line_segment([at + a, at + b], ring);
            }
        }
    }
}
