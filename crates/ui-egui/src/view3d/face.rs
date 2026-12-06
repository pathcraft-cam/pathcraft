//! Picking a facet of a part for *Lay flat* (M2e.6, M2g.7, `crate::lay_flat`): while the
//! shell's mode is on ([`View3d::set_laying`]), the view offers the facets of the part's convex
//! hull that it rests on stably, the pointer picks one of them instead of what [`super::pick`]
//! picks, and a click is kept for the shell ([`View3d::take_face_click`]), which turns that
//! facet down with one `part.transform`. The view's own selection, the playback and the hover of
//! [`super::pick`] stay as they were; a drag still orbits and pans.
//!
//! Source: the facets and the resting test are `pathcraft_mesh::hull` (quickhull, its
//! `//! Source:` note), on the part's mesh as the scene gives it; the pointer's ray meets a
//! facet's plane where `n · (o + t d) = offset` (Shirley and Marschner, *Fundamentals of
//! Computer Graphics*, 3rd ed., §4.4.2), and the point is on the facet when it lies inside each
//! edge of its convex outline.
//!
//! **The facets offered.** Worked out once per part and scene ([`View3d::laying_rests`]): the
//! hull's triangles merged within [`RestOptions::default`]'s angle, and of those the facets
//! where the part's centre of mass (the volume centroid of a closed mesh, the area centroid of
//! an open one) projects inside with the margin, largest first. A flat part, one whose hull
//! cannot be built, has more than [`POINT_BUDGET`] points or its hull more than [`HULL_BUDGET`]
//! corners, or one the scene has no mesh of
//! yet offers none and says why ([`View3d::laying_problem`]); when the centre is the area
//! centroid, an estimate, the banner says so and why ([`View3d::laying_estimate`]). Each offered facet
//! facing the eye is filled lightly in the accent; the one under the pointer strongly, with a
//! label at the pointer. A facet bridging a hollow (the hull across an L's notch) is drawn where
//! the hull is, beside the part's own faces.
//!
//! **The pick.** The facet whose outline the ray enters the hull through; a convex hull has one,
//! facing the eye. Another part nearer to the eye along the ray hides it ([`FacePick::OtherPart`]).
//! A ray that meets the part but no offered facet is [`FacePick::NotOffered`] (it would not rest
//! there). While *Part* is unticked, or the part is hidden with the eye on its row (M2g.2),
//! nothing of it is drawn to click, so nothing is picked ([`FacePick::Hidden`]); another part
//! hidden so hides nothing.
//!
//! **Precision.** The scene's points are `f32` and in the workpiece frame of the setup shown, so
//! a normal is good to about 1e-7. A component below [`SNAP`] is set to zero: a facet along the
//! frame's axes comes out exactly on an axis, and the engine's turn is then an exact quarter or
//! half turn (`part.transform`'s `lay_flat`).
//!
//! Rule 7: the normal is a direction in the frame of the scene, which the shell passes on as
//! the frame of the step; nothing here assumes a tool axis.

use super::View3d;
use super::camera::Camera;
use crate::theme;
use egui::Ui;
use pathcraft_mesh::hull::MassCentre;
use pathcraft_mesh::hull::RestOptions;
use pathcraft_mesh::hull::Rests;
use pathcraft_mesh::hull::rest_facets;

type V3 = [f64; 3];

/// A normal's component smaller than this is zero (see the module docs).
pub const SNAP: f64 = 1e-6;
/// Most corners of a part's convex hull worked out (on the UI thread, once per scene): about
/// a second for the hull and its facets on a desktop; a larger hull offers no facet and says so.
pub const HULL_BUDGET: usize = 100_000;
/// Most points of a part the hull is built from (on the UI thread): a million take about 0.7 s
/// in a release build; more offers no facet and says so.
pub const POINT_BUDGET: usize = 1_000_000;

/// A facet of the part being laid flat.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceHit {
    pub part: String,
    /// The facet, by its rank among the offered ones (0: the largest).
    pub facet: usize,
    /// The facet's outward normal, unit, in the scene's frame ([`SNAP`] applied).
    pub normal: V3,
    /// Where the ray meets it (scene frame, mm).
    pub point: V3,
}

/// What lies under the pointer while a part is laid flat.
#[derive(Debug, Clone, PartialEq)]
pub enum FacePick {
    /// An offered facet of the part.
    Face(FaceHit),
    /// The part, where no offered facet is: it would not rest on that side.
    NotOffered,
    /// Another part, nearer to the eye there.
    OtherPart(String),
    /// No part.
    Nothing,
    /// The parts are not drawn (*Part* is unticked).
    Hidden,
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

/// The facets offered for a part, for the scene of one generation.
#[derive(Debug, Clone, PartialEq)]
struct Offer {
    generation: u64,
    rests: Result<Rests, String>,
}

/// The part whose facets are picked ([`View3d::set_laying`]), the facets it offers, what the
/// pointer is over and the click the shell has not taken yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Laying {
    pub part: String,
    offer: Option<Offer>,
    hover: Option<FacePick>,
    key: Option<Key>,
    clicked: Option<FacePick>,
}

impl Laying {
    fn new(part: String) -> Laying {
        Laying {
            part,
            offer: None,
            hover: None,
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

/// `n` with its components below [`SNAP`] set to zero, unit again.
pub fn snapped(n: V3) -> Option<V3> {
    unit(n.map(|x| if x.abs() < SNAP { 0.0 } else { x }))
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
            Some("This facet lies down already".to_owned())
        }
        FacePick::Face(f) => Some(format!(
            "Click to lay this facet down (it faces {})",
            direction_words(f.normal)
        )),
        FacePick::NotOffered => Some(format!("{part} would not rest on this side")),
        FacePick::OtherPart(other) => Some(format!("Part {other}: click a face of {part}")),
        FacePick::Nothing | FacePick::Hidden => None,
    }
}

impl View3d {
    /// The part whose facets a click lays flat (M2e.6), set by the shell every frame from its
    /// mode; `None` ends it. While it is set the pointer picks facets of that part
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

    /// The facets the part being laid flat rests on, largest first, worked out on the first
    /// call for the scene shown (see the module docs); why there are none when its hull or
    /// centre cannot be found. `None` when no part is laid flat or the scene has no mesh for it.
    pub fn laying_rests(&mut self) -> Option<&Result<Rests, String>> {
        let generation = self.generation;
        let part = self.laying.as_ref()?.part.clone();
        let fresh = self
            .laying
            .as_ref()
            .and_then(|l| l.offer.as_ref())
            .is_some_and(|o| o.generation == generation);
        if !fresh {
            let mesh = self.pick.as_ref()?.solid_mesh(&part)?;
            let opts = RestOptions {
                max_hull_vertices: HULL_BUDGET,
                max_points: POINT_BUDGET,
                ..RestOptions::default()
            };
            let rests = rest_facets(mesh, &opts).map_err(|e| e.to_string());
            if let Some(l) = self.laying.as_mut() {
                l.offer = Some(Offer { generation, rests });
            }
        }
        self.laying
            .as_ref()
            .and_then(|l| l.offer.as_ref())
            .map(|o| &o.rests)
    }

    /// Why the part being laid flat offers no facet: the 3D view has no mesh of it, its hull or
    /// centre cannot be found, or none holds its centre. For the shell's banner.
    pub fn laying_problem(&mut self) -> Option<String> {
        let part = self.laying.as_ref()?.part.clone();
        match self.laying_rests() {
            None => Some(format!(
                "No facet to lay down: the 3D view has no mesh of {part} (yet)"
            )),
            Some(Err(why)) => Some(format!("No facet to lay down: {why}")),
            Some(Ok(r)) if r.offered.is_empty() => {
                Some("No facet of the part's hull holds its centre of mass".to_owned())
            }
            Some(Ok(_)) => None,
        }
    }

    /// When the facets offered rest on an estimate of the centre of mass (the surface's area
    /// centroid) and why, for the shell's banner.
    pub fn laying_estimate(&mut self) -> Option<String> {
        match self.laying_rests()? {
            Ok(Rests {
                centre: MassCentre::Area(_, why),
                ..
            }) => Some(format!(
                "Centre of mass estimated from the surface: {why}; check the part rests as shown"
            )),
            _ => None,
        }
    }

    /// How many facets the part being laid flat offers (the UI tests' view of the highlight).
    pub fn offered_facets(&mut self) -> usize {
        match self.laying_rests() {
            Some(Ok(r)) => r.offered.len(),
            _ => 0,
        }
    }

    /// The offered facet under the pointer last frame, by rank.
    pub fn lit_facet(&self) -> Option<usize> {
        match self.face_hovered()? {
            FacePick::Face(f) => Some(f.facet),
            _ => None,
        }
    }

    /// The offered facet of rank `facet`: its snapped normal and its centroid (scene frame).
    pub fn offered_facet(&mut self, facet: usize) -> Option<(V3, V3)> {
        let f = &self
            .laying_rests()?
            .as_ref()
            .ok()?
            .offered
            .get(facet)?
            .facet;
        let n = snapped([f.normal.x, f.normal.y, f.normal.z])?;
        Some((n, [f.centroid.x, f.centroid.y, f.centroid.z]))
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
        let ray = camera.ray(ndc, aspect);
        // A part hidden with the eye on its row (M2g.2) hides nothing behind it.
        let hidden = &self.hidden_parts;
        let solid = self
            .pick
            .as_mut()
            .and_then(|s| s.solid_at(&camera, aspect, ndc, hidden));
        let solid_t = solid
            .as_ref()
            .map(|h| dot(sub(h.point, ray.origin), ray.dir));
        let facet = match self.laying_rests() {
            Some(Ok(r)) => facet_hit(r, ray.origin, ray.dir),
            _ => None,
        };
        match (facet, solid) {
            (Some((_, t, _)), Some(h)) if h.part != part && solid_t.is_some_and(|s| s < t) => {
                FacePick::OtherPart(h.part)
            }
            (Some((facet, _, point)), _) => {
                let normal = self
                    .laying_rests()
                    .and_then(|r| r.as_ref().ok())
                    .and_then(|r| r.offered.get(facet))
                    .and_then(|f| {
                        let n = f.facet.normal;
                        snapped([n.x, n.y, n.z])
                    });
                match normal {
                    Some(normal) => FacePick::Face(FaceHit {
                        part: part.to_owned(),
                        facet,
                        normal,
                        point,
                    }),
                    None => FacePick::Nothing,
                }
            }
            (None, Some(h)) if h.part == part => FacePick::NotOffered,
            (None, Some(h)) => FacePick::OtherPart(h.part),
            (None, None) => FacePick::Nothing,
        }
    }

    /// Hover and click while a part is laid flat; a drag (orbit, pan) picks nothing. Over the
    /// canvas the pointer is a crosshair, a hand over an offered facet.
    pub(super) fn laying_picks(&mut self, ui: &Ui, response: &egui::Response, rect: egui::Rect) {
        let Some(part) = self.laying.as_ref().map(|l| l.part.clone()) else {
            return;
        };
        self.hover = None;
        self.hover_key = None;
        // The facets, for the paint after.
        self.laying_rests();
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
            if let Some(l) = self.laying.as_mut() {
                l.hover = pick;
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

    /// The offered facets facing the eye filled lightly in the accent, the one under the
    /// pointer strongly, and the words at the pointer.
    pub(super) fn paint_laying(&self, ui: &Ui, painter: &egui::Painter, rect: egui::Rect) {
        let lit = self.lit_facet();
        let (_, _, eye) = self.camera.basis();
        // Worked out by the pick before ([`View3d::laying_picks`]), for this scene.
        let offer = self
            .laying
            .as_ref()
            .and_then(|l| l.offer.as_ref())
            .filter(|o| o.generation == self.generation);
        let outlines: Vec<(bool, Vec<V3>)> = match offer.map(|o| &o.rests) {
            Some(Ok(r)) => r
                .offered
                .iter()
                .enumerate()
                .filter(|(_, f)| {
                    let n = f.facet.normal;
                    dot([n.x, n.y, n.z], eye) > 0.0
                })
                .map(|(i, f)| {
                    let o = f.facet.outline.iter().map(|p| [p.x, p.y, p.z]).collect();
                    (lit == Some(i), o)
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut mesh = egui::Mesh::default();
        let mut edges = Vec::new();
        for (on, outline) in &outlines {
            let fill = theme::color::ACCENT_HIGHLIGHT.gamma_multiply(if *on { 0.55 } else { 0.18 });
            let pts: Vec<egui::Pos2> = outline
                .iter()
                .filter_map(|&p| self.to_canvas(rect, p))
                .collect();
            if pts.len() != outline.len() || pts.len() < 3 {
                continue;
            }
            // A convex outline: a fan from its first corner.
            let first = mesh.vertices.len() as u32;
            for p in &pts {
                mesh.colored_vertex(*p, fill);
            }
            for k in 1..pts.len() as u32 - 1 {
                mesh.add_triangle(first, first + k, first + k + 1);
            }
            let width = if *on { 2.0 } else { 1.0 };
            edges.push(egui::Shape::closed_line(
                pts,
                egui::Stroke::new(width, theme::color::ACCENT_STROKE),
            ));
        }
        painter.add(egui::Shape::mesh(mesh));
        painter.extend(edges);
        let Some(l) = &self.laying else { return };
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
}

/// The offered facet the ray `origin + t · dir` enters the hull through: its rank, `t` and the
/// point. Only a facet facing against the ray can be entered; a point within a hair of an
/// edge counts as inside.
fn facet_hit(r: &Rests, origin: V3, dir: V3) -> Option<(usize, f64, V3)> {
    let mut best: Option<(usize, f64, V3)> = None;
    for (i, f) in r.offered.iter().enumerate() {
        let f = &f.facet;
        let n = [f.normal.x, f.normal.y, f.normal.z];
        let denom = dot(n, dir);
        if denom.is_nan() || denom >= 0.0 {
            continue;
        }
        let t = (f.offset - dot(n, origin)) / denom;
        if !t.is_finite() || t < 0.0 {
            continue;
        }
        let p = [0, 1, 2].map(|k| origin[k] + dir[k] * t);
        let len = f.outline.len();
        let size = f.area.max(0.0).sqrt();
        let inside = (0..len).all(|k| {
            let (Some(a), Some(b)) = (f.outline.get(k), f.outline.get((k + 1) % len)) else {
                return false;
            };
            let (a, b) = ([a.x, a.y, a.z], [b.x, b.y, b.z]);
            let Some(inward) = unit(cross(n, sub(b, a))) else {
                return true;
            };
            dot(inward, sub(p, a)) >= -1e-9 * (1.0 + size)
        });
        if inside && best.is_none_or(|(_, bt, _)| t < bt) {
            best = Some((i, t, p));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a scene there is no mesh to find facets on, and the banner says so.
    #[test]
    fn no_mesh_is_said() {
        let mut v = View3d::new();
        assert_eq!(v.laying_problem(), None);
        v.set_laying(Some("bracket".to_owned()));
        assert_eq!(
            v.laying_problem().as_deref(),
            Some("No facet to lay down: the 3D view has no mesh of bracket (yet)")
        );
        assert_eq!(v.laying_estimate(), None);
        assert_eq!(v.offered_facets(), 0);
    }

    #[test]
    fn normals_snap_to_an_axis() {
        // A normal a hair off the axis (f32 noise) comes out on it, exactly.
        assert_eq!(snapped([1e-9, 0.0, 1.0]), Some([0.0, 0.0, 1.0]));
        // A slanted one keeps its direction.
        let r = std::f64::consts::FRAC_1_SQRT_2;
        assert_eq!(snapped([r, 0.0, -r]), Some([r, 0.0, -r]));
        assert_eq!(snapped([0.0; 3]), None);
        assert_eq!(snapped([f64::NAN; 3]), None);
    }

    /// The ray enters a cube's hull through the facet facing it, at the point it meets; a ray
    /// beside the cube or along a facet's plane meets none.
    #[test]
    fn a_ray_enters_through_one_facet() {
        let cube = pathcraft_mesh::Mesh::new(
            (0..8)
                .map(|k| {
                    let b = |i: usize| if k & (1 << i) != 0 { 10.0 } else { 0.0 };
                    pathcraft_geom::Vec3::new(b(0), b(1), b(2))
                })
                .collect(),
            vec![
                [0, 2, 3],
                [0, 3, 1],
                [4, 5, 7],
                [4, 7, 6],
                [0, 1, 5],
                [0, 5, 4],
                [2, 6, 7],
                [2, 7, 3],
                [0, 4, 6],
                [0, 6, 2],
                [1, 3, 7],
                [1, 7, 5],
            ],
        )
        .unwrap();
        let r = rest_facets(&cube, &RestOptions::default()).unwrap();
        assert_eq!(r.offered.len(), 6);
        let (i, t, p) = facet_hit(&r, [3.0, 4.0, 50.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(r.offered[i].facet.normal.z, 1.0);
        assert_eq!((t, p), (40.0, [3.0, 4.0, 10.0]));
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let (i, _, _) = facet_hit(&r, [-20.0, 5.0, 25.0], [s, 0.0, -s]).unwrap();
        assert_eq!(r.offered[i].facet.normal.x, -1.0);
        assert_eq!(facet_hit(&r, [30.0, 4.0, 50.0], [0.0, 0.0, -1.0]), None);
        assert_eq!(facet_hit(&r, [3.0, 4.0, 10.0], [1.0, 0.0, 0.0]), None);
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
                facet: 0,
                normal,
                point: [0.0; 3],
            })
        };
        assert_eq!(
            hover_words(&face([0.0, 0.0, -1.0]), "block").as_deref(),
            Some("This facet lies down already")
        );
        assert_eq!(
            hover_words(&face([1.0, 0.0, 0.0]), "block").as_deref(),
            Some("Click to lay this facet down (it faces +X)")
        );
        assert_eq!(
            hover_words(&FacePick::OtherPart("lid".into()), "block").as_deref(),
            Some("Part lid: click a face of block")
        );
        assert_eq!(
            hover_words(&FacePick::NotOffered, "block").as_deref(),
            Some("block would not rest on this side")
        );
        assert_eq!(hover_words(&FacePick::Nothing, "block"), None);
    }
}
