//! Picking a face of a part for *Lay flat* (M2e.6, `crate::lay_flat`): while the shell's mode
//! is on ([`View3d::set_laying`]), the pointer picks a face of the mode's part instead of what
//! [`super::pick`] picks, the face under it is filled in the accent with a label that says what a
//! click does, and a click is kept for the shell ([`View3d::take_face_click`]), which turns that
//! face down with one `part.transform`. The view's own selection, the playback and the hover of
//! [`super::pick`] stay as they were; a drag still orbits and pans.
//!
//! Source: the ray through the pointer and its nearest hit on the parts' triangles are
//! [`super::pick`]'s (`PickScene::solid_at`); a triangle's normal is the cross product of two of
//! its edges (Shirley and Marschner, *Fundamentals of Computer Graphics*, 3rd ed., §2.7.1).
//!
//! **The face.** The triangle the ray meets first among all the parts drawn; when it belongs to
//! another part, or nothing is hit, no face is picked ([`FacePick`] says which). Its normal is
//! turned to face the eye: a closed solid is seen from outside, so the side the viewer sees is
//! the outward one, whatever order the file gives a triangle's corners in. The face that lights
//! up is every triangle of the part in that plane with the same normal: what lies on the table
//! once the face is turned down (two coplanar faces both do). While *Part* is unticked, or the
//! part is hidden with the eye on its row (M2g.2), nothing of it is drawn to click, so nothing
//! is picked ([`FacePick::Hidden`]).
//!
//! **Precision.** The scene's points are `f32` and in the workpiece frame of the setup shown, so
//! a normal is good to about 1e-7. A component below [`SNAP`] is set to zero: a face along the
//! frame's axes comes out exactly on an axis, and the engine's turn is then an exact quarter or
//! half turn (`part.transform`'s `lay_flat`). [`PLANE_COS`] and the plane's distance only decide
//! which triangles light up; they change no number sent.
//!
//! Rule 7: the normal is a direction in the frame of the scene, which the shell passes on as
//! the frame of the step; nothing here assumes a tool axis.

use super::View3d;
use super::camera::Camera;
use crate::theme;
use egui::Ui;

type V3 = [f64; 3];

/// A normal's component smaller than this is zero (see the module docs).
pub const SNAP: f64 = 1e-6;
/// Triangles whose normals have at least this cosine with the face's light up with it.
pub const PLANE_COS: f64 = 1.0 - 1e-8;
/// Most triangles of a face filled; a larger face is filled with every k-th one (it is a
/// highlight, the face itself is unchanged).
pub const MAX_FACE: usize = 20_000;

/// A face of the part being laid flat.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceHit {
    pub part: String,
    /// The triangle hit, by its index in the part's mesh as the scene gave it.
    pub triangle: usize,
    /// The face's outward normal, unit, in the scene's frame ([`SNAP`] applied).
    pub normal: V3,
    /// The point hit (scene frame, mm).
    pub point: V3,
}

/// What lies under the pointer while a part is laid flat.
#[derive(Debug, Clone, PartialEq)]
pub enum FacePick {
    /// A face of the part.
    Face(FaceHit),
    /// Another part, nearer to the eye there.
    OtherPart(String),
    /// No part.
    Nothing,
    /// The parts are not drawn (*Part* is unticked).
    Hidden,
}

/// The face under the pointer and the triangles that light up with it.
#[derive(Debug, Clone, PartialEq)]
struct Lit {
    hit: FaceHit,
    /// Every triangle in the face's plane, by index, ascending.
    triangles: Vec<usize>,
    /// The corners of those drawn (at most [`MAX_FACE`]).
    drawn: Vec<[V3; 3]>,
}

/// What the hover was computed for: it is computed again only when one of these changes.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    pos: egui::Pos2,
    rect: egui::Rect,
    camera: Camera,
    generation: u64,
    show_part: bool,
}

/// The part whose faces are picked ([`View3d::set_laying`]), what the pointer is over and the
/// click the shell has not taken yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Laying {
    pub part: String,
    hover: Option<FacePick>,
    lit: Option<Lit>,
    key: Option<Key>,
    clicked: Option<FacePick>,
}

impl Laying {
    fn new(part: String) -> Laying {
        Laying {
            part,
            hover: None,
            lit: None,
            key: None,
            clicked: None,
        }
    }
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: V3) -> Option<V3> {
    let len = dot(v, v).sqrt();
    (len.is_finite() && len > 0.0).then(|| v.map(|x| x / len))
}

/// The unit normal of a triangle by the order of its corners; `None` for one of no area.
pub fn winding_normal(t: &[V3; 3]) -> Option<V3> {
    unit(cross(sub(t[1], t[0]), sub(t[2], t[0])))
}

/// The outward normal of the triangle `t` seen from the eye direction `eye` (towards the
/// viewer): its normal turned to face the eye, components below [`SNAP`] set to zero.
pub fn outward_normal(t: &[V3; 3], eye: V3) -> Option<V3> {
    let n = winding_normal(t)?;
    let n = if dot(n, eye) < 0.0 { n.map(|x| -x) } else { n };
    let snapped = n.map(|x| if x.abs() < SNAP { 0.0 } else { x });
    unit(snapped)
}

/// A direction in words for the face's label: `+X`, `−Z` along an axis, else its components.
pub fn direction_words(n: V3) -> String {
    for (k, name) in ["X", "Y", "Z"].iter().enumerate() {
        let along = (0..3).all(|i| i == k || n[i] == 0.0);
        if along && n[k] > 0.0 {
            return format!("+{name}");
        }
        if along && n[k] < 0.0 {
            return format!("−{name}");
        }
    }
    let c = |x: f64| {
        let s = format!("{x:.3}");
        if s == "-0.000" { "0.000".to_owned() } else { s }
    };
    format!("[{}, {}, {}]", c(n[0]), c(n[1]), c(n[2]))
}

/// The words at the pointer over `pick` (`None`: nothing to say).
pub fn hover_words(pick: &FacePick, part: &str) -> Option<String> {
    match pick {
        FacePick::Face(f) if f.normal == [0.0, 0.0, -1.0] => {
            Some("This face lies down already".to_owned())
        }
        FacePick::Face(f) => Some(format!(
            "Click to lay this face down (it faces {})",
            direction_words(f.normal)
        )),
        FacePick::OtherPart(other) => Some(format!("Part {other}: click a face of {part}")),
        FacePick::Nothing | FacePick::Hidden => None,
    }
}

impl View3d {
    /// The part whose faces a click lays flat (M2e.6), set by the shell every frame from its
    /// mode; `None` ends it. While it is set the pointer picks faces of that part
    /// ([`FacePick`]) and a click goes to the shell alone ([`View3d::take_face_click`]).
    pub fn set_laying(&mut self, part: Option<String>) {
        match (&mut self.laying, part) {
            (Some(l), Some(p)) if l.part == p => {}
            (_, Some(p)) => {
                self.laying = Some(Laying::new(p));
                self.hover = None;
                self.hover_key = None;
            }
            (_, None) => self.laying = None,
        }
    }

    /// The part being laid flat.
    pub fn laying(&self) -> Option<&str> {
        self.laying.as_ref().map(|l| l.part.as_str())
    }

    /// What the pointer was over last frame while a part is laid flat.
    pub fn face_hovered(&self) -> Option<&FacePick> {
        self.laying.as_ref().and_then(|l| l.hover.as_ref())
    }

    /// The last click while a part is laid flat, once.
    pub fn take_face_click(&mut self) -> Option<FacePick> {
        self.laying.as_mut().and_then(|l| l.clicked.take())
    }

    /// What lies under `pos` (points) on the canvas as drawn last frame, for the part being
    /// laid flat; [`FacePick::Nothing`] when no part is laid flat or there is no canvas.
    pub fn face_at(&mut self, pos: egui::Pos2) -> FacePick {
        match (self.rect, self.laying.as_ref()) {
            (Some(rect), Some(l)) => {
                let part = l.part.clone();
                self.face_pick(&part, Self::ndc_of(rect, pos))
            }
            _ => FacePick::Nothing,
        }
    }

    fn face_pick(&mut self, part: &str, ndc: [f64; 2]) -> FacePick {
        if !self.show_part || self.hidden_parts.iter().any(|p| p == part) {
            return FacePick::Hidden;
        }
        let (camera, aspect) = (self.camera, self.aspect);
        let hidden = &self.hidden_parts;
        let Some(hit) = self
            .pick
            .as_mut()
            .and_then(|s| s.solid_at(&camera, aspect, ndc, hidden))
        else {
            return FacePick::Nothing;
        };
        if hit.part != part {
            return FacePick::OtherPart(hit.part);
        }
        let (_, _, eye) = camera.basis();
        match outward_normal(&hit.corners, eye) {
            Some(normal) => FacePick::Face(FaceHit {
                part: hit.part,
                triangle: hit.triangle,
                normal,
                point: hit.point,
            }),
            None => FacePick::Nothing,
        }
    }

    /// The triangles that light up with `hit` (see the module docs), from the face lit before
    /// when the hit is one of its triangles.
    fn light(&self, hit: &FaceHit, before: Option<Lit>) -> Option<Lit> {
        if let Some(l) = before
            && l.hit.part == hit.part
            && l.triangles.binary_search(&hit.triangle).is_ok()
        {
            return Some(Lit {
                hit: hit.clone(),
                ..l
            });
        }
        let mesh = self.pick.as_ref()?.solid_mesh(&hit.part)?;
        let corners = |i: usize| mesh.triangle(i).map(|t| t.map(|v| [v.x, v.y, v.z]));
        let own = winding_normal(&corners(hit.triangle)?)?;
        let b = mesh.bbox();
        let size = sub([b.max.x, b.max.y, b.max.z], [b.min.x, b.min.y, b.min.z]);
        let tol = 1e-6 * dot(size, size).sqrt() + 1e-6;
        let mut triangles = Vec::new();
        for i in 0..mesh.triangle_count() {
            let Some(t) = corners(i) else { continue };
            let Some(n) = winding_normal(&t) else {
                continue;
            };
            let level = |p: V3| dot(sub(p, hit.point), own).abs() <= tol;
            if dot(n, own) >= PLANE_COS && t.iter().all(|p| level(*p)) {
                triangles.push(i);
            }
        }
        let step = triangles.len().div_ceil(MAX_FACE).max(1);
        let drawn = triangles
            .iter()
            .step_by(step)
            .filter_map(|&i| corners(i))
            .collect();
        Some(Lit {
            hit: hit.clone(),
            triangles,
            drawn,
        })
    }

    /// Hover and click while a part is laid flat; a drag (orbit, pan) picks nothing. Over the
    /// canvas the pointer is a crosshair, a hand over a face of the part.
    pub(super) fn laying_picks(&mut self, ui: &Ui, response: &egui::Response, rect: egui::Rect) {
        let Some(part) = self.laying.as_ref().map(|l| l.part.clone()) else {
            return;
        };
        self.hover = None;
        self.hover_key = None;
        let dragging = response.dragged() || ui.input(|i| i.pointer.any_down());
        let pos = response
            .hover_pos()
            .filter(|_| response.hovered() && !dragging);
        let key = pos.map(|pos| Key {
            pos,
            rect,
            camera: self.camera,
            generation: self.generation,
            show_part: self.show_part,
        });
        let known = self.laying.as_ref().is_some_and(|l| l.key == key);
        if !known {
            let pick = key
                .as_ref()
                .map(|k| self.face_pick(&part, Self::ndc_of(rect, k.pos)));
            let before = self.laying.as_mut().and_then(|l| l.lit.take());
            let lit = match &pick {
                Some(FacePick::Face(hit)) => self.light(hit, before),
                _ => None,
            };
            if let Some(l) = self.laying.as_mut() {
                l.hover = pick;
                l.lit = lit;
                l.key = key;
            }
        }
        if response.hovered() {
            let over_face = matches!(self.face_hovered(), Some(FacePick::Face(_)));
            ui.ctx().set_cursor_icon(if over_face {
                egui::CursorIcon::PointingHand
            } else {
                egui::CursorIcon::Crosshair
            });
        }
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let pick = self.face_pick(&part, Self::ndc_of(rect, at));
            if let Some(l) = self.laying.as_mut() {
                l.clicked = Some(pick);
            }
        }
    }

    /// The face under the pointer filled in the accent, and the words at the pointer.
    pub(super) fn paint_laying(&self, ui: &Ui, painter: &egui::Painter, rect: egui::Rect) {
        let Some(l) = &self.laying else { return };
        if let Some(lit) = &l.lit {
            let fill = theme::color::ACCENT_HIGHLIGHT.gamma_multiply(0.45);
            let mut mesh = egui::Mesh::default();
            for t in &lit.drawn {
                let p = t.map(|c| self.to_canvas(rect, c));
                let [Some(a), Some(b), Some(c)] = p else {
                    continue;
                };
                let i = mesh.vertices.len() as u32;
                for v in [a, b, c] {
                    mesh.colored_vertex(v, fill);
                }
                mesh.add_triangle(i, i + 1, i + 2);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        let words = l.hover.as_ref().and_then(|p| hover_words(p, &l.part));
        if let (Some(text), Some(at)) = (words, ui.input(|i| i.pointer.hover_pos())) {
            let font = egui::FontId::proportional(theme::size::SMALL + 1.0);
            let galley = painter.layout_no_wrap(text, font, theme::color::HEADING);
            let pos = at + egui::vec2(14.0, 10.0);
            let frame = egui::Rect::from_min_size(pos, galley.size()).expand(4.0);
            painter.rect_filled(frame, 3.0, theme::color::RIBBON);
            painter.galley(pos, galley, theme::color::HEADING);
        }
    }

    /// How many triangles light up with the face under the pointer (the UI tests' view of the
    /// highlight).
    pub fn lit_triangles(&self) -> usize {
        self.laying
            .as_ref()
            .and_then(|l| l.lit.as_ref())
            .map_or(0, |l| l.triangles.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outward_normal_faces_the_eye_and_snaps_to_an_axis() {
        // A top face wound clockwise seen from above: its winding normal points down.
        let t = [[0.0, 0.0, 5.0], [0.0, 1.0, 5.0], [1.0, 0.0, 5.0]];
        assert_eq!(winding_normal(&t), Some([0.0, 0.0, -1.0]));
        assert_eq!(outward_normal(&t, [0.3, 0.2, 0.9]), Some([0.0, 0.0, 1.0]));
        // A face a hair off the axis (f32 noise) comes out on it, exactly.
        let t = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1e-9, 0.0, 1.0]];
        assert_eq!(outward_normal(&t, [1.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0]));
        // A slanted face keeps its direction.
        let t = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 1.0]];
        let n = outward_normal(&t, [1.0, 0.0, 0.0]).unwrap();
        let r = std::f64::consts::FRAC_1_SQRT_2;
        assert!((n[0] - r).abs() < 1e-15 && n[1] == 0.0 && (n[2] + r).abs() < 1e-15);
        // No area, no normal.
        let t = [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [2.0, 2.0, 2.0]];
        assert_eq!(outward_normal(&t, [0.0, 0.0, 1.0]), None);
        assert_eq!(winding_normal(&[[f64::NAN; 3]; 3]), None);
    }

    #[test]
    fn directions_read_in_words() {
        assert_eq!(direction_words([1.0, 0.0, 0.0]), "+X");
        assert_eq!(direction_words([0.0, -1.0, 0.0]), "−Y");
        assert_eq!(direction_words([0.0, 0.0, -1.0]), "−Z");
        assert_eq!(direction_words([0.6, 0.0, -0.8]), "[0.600, 0.000, -0.800]");
        let face = |normal| {
            FacePick::Face(FaceHit {
                part: "block".into(),
                triangle: 0,
                normal,
                point: [0.0; 3],
            })
        };
        assert_eq!(
            hover_words(&face([0.0, 0.0, -1.0]), "block").as_deref(),
            Some("This face lies down already")
        );
        assert_eq!(
            hover_words(&face([1.0, 0.0, 0.0]), "block").as_deref(),
            Some("Click to lay this face down (it faces +X)")
        );
        assert_eq!(
            hover_words(&FacePick::OtherPart("lid".into()), "block").as_deref(),
            Some("Part lid: click a face of block")
        );
        assert_eq!(hover_words(&FacePick::Nothing, "block"), None);
    }
}
