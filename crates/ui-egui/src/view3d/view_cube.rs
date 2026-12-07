//! The view cube (M2g.11; the owner, 2026-12-06): a small cube in the canvas's top left corner,
//! turned as the camera is, whose 6 faces, 12 edges and 8 corners each look from there. The
//! triad of M2b.16 is part of it: the workpiece frame's X, Y and Z arrows start at its centre,
//! under it, so they come out of its faces.
//!
//! The cube is the workpiece frame's (AGENTS.md rule 7): a target's direction is a sum of the
//! frame's ±X, ±Y and ±Z, never the machine's axes, and nothing assumes which way is up beyond
//! the camera's own Z up (the owner: no roll). Its faces are named in words, as the keys and
//! the views were (*Top*, *Front*, *Right*); the +Y face is *Rear*, since *Back* is playback's
//! step back. An edge or a corner joins its faces' words, Z first, then Y, then X: *Top front*,
//! *Bottom rear left*. The top front right corner is *Iso*, the view of that name and key.
//!
//! Everything here is pure geometry on the camera's basis, so it is tested without drawing:
//! [`Target::all`], [`CubeGeometry::hit`] (which target a point of the canvas is on) and
//! [`CubeGeometry::anchor`] (a point on a target, where the tests click it). The view draws it
//! and handles the clicks (`View3d::cube_ui`).
//!
//! Source: the orthographic projection of the 3D view's camera (`camera.rs`, Shirley and
//! Marschner, *Fundamentals of Computer Graphics*, 3rd ed., §7.1); back-face culling by the sign
//! of a face normal against the view direction (ibid. §8.2.5); the point of a parallelogram by
//! solving its two edge vectors as a 2 × 2 linear system (Cramer's rule). The picture is
//! PathCraft's own, drawn with egui shapes (AGENTS.md rule 8).

use super::camera::Camera;
use egui::Pos2;
use egui::Vec2;

/// The side of the cube's square in the canvas's corner at most, points: the cube, the arrows
/// and their letters fit in it. A smaller canvas has a smaller cube ([`side`]).
pub const SQUARE: f32 = 128.0;
/// The least side of the square, points.
pub const SQUARE_MIN: f32 = 64.0;
/// The cube's edge in the largest square, points; it scales with the square.
pub const EDGE: f32 = 44.0;
/// How long the axis arrows are, from the cube's centre, in the largest square, points.
pub const ARROW: f32 = 54.0;
/// The least edge the faces' words are drawn on, points: below it they would not fit.
const WORD_EDGE: f32 = 38.0;

/// The side of the cube's square on `canvas`: two fifths of its smaller side, within
/// [`SQUARE_MIN`]…[`SQUARE`], so that a small canvas (the least window's) keeps room for its
/// banners and its scene.
pub fn side(canvas: egui::Rect) -> f32 {
    let s = canvas.width().min(canvas.height()) * 0.4;
    if s.is_finite() {
        s.clamp(SQUARE_MIN, SQUARE)
    } else {
        SQUARE
    }
}
/// How far into a face its edges' and corners' bands reach, as a fraction of the cube's edge
/// (about 10 points at [`EDGE`]): a point that close to a face's border picks the edge, near two of
/// them the corner.
const BAND: f32 = 0.24;
/// A face is drawn and picked while it faces the camera at least this much (the cosine of
/// the angle between its normal and the direction to the eye).
const FACING: f64 = 0.05;
/// A face's word is drawn while it faces the camera at least this much (turned away less than
/// about 70°), so it never shows squashed.
const WORD_FACING: f64 = 0.34;

/// A face, edge or corner of the cube: the direction it looks from, each component −1, 0 or 1
/// along the workpiece frame's X, Y and Z, not all 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Target(pub [i8; 3]);

impl Target {
    /// The 26 targets: the faces, then the edges, then the corners.
    pub fn all() -> Vec<Target> {
        let mut all = Vec::with_capacity(26);
        for n in 1..=3 {
            for x in -1i8..=1 {
                for y in -1i8..=1 {
                    for z in -1i8..=1 {
                        let t = [x, y, z];
                        if t.iter().filter(|c| **c != 0).count() == n {
                            all.push(Target(t));
                        }
                    }
                }
            }
        }
        all
    }

    /// How many axes it has: 1 for a face, 2 for an edge, 3 for a corner.
    pub fn order(self) -> usize {
        self.0.iter().filter(|c| **c != 0).count()
    }

    /// The unit direction from the cube's centre towards it, in the workpiece frame: the
    /// direction the camera looks from.
    pub fn dir(self) -> [f64; 3] {
        let v = self.0.map(f64::from);
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1.0);
        v.map(|c| c / n)
    }

    /// Its accessibility name, which tests and agents click it by: the words of its faces,
    /// Z first, then Y, then X (*Top*, *Top front*, *Bottom rear left*); *Iso* for the top front
    /// right corner, the view of that name.
    pub fn name(self) -> String {
        if self.0 == [1, -1, 1] {
            return ISO.to_owned();
        }
        let [x, y, z] = self.0;
        let words: Vec<&str> = [
            match z {
                1 => Some("top"),
                -1 => Some("bottom"),
                _ => None,
            },
            match y {
                -1 => Some("front"),
                1 => Some("rear"),
                _ => None,
            },
            match x {
                -1 => Some("left"),
                1 => Some("right"),
                _ => None,
            },
        ]
        .into_iter()
        .flatten()
        .collect();
        let text = words.join(" ");
        let mut chars = text.chars();
        match chars.next() {
            Some(c) => c.to_uppercase().chain(chars).collect(),
            None => text,
        }
    }

    /// What it does, for its tooltip and accessibility description: the view and the axes it
    /// looks from.
    pub fn about(self) -> String {
        let axes: Vec<String> = ["X", "Y", "Z"]
            .iter()
            .zip(self.0)
            .filter(|(_, c)| *c != 0)
            .map(|(a, c)| format!("{}{a}", if c > 0 { "+" } else { "−" }))
            .collect();
        let what = match self.order() {
            1 => "face",
            2 => "edge",
            _ => "corner",
        };
        let name = self.name();
        let place = if name == ISO {
            "the top front right corner".to_owned()
        } else {
            format!("the {} {what}", name.to_lowercase())
        };
        format!(
            "{name}: looks at the part from {place} ({}), and fits it",
            axes.join(" ")
        )
    }
}

/// The name of the top front right corner: the isometric view, as its key names it.
pub const ISO: &str = "Iso";

/// The names of the targets the view's row had no button for (the row's *Top*, *Front*,
/// *Right* and *Iso* are the cube's too, M2g.11): `crate::actions` lists them as buttons that
/// run no command, and a test checks them against [`Target::name`].
pub const NEW_NAMES: [&str; 22] = [
    "Bottom",
    "Rear",
    "Left",
    "Bottom front",
    "Bottom rear",
    "Bottom left",
    "Bottom right",
    "Top rear",
    "Top left",
    "Top right",
    "Front left",
    "Front right",
    "Rear left",
    "Rear right",
    "Top front left",
    "Top rear left",
    "Top rear right",
    "Bottom front left",
    "Bottom front right",
    "Bottom rear left",
    "Bottom rear right",
    "Top front",
];

/// The face of `axis` (0 X, 1 Y, 2 Z) on its `sign` side, and its two other axes.
fn face_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// The cube as the camera sees it, centred on `center` in the canvas.
#[derive(Debug, Clone, Copy)]
pub struct CubeGeometry {
    pub center: Pos2,
    /// The cube's edge as drawn, points.
    pub edge: f32,
    /// Screen right, screen up and the direction to the eye, in the workpiece frame.
    basis: ([f64; 3], [f64; 3], [f64; 3]),
}

impl CubeGeometry {
    /// The cube in a square of `side` points ([`side`]) centred on `center`.
    pub fn new(camera: &Camera, center: Pos2, side: f32) -> Self {
        CubeGeometry {
            center,
            edge: EDGE * side / SQUARE,
            basis: camera.basis(),
        }
    }

    /// How long the axis arrows are, points.
    pub fn arrow(&self) -> f32 {
        ARROW * self.edge / EDGE
    }

    /// Where the point `p` of the cube (in edges, the cube spanning −0.5…0.5 along each axis)
    /// is drawn.
    pub fn project(&self, p: [f64; 3]) -> Pos2 {
        let (r, u, _) = self.basis;
        let dot = |a: [f64; 3]| a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
        self.center + Vec2::new(dot(r) as f32, -(dot(u) as f32)) * self.edge
    }

    /// Where the frame's axis `i` (0 X, 1 Y, 2 Z) is drawn on the screen, `len` points long
    /// from the centre: foreshortened as the camera sees it.
    pub fn axis(&self, i: usize, len: f32) -> Vec2 {
        let (r, u, _) = self.basis;
        let (rx, uy) = (
            r.get(i).copied().unwrap_or(0.0),
            u.get(i).copied().unwrap_or(0.0),
        );
        Vec2::new(rx as f32, -(uy as f32)) * len
    }

    /// How much the face of `axis` on its `sign` side faces the camera (its normal against the
    /// direction to the eye, −1…1).
    pub fn facing(&self, axis: usize, sign: i8) -> f64 {
        let (_, _, d) = self.basis;
        d.get(axis).copied().unwrap_or(0.0) * f64::from(sign)
    }

    /// The faces the camera sees, as (axis, sign), the most facing last.
    pub fn visible_faces(&self) -> Vec<(usize, i8)> {
        let mut faces: Vec<(usize, i8)> = (0..3)
            .flat_map(|a| [(a, -1i8), (a, 1i8)])
            .filter(|(a, s)| self.facing(*a, *s) > FACING)
            .collect();
        faces.sort_by(|a, b| self.facing(a.0, a.1).total_cmp(&self.facing(b.0, b.1)));
        faces
    }

    /// The four corners of a face as drawn, in order around it.
    pub fn face_corners(&self, axis: usize, sign: i8) -> [Pos2; 4] {
        let (i, j) = face_axes(axis);
        [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(a, b)| {
            let mut p = [0.0; 3];
            if let Some(c) = p.get_mut(axis) {
                *c = 0.5 * f64::from(sign);
            }
            if let Some(c) = p.get_mut(i) {
                *c = a;
            }
            if let Some(c) = p.get_mut(j) {
                *c = b;
            }
            self.project(p)
        })
    }

    /// The point of the face of `axis` on its `sign` side under `pos`, as its two in-plane
    /// coordinates (each −0.5…0.5 on the face), or `None` off the face.
    fn on_face(&self, axis: usize, sign: i8, pos: Pos2) -> Option<(f32, f32)> {
        let (i, j) = face_axes(axis);
        let mut c = [0.0; 3];
        if let Some(v) = c.get_mut(axis) {
            *v = 0.5 * f64::from(sign);
        }
        let origin = self.project(c);
        let unit = |k: usize| {
            let mut p = c;
            if let Some(v) = p.get_mut(k) {
                *v += 1.0;
            }
            self.project(p) - origin
        };
        let (a, b) = (unit(i), unit(j));
        let det = a.x * b.y - a.y * b.x;
        if det.abs() < 1e-3 {
            return None;
        }
        let q = pos - origin;
        let s = (q.x * b.y - q.y * b.x) / det;
        let t = (a.x * q.y - a.y * q.x) / det;
        (s.abs() <= 0.5 && t.abs() <= 0.5).then_some((s, t))
    }

    /// The target under `pos`, if the point is on the cube: the corner when it is near two of
    /// a face's borders, else the edge when near one, else the face.
    pub fn hit(&self, pos: Pos2) -> Option<Target> {
        let edge = 0.5 - BAND;
        self.visible_faces()
            .into_iter()
            .rev()
            .find_map(|(axis, sign)| {
                let (s, t) = self.on_face(axis, sign, pos)?;
                let (i, j) = face_axes(axis);
                let mut dir = [0i8; 3];
                let band = |v: f32| {
                    if v > edge {
                        1
                    } else if v < -edge {
                        -1
                    } else {
                        0
                    }
                };
                if let Some(c) = dir.get_mut(axis) {
                    *c = sign;
                }
                if let Some(c) = dir.get_mut(i) {
                    *c = band(s);
                }
                if let Some(c) = dir.get_mut(j) {
                    *c = band(t);
                }
                Some(Target(dir))
            })
    }

    /// Whether `target` can be clicked now: one of its faces faces the camera.
    pub fn visible(&self, target: Target) -> bool {
        target
            .0
            .iter()
            .enumerate()
            .any(|(a, s)| *s != 0 && self.facing(a, *s) > FACING)
    }

    /// A point on `target` as drawn: its face's centre, or a point just inside its edge's or
    /// corner's end of the faces it touches, where [`CubeGeometry::hit`] finds it while it is
    /// [`visible`](CubeGeometry::visible).
    pub fn anchor(&self, target: Target) -> Pos2 {
        // On the most facing of its faces: the face's plane, and halfway into the bands of
        // its other axes.
        let face = target
            .0
            .iter()
            .enumerate()
            .filter(|(_, s)| **s != 0)
            .max_by(|a, b| self.facing(a.0, *a.1).total_cmp(&self.facing(b.0, *b.1)))
            .map(|(a, _)| a);
        let inside = 0.5 - f64::from(BAND) * 0.5;
        let p = std::array::from_fn(|k| {
            let c = f64::from(target.0.get(k).copied().unwrap_or(0));
            if Some(k) == face { c * 0.5 } else { c * inside }
        });
        self.project(p)
    }

    /// The two ends of an edge as drawn (`None` for a face or a corner).
    pub fn edge_ends(&self, target: Target) -> Option<[Pos2; 2]> {
        if target.order() != 2 {
            return None;
        }
        let free = target.0.iter().position(|c| *c == 0)?;
        let end = |v: f64| {
            let mut p = target.0.map(|c| f64::from(c) * 0.5);
            if let Some(c) = p.get_mut(free) {
                *c = v;
            }
            self.project(p)
        };
        Some([end(-0.5), end(0.5)])
    }

    /// Whether a face's word is drawn: it faces the camera enough to read.
    pub fn word_shown(&self, axis: usize, sign: i8) -> bool {
        self.edge >= WORD_EDGE && self.facing(axis, sign) > WORD_FACING
    }
}

/// A face's word on the cube, by its axis and side.
pub fn face_word(axis: usize, sign: i8) -> &'static str {
    match (axis, sign > 0) {
        (0, false) => "Left",
        (0, true) => "Right",
        (1, false) => "Front",
        (1, true) => "Rear",
        (_, false) => "Bottom",
        (_, true) => "Top",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view3d::camera::StandardView;

    fn camera(v: StandardView) -> Camera {
        let mut c = Camera::default();
        c.set_view(v);
        c
    }

    #[test]
    fn there_are_26_targets_with_unique_names() {
        let all = Target::all();
        assert_eq!(all.len(), 26);
        let counts = [1, 2, 3].map(|n| all.iter().filter(|t| t.order() == n).count());
        assert_eq!(counts, [6, 12, 8]);
        let mut names: Vec<String> = all.iter().map(|t| t.name()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 26);
        let mut listed: Vec<String> = NEW_NAMES
            .iter()
            .chain(&["Top", "Front", "Right", "Iso"])
            .map(|n| (*n).to_owned())
            .collect();
        listed.sort();
        assert_eq!(listed, names);
        for (t, name) in [
            ([0, 0, 1], "Top"),
            ([0, -1, 0], "Front"),
            ([1, 0, 0], "Right"),
            ([0, 1, 0], "Rear"),
            ([0, -1, 1], "Top front"),
            ([-1, 1, -1], "Bottom rear left"),
            ([1, -1, 1], "Iso"),
        ] {
            assert_eq!(Target(t).name(), name);
        }
        assert_eq!(
            Target([0, -1, 1]).about(),
            "Top front: looks at the part from the top front edge (−Y +Z), and fits it"
        );
        assert!(
            Target([1, -1, 1])
                .about()
                .contains("top front right corner (+X −Y +Z)")
        );
    }

    /// From every view, a target's anchor hits that target while it is visible, and the
    /// centre of the cube hits the most facing face's region.
    #[test]
    fn every_visible_target_is_hit_at_its_anchor() {
        let views = [
            StandardView::Iso,
            StandardView::Top,
            StandardView::Front,
            StandardView::Right,
        ];
        let mut cams: Vec<Camera> = views.iter().map(|v| camera(*v)).collect();
        let mut below = Camera::default();
        below.orbit(300.0, -100.0);
        cams.push(below);
        for cam in cams {
            let g = CubeGeometry::new(&cam, Pos2::new(100.0, 100.0), SQUARE);
            let mut seen = 0;
            for t in Target::all() {
                if g.visible(t) {
                    seen += 1;
                    assert_eq!(g.hit(g.anchor(t)), Some(t), "{} from {:?}", t.name(), cam);
                }
            }
            assert!(seen >= 9, "{seen}");
        }
        // From the iso view three faces show, so 7 of 8 corners, 9 edges and 3 faces: 19.
        let g = CubeGeometry::new(&camera(StandardView::Iso), Pos2::ZERO, SQUARE);
        assert_eq!(
            Target::all().into_iter().filter(|t| g.visible(*t)).count(),
            19
        );
        // Nothing off the cube.
        assert_eq!(g.hit(Pos2::new(EDGE * 2.0, 0.0)), None);
    }

    /// Straight from the top only the top shows: its middle, its borders and its corners.
    #[test]
    fn from_the_top_the_face_s_bands_pick_edges_and_corners() {
        let g = CubeGeometry::new(&camera(StandardView::Top), Pos2::ZERO, SQUARE);
        assert_eq!(g.hit(Pos2::ZERO), Some(Target([0, 0, 1])));
        // Screen right is +X and screen up +Y, so a point near the top right corner of the
        // square is the top rear right corner.
        let e = EDGE * 0.45;
        assert_eq!(g.hit(Pos2::new(e, -e)), Some(Target([1, 1, 1])));
        assert_eq!(g.hit(Pos2::new(0.0, e)), Some(Target([0, -1, 1])));
        assert_eq!(g.hit(Pos2::new(-e, 0.0)), Some(Target([-1, 0, 1])));
        assert!(!g.visible(Target([0, 0, -1])));
        assert_eq!(g.visible_faces(), vec![(2, 1)]);
    }

    #[test]
    fn the_axes_turn_with_the_camera() {
        let g = CubeGeometry::new(&camera(StandardView::Front), Pos2::ZERO, SQUARE);
        let x = g.axis(0, ARROW);
        let z = g.axis(2, ARROW);
        assert!((x.x - ARROW).abs() < 1e-3 && x.y.abs() < 1e-3);
        assert!((z.y + ARROW).abs() < 1e-3);
        assert!(g.axis(1, ARROW).length() < 1e-3);
        assert_eq!(face_word(1, 1), "Rear");
        assert!(g.word_shown(1, -1) && !g.word_shown(2, 1));
        // The least square: the arrows scale with it, the words go.
        let small = CubeGeometry::new(&camera(StandardView::Front), Pos2::ZERO, SQUARE_MIN);
        assert!((small.arrow() - ARROW * SQUARE_MIN / SQUARE).abs() < 1e-3);
        assert!(!small.word_shown(1, -1));
        let rect = |w, h| egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
        assert_eq!(side(rect(1000.0, 800.0)), SQUARE);
        assert_eq!(side(rect(300.0, 185.0)), 74.0);
        assert_eq!(side(rect(100.0, 100.0)), SQUARE_MIN);
        let ends = g.edge_ends(Target([0, -1, 1])).unwrap();
        assert!((ends[0].y - ends[1].y).abs() < 1e-3);
        assert_eq!(g.edge_ends(Target([0, 0, 1])), None);
    }
}
