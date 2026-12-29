//! The handles of *Move / turn* (M2e.7, `crate::move_turn`): while the shell's mode is on
//! ([`View3d::set_moving`]), three arrows along the X, Y and Z axes of the frame the view shows
//! and three rings about them are drawn at the part's centre, a constant size on screen
//! whatever the zoom, in the colours of the coordinate origin's arrows
//! ([`super::ORIGIN_COLORS`]). The pointer over one highlights it; a drag that starts on one
//! moves along it or turns about it, and is kept for the shell ([`View3d::take_handle_drag`]),
//! which snaps it and draws the part where it would go: a translucent ghost
//! ([`MoveSpec::ghost`]), the real part staying put. A drag elsewhere orbits and pans as
//! always; a click picks nothing.
//!
//! Source: the projection of a direction to the screen and back along it (an orthographic
//! camera maps a vector linearly: Shirley and Marschner, *Fundamentals of Computer Graphics*,
//! 3rd ed., §7.1); the distance from a point to a segment (ibid. §2.5); the angle swept about a
//! point from `atan2` of the pointer's positions (ibid. §2.3); an axis seen end-on or a ring
//! seen edge-on cannot be dragged well and is hidden, as the transform handles of 3D editors
//! commonly do.
//!
//! **Screen space.** [`layout`] and [`hit`] are pure: the handles as points on the canvas, and
//! which one lies under a point (the nearest within [`HIT`] points; an arrow before a ring at
//! the same distance). An arrow is foreshortened as its axis is; a ring is the circle in the
//! plane of the other two axes, drawn as the ellipse it projects to.
//!
//! **What a drag reports.** A move: the distance along the axis in mm whose screen image is the
//! pointer's travel projected on the arrow ([`move_amount`]). A turn: the angle the pointer has
//! swept about the centre, in degrees, counter-clockwise looking against the axis (the
//! right-hand rule of `part.transform`), summed frame by frame so a drag can turn more than half
//! a turn ([`turn_delta`]). Holding Ctrl (⌘ on a Mac) marks the drag `free`: the shell does not
//! snap it.
//!
//! Rule 7: the axes are the scene's own, the selected setup's workpiece frame (or the job
//! frame of a job without a setup); nothing here assumes a tool axis.

use super::View3d;
use super::ViewState;
use crate::theme;
use egui::Pos2;
use egui::Ui;
use egui::Vec2;
use pathcraft_engine::transform::Affine;
use pathcraft_geom::m;

type V3 = [f64; 3];

/// Where an arrow starts and ends, points from the centre (before foreshortening).
pub const ARROW_FROM: f32 = 18.0;
pub const ARROW_TO: f32 = 90.0;
/// A ring's radius, points.
pub const RING: f32 = 62.0;
/// How near the pointer must be to a handle to hover or grab it, points.
pub const HIT: f32 = 7.0;
/// An arrow shown shorter than this share of its length (its axis nearly end-on), or a ring
/// flatter than this (its axis nearly across the view), is hidden.
pub const MIN_SHOWN: f32 = 0.2;
/// Points along a ring.
pub const RING_SAMPLES: usize = 64;
/// Most triangles of the ghost drawn; a larger part is drawn with every k-th one.
pub const MAX_GHOST: usize = 20_000;
/// The ghost's opacity.
pub const GHOST_ALPHA: f32 = 0.35;
/// Nearer than this to the centre, points, the pointer's angle about it is not read.
const MIN_TURN_RADIUS: f32 = 4.0;

/// A handle: an arrow along an axis (0, 1, 2: X, Y, Z) or a ring about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Handle {
    Move(usize),
    Turn(usize),
}

impl Handle {
    pub const ALL: [Handle; 6] = [
        Handle::Move(0),
        Handle::Move(1),
        Handle::Move(2),
        Handle::Turn(0),
        Handle::Turn(1),
        Handle::Turn(2),
    ];

    pub fn axis(self) -> usize {
        match self {
            Handle::Move(k) | Handle::Turn(k) => k,
        }
    }

    /// Its place in [`Handle::ALL`] (and in [`MoveSpec::allowed`]).
    pub fn index(self) -> usize {
        match self {
            Handle::Move(k) => k.min(2),
            Handle::Turn(k) => 3 + k.min(2),
        }
    }

    /// In words, for the pointer's label and the banner.
    pub fn words(self) -> String {
        let a = axis_name(self.axis());
        match self {
            Handle::Move(_) => format!("Drag to move along {a}"),
            Handle::Turn(_) => format!("Drag to turn about {a}"),
        }
    }
}

/// `X`, `Y` or `Z`.
pub fn axis_name(k: usize) -> &'static str {
    match k {
        0 => "X",
        1 => "Y",
        _ => "Z",
    }
}

/// The handles as drawn on the canvas, points.
#[derive(Debug, Clone, PartialEq)]
pub struct Gizmo {
    pub centre: Pos2,
    /// Each axis's arrow, from its start to its tip; `None` when hidden or not allowed.
    pub arrows: [Option<[Pos2; 2]>; 3],
    /// Each axis's ring as a closed polyline; empty when hidden or not allowed.
    pub rings: [Vec<Pos2>; 3],
    /// The screen image of a step of `mm_per_point` mm along each axis (length at most 1).
    pub unit: [Vec2; 3],
    /// Each axis's component towards the eye: positive when it points at the viewer.
    pub facing: [f64; 3],
    /// mm per point on the view plane.
    pub mm_per_point: f64,
}

/// The handles about the scene point `centre` with the projection `project` (scene frame, mm,
/// to canvas points), for a view looking from `eye` (unit, towards the viewer) at
/// `mm_per_point`; `allowed` (in [`Handle::ALL`]'s order) leaves out the handles the part cannot
/// take. `None` when the centre does not project or the scale is not a positive number.
pub fn layout(
    project: impl Fn(V3) -> Option<Pos2>,
    centre: V3,
    eye: V3,
    mm_per_point: f64,
    allowed: [bool; 6],
) -> Option<Gizmo> {
    if !(mm_per_point.is_finite() && mm_per_point > 0.0) {
        return None;
    }
    let c = project(centre)?;
    let s = mm_per_point * 100.0;
    let mut unit = [Vec2::ZERO; 3];
    for (k, u) in unit.iter_mut().enumerate() {
        let mut p = centre;
        p[k] += s;
        *u = (project(p)? - c) / 100.0;
    }
    let arrows = [0, 1, 2].map(|k| {
        let u = unit[k];
        (allowed[k] && u.length() >= MIN_SHOWN && u.length().is_finite())
            .then(|| [c + u * ARROW_FROM, c + u * ARROW_TO])
    });
    let rings = [0, 1, 2].map(|k| {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        if !allowed[3 + k] || eye[k].abs() < f64::from(MIN_SHOWN) {
            return Vec::new();
        }
        (0..RING_SAMPLES)
            .map(|n| {
                let t = 2.0 * m::PI * n as f64 / RING_SAMPLES as f64;
                let (a, b) = (m::cos(t) as f32, m::sin(t) as f32);
                c + (unit[i] * a + unit[j] * b) * RING
            })
            .collect()
    });
    Some(Gizmo {
        centre: c,
        arrows,
        rings,
        unit,
        facing: eye,
        mm_per_point,
    })
}

/// The distance from `p` to the segment `a`–`b`.
pub fn to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// The handle under `p`: the nearest within [`HIT`] points; an arrow before a ring at the same
/// distance. `None` for a point that is not finite.
pub fn hit(g: &Gizmo, p: Pos2) -> Option<Handle> {
    if !(p.x.is_finite() && p.y.is_finite()) {
        return None;
    }
    let mut best: Option<(f32, Handle)> = None;
    let mut consider = |d: f32, h: Handle| {
        if d <= HIT && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, h));
        }
    };
    for (k, a) in g.arrows.iter().enumerate() {
        if let Some([from, to]) = a {
            consider(to_segment(p, *from, *to), Handle::Move(k));
        }
    }
    for (k, ring) in g.rings.iter().enumerate() {
        let n = ring.len();
        let d = (0..n)
            .filter_map(|i| Some(to_segment(p, *ring.get(i)?, *ring.get((i + 1) % n)?)))
            .fold(f32::INFINITY, f32::min);
        consider(d, Handle::Turn(k));
    }
    best.map(|(_, h)| h)
}

/// The move along axis `k` in mm that a drag of the pointer from `from` to `to` makes: its
/// travel projected on the arrow, at the arrow's scale. `None` for an axis seen end-on.
pub fn move_amount(g: &Gizmo, k: usize, from: Pos2, to: Pos2) -> Option<f64> {
    let u = *g.unit.get(k)?;
    let len2 = u.length_sq();
    if !(len2 >= MIN_SHOWN * MIN_SHOWN && len2.is_finite()) {
        return None;
    }
    let along = f64::from((to - from).dot(u)) / f64::from(len2);
    let mm = along * g.mm_per_point;
    mm.is_finite().then_some(mm)
}

/// The turn about axis `k` in degrees, counter-clockwise looking against it, that the pointer
/// makes going from `from` to `to` about the centre: the smaller of the two ways round. `None`
/// for a point at the centre or a ring seen edge-on.
pub fn turn_delta(g: &Gizmo, k: usize, from: Pos2, to: Pos2) -> Option<f64> {
    let facing = *g.facing.get(k)?;
    if facing.abs() < f64::from(MIN_SHOWN) {
        return None;
    }
    let (a, b) = (from - g.centre, to - g.centre);
    if a.length() < MIN_TURN_RADIUS || b.length() < MIN_TURN_RADIUS {
        return None;
    }
    // Angles counter-clockwise on screen: the canvas's y runs down.
    let angle = |v: Vec2| m::atan2(-f64::from(v.y), f64::from(v.x));
    let mut d = angle(b) - angle(a);
    if d > m::PI {
        d -= 2.0 * m::PI;
    } else if d <= -m::PI {
        d += 2.0 * m::PI;
    }
    let deg = d * 180.0 / m::PI * facing.signum();
    deg.is_finite().then_some(deg)
}

/// What the shell sets every frame while a part is moved and turned (M2e.7).
#[derive(Debug, Clone, PartialEq)]
pub struct MoveSpec {
    /// The part.
    pub part: String,
    /// Where the handles are drawn (scene frame, mm): the point turns keep, moved as far as the
    /// part is.
    pub centre: V3,
    /// Which handles the part can take, in [`Handle::ALL`]'s order (a drawing only turns about
    /// Z, `crate::move_turn`).
    pub allowed: [bool; 6],
    /// Where the part would go, as a map of the scene frame for drawing the ghost; `None` draws
    /// none. Display only: the shell sends steps, which the engine works out.
    pub ghost: Option<Affine>,
    /// The stock's plane a move snaps to, drawn while it does.
    pub snap: Option<SnapMark>,
}

/// The dashed info-blue line of a stock outline that is not the job's yet (a plane a move snaps
/// to, a stock as edited): its width, dash and gap, points.
pub(super) const DASH: (f32, f32, f32) = (1.5, 6.0, 4.0);

/// A plane of the stock a move snaps to: normal to axis `axis` at `at` (scene frame, mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapMark {
    pub axis: usize,
    pub at: f64,
}

/// A drag of a handle, as far as it has got (raw: the shell snaps it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandleDrag {
    pub handle: Handle,
    /// mm along the axis (a move) or degrees about it (a turn), since the drag started.
    pub amount: f64,
    /// Ctrl (⌘ on a Mac) is held: no snapping.
    pub free: bool,
    /// The button was let go: the drag is over.
    pub done: bool,
}

/// A handle held down.
#[derive(Debug, Clone, PartialEq)]
struct Grab {
    handle: Handle,
    /// Where the press was.
    from: Pos2,
    /// The pointer last frame, and the turn swept so far.
    last: Pos2,
    degrees: f64,
}

/// The mode's spec and what the pointer does with the handles.
#[derive(Debug, Clone, PartialEq)]
pub struct Moving {
    pub spec: MoveSpec,
    gizmo: Option<Gizmo>,
    hover: Option<Handle>,
    grab: Option<Grab>,
    /// The button went down this press and where it went down was looked at.
    pressed: bool,
    report: Option<HandleDrag>,
}

impl Moving {
    fn new(spec: MoveSpec) -> Moving {
        Moving {
            spec,
            gizmo: None,
            hover: None,
            grab: None,
            pressed: false,
            report: None,
        }
    }
}

impl View3d {
    /// The part being moved and turned (M2e.7), set by the shell every frame from its mode;
    /// `None` ends it. While it is set the handles are drawn and the pointer drags them; a
    /// click picks nothing.
    pub fn set_moving(&mut self, spec: Option<MoveSpec>) {
        match (&mut self.moving, spec) {
            (Some(m), Some(s)) if m.spec.part == s.part => m.spec = s,
            (_, Some(s)) => {
                self.moving = Some(Moving::new(s));
                self.hover = None;
                self.hover_key = None;
            }
            (_, None) => self.moving = None,
        }
    }

    /// What the shell set while a part is moved and turned.
    pub fn moving(&self) -> Option<&MoveSpec> {
        self.moving.as_ref().map(|m| &m.spec)
    }

    /// The handles as drawn last frame.
    pub fn handles(&self) -> Option<&Gizmo> {
        self.moving.as_ref().and_then(|m| m.gizmo.as_ref())
    }

    /// The handle under the pointer last frame.
    pub fn handle_hovered(&self) -> Option<Handle> {
        self.moving.as_ref().and_then(|m| m.hover)
    }

    /// The handle being dragged.
    pub fn handle_grabbed(&self) -> Option<Handle> {
        self.moving
            .as_ref()
            .and_then(|m| m.grab.as_ref().map(|g| g.handle))
    }

    /// The drag of a handle as it stands this frame, once.
    pub fn take_handle_drag(&mut self) -> Option<HandleDrag> {
        self.moving.as_mut().and_then(|m| m.report.take())
    }

    /// mm per point on the view plane of the canvas drawn last frame.
    pub fn mm_per_point(&self) -> Option<f64> {
        let h = self.rect?.height();
        (h > 0.0).then(|| 2.0 * self.camera.half_height / f64::from(h))
    }

    /// The handles laid out for this frame, and a press, drag or release of one. `true` while
    /// a handle is held: the camera does not orbit or pan with that drag.
    pub(super) fn moving_input(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        rect: egui::Rect,
    ) -> bool {
        let Some(spec) = self.moving.as_ref().map(|m| m.spec.clone()) else {
            return false;
        };
        let mpp = 2.0 * self.camera.half_height / f64::from(rect.height().max(1.0));
        let (_, _, eye) = self.camera.basis();
        let gizmo = layout(
            |p| self.to_canvas(rect, p),
            spec.centre,
            eye,
            mpp,
            spec.allowed,
        );
        let (down, press, latest, free) = ui.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.press_origin(),
                i.pointer.latest_pos(),
                i.modifiers.command,
            )
        });
        let Some(m) = self.moving.as_mut() else {
            return false;
        };
        m.gizmo = gizmo;
        let Some(g) = m.gizmo.as_ref() else {
            m.grab = None;
            return false;
        };
        if m.grab.is_none() && down && !m.pressed && response.is_pointer_button_down_on() {
            m.pressed = true;
            if let Some(at) = press
                && let Some(handle) = hit(g, at)
            {
                m.grab = Some(Grab {
                    handle,
                    from: at,
                    last: at,
                    degrees: 0.0,
                });
            }
        }
        if !down {
            m.pressed = false;
        }
        let Some(grab) = m.grab.as_mut() else {
            return false;
        };
        let to = latest.unwrap_or(grab.last);
        let amount = match grab.handle {
            Handle::Move(k) => move_amount(g, k, grab.from, to),
            Handle::Turn(k) => {
                if let Some(d) = turn_delta(g, k, grab.last, to) {
                    grab.degrees += d;
                    grab.last = to;
                }
                Some(grab.degrees)
            }
        };
        let handle = grab.handle;
        if let Some(amount) = amount {
            m.report = Some(HandleDrag {
                handle,
                amount,
                free,
                done: !down,
            });
        } else if !down {
            m.report = Some(HandleDrag {
                handle,
                amount: 0.0,
                free,
                done: true,
            });
        }
        if !down {
            m.grab = None;
        }
        true
    }

    /// The handle under the pointer, and the pointer's shape: a hand over a handle, a closed
    /// hand while one is held.
    pub(super) fn moving_picks(&mut self, ui: &Ui, response: &egui::Response) {
        self.hover = None;
        self.hover_key = None;
        let Some(m) = self.moving.as_mut() else {
            return;
        };
        let pos = response.hover_pos().filter(|_| response.hovered());
        m.hover = match (&m.grab, &m.gizmo, pos) {
            (Some(g), _, _) => Some(g.handle),
            (None, Some(g), Some(p)) if !ui.input(|i| i.pointer.any_down()) => hit(g, p),
            _ => None,
        };
        if m.grab.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if m.hover.is_some() && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }

    /// The ghost of the part where it would go, the stock's plane a move snaps to, and the
    /// handles over them, the one under the pointer or held brighter and wider.
    pub(super) fn paint_moving(&self, ui: &Ui, painter: &egui::Painter, rect: egui::Rect) {
        let Some(m) = &self.moving else { return };
        if let Some(t) = &m.spec.ghost {
            self.paint_ghost(painter, rect, &m.spec.part, t);
        }
        if let Some(s) = m.spec.snap {
            self.paint_snap(painter, rect, s);
        }
        let Some(g) = &m.gizmo else { return };
        let lit = m.grab.as_ref().map(|g| g.handle).or(m.hover);
        let stroke = |h: Handle, color: egui::Color32| {
            if lit == Some(h) {
                egui::Stroke::new(4.0, color.lerp_to_gamma(egui::Color32::WHITE, 0.4))
            } else {
                egui::Stroke::new(2.5, color)
            }
        };
        for (k, ring) in g.rings.iter().enumerate() {
            if ring.is_empty() {
                continue;
            }
            let color = super::ORIGIN_COLORS[k.min(2)];
            painter.add(egui::Shape::closed_line(
                ring.clone(),
                stroke(Handle::Turn(k), color),
            ));
        }
        for (k, a) in g.arrows.iter().enumerate() {
            let Some([from, to]) = *a else { continue };
            let color = super::ORIGIN_COLORS[k.min(2)];
            let s = stroke(Handle::Move(k), color);
            painter.line_segment([from, to], s);
            // The head: a filled triangle at the tip.
            let dir = (to - from).normalized();
            let side = egui::vec2(-dir.y, dir.x);
            let w = s.width + 3.5;
            let base = to - dir * (w * 2.2);
            painter.add(egui::Shape::convex_polygon(
                vec![to + dir * 2.0, base + side * w, base - side * w],
                s.color,
                egui::Stroke::NONE,
            ));
        }
        painter.circle(
            g.centre,
            3.5,
            theme::color::HEADING,
            egui::Stroke::new(1.0, theme::color::APP),
        );
        let words = m.hover.filter(|_| m.grab.is_none()).map(Handle::words);
        if let (Some(text), Some(at)) = (words, ui.input(|i| i.pointer.hover_pos())) {
            let font = egui::FontId::proportional(theme::size::SMALL + 1.0);
            let galley = painter.layout_no_wrap(text, font, theme::color::HEADING);
            let pos = at + egui::vec2(14.0, 10.0);
            let frame = egui::Rect::from_min_size(pos, galley.size()).expand(4.0);
            painter.rect_filled(frame, 3.0, theme::color::RIBBON);
            painter.galley(pos, galley, theme::color::HEADING);
        }
    }

    /// The part mapped by `t`, translucent in the accent: a solid's faces towards the eye,
    /// shaded by how squarely they face it, or a drawing's chords.
    fn paint_ghost(&self, painter: &egui::Painter, rect: egui::Rect, part: &str, t: &Affine) {
        let Some(scene) = &self.pick else { return };
        let map = |p: V3| -> V3 {
            [0, 1, 2].map(|i| (0..3).map(|k| t[i][k] * p[k]).sum::<f64>() + t[i][3])
        };
        let base = theme::color::ACCENT_HIGHLIGHT;
        if let Some(mesh) = scene.solid_mesh(part) {
            let (_, _, eye) = self.camera.basis();
            let n = mesh.triangle_count();
            let step = n.div_ceil(MAX_GHOST).max(1);
            let mut out = egui::Mesh::default();
            for i in (0..n).step_by(step) {
                let Some(tri) = mesh.triangle(i) else {
                    continue;
                };
                let c = tri.map(|v| map([v.x, v.y, v.z]));
                let Some(normal) = super::face::winding_normal(&c) else {
                    continue;
                };
                let facing = normal[0] * eye[0] + normal[1] * eye[1] + normal[2] * eye[2];
                if facing <= 0.0 {
                    continue;
                }
                let [Some(a), Some(b), Some(d)] = c.map(|p| self.to_canvas(rect, p)) else {
                    continue;
                };
                let Ok(at) = u32::try_from(out.vertices.len()) else {
                    break;
                };
                let alpha = GHOST_ALPHA * (0.45 + 0.55 * facing as f32);
                let fill = base.gamma_multiply(alpha);
                for v in [a, b, d] {
                    out.colored_vertex(v, fill);
                }
                out.add_triangle(at, at + 1, at + 2);
            }
            painter.add(egui::Shape::mesh(out));
        } else if let Some(d) = scene.drawing(part) {
            let stroke = egui::Stroke::new(1.5, base.gamma_multiply(0.8));
            let step = d.lines.len().div_ceil(MAX_GHOST).max(1);
            for [a, b] in d.lines.iter().step_by(step) {
                let a = map(a.map(f64::from));
                let b = map(b.map(f64::from));
                if let (Some(a), Some(b)) = (self.to_canvas(rect, a), self.to_canvas(rect, b)) {
                    painter.line_segment([a, b], stroke);
                }
            }
        }
    }

    /// The stock's section at the plane a move snaps to, dashed in the info blue.
    fn paint_snap(&self, painter: &egui::Painter, rect: egui::Rect, s: SnapMark) {
        let ViewState::Ready(l) = &self.state else {
            return;
        };
        let Some(stock) = l.stock else { return };
        let k = s.axis.min(2);
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        let corner = |a: f64, b: f64| {
            let mut p = [0.0; 3];
            p[k] = s.at;
            p[i] = a;
            p[j] = b;
            self.to_canvas(rect, p)
        };
        let pts = [
            corner(stock.min[i], stock.min[j]),
            corner(stock.max[i], stock.min[j]),
            corner(stock.max[i], stock.max[j]),
            corner(stock.min[i], stock.max[j]),
        ];
        let [Some(a), Some(b), Some(c), Some(d)] = pts else {
            return;
        };
        let (width, dash, gap) = DASH;
        let stroke = egui::Stroke::new(width, theme::color::INFO);
        painter.add(egui::Shape::dashed_line(
            &[a, b, c, d, a],
            stroke,
            dash,
            gap,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; 6] = [true; 6];

    /// A view from straight above, 0.5 mm per point, the scene's zero at (400, 300): +X to the
    /// right, +Y up the screen.
    fn top(p: V3) -> Option<Pos2> {
        Some(egui::pos2(
            400.0 + 2.0 * p[0] as f32,
            300.0 - 2.0 * p[1] as f32,
        ))
    }

    #[test]
    fn from_above_the_z_arrow_and_the_x_and_y_rings_are_hidden() {
        let g = layout(top, [0.0; 3], [0.0, 0.0, 1.0], 0.5, ALL).unwrap();
        assert_eq!(g.centre, egui::pos2(400.0, 300.0));
        assert_eq!(
            g.arrows[0],
            Some([egui::pos2(418.0, 300.0), egui::pos2(490.0, 300.0)])
        );
        assert_eq!(
            g.arrows[1],
            Some([egui::pos2(400.0, 282.0), egui::pos2(400.0, 210.0)])
        );
        assert_eq!(g.arrows[2], None, "Z is seen end-on");
        assert!(g.rings[0].is_empty() && g.rings[1].is_empty());
        assert_eq!(g.rings[2].len(), RING_SAMPLES);
        for p in &g.rings[2] {
            assert!(((*p - g.centre).length() - RING).abs() < 1e-3);
        }
        // Not allowed: not drawn.
        let no_x = [false, true, true, true, true, true];
        let g = layout(top, [0.0; 3], [0.0, 0.0, 1.0], 0.5, no_x).unwrap();
        assert_eq!(g.arrows[0], None);
        assert!(g.arrows[1].is_some());
        // No scale, or a centre that does not project: nothing.
        assert!(layout(top, [0.0; 3], [0.0, 0.0, 1.0], 0.0, ALL).is_none());
        assert!(layout(|_| None, [0.0; 3], [0.0, 0.0, 1.0], 0.5, ALL).is_none());
    }

    #[test]
    fn the_hit_test_finds_the_nearest_handle_within_reach() {
        let g = layout(top, [0.0; 3], [0.0, 0.0, 1.0], 0.5, ALL).unwrap();
        let c = g.centre;
        // On the X arrow, a little off it, and past its tip.
        assert_eq!(hit(&g, c + egui::vec2(40.0, 0.0)), Some(Handle::Move(0)));
        assert_eq!(hit(&g, c + egui::vec2(40.0, 6.0)), Some(Handle::Move(0)));
        assert_eq!(hit(&g, c + egui::vec2(40.0, 9.0)), None);
        assert_eq!(hit(&g, c + egui::vec2(96.0, 0.0)), Some(Handle::Move(0)));
        assert_eq!(hit(&g, c + egui::vec2(99.0, 0.0)), None);
        // Up the screen is +Y.
        assert_eq!(hit(&g, c + egui::vec2(0.0, -50.0)), Some(Handle::Move(1)));
        // The Z ring, away from the arrows; the centre and the space between are nothing.
        let diag = std::f32::consts::FRAC_1_SQRT_2 * RING;
        assert_eq!(
            hit(&g, c + egui::vec2(-diag, diag + 3.0)),
            Some(Handle::Turn(2))
        );
        assert_eq!(hit(&g, c), None);
        assert_eq!(hit(&g, c + egui::vec2(-30.0, 30.0)), None);
        // Where the ring crosses an arrow, the nearer wins; at the same distance, the arrow.
        assert_eq!(hit(&g, c + egui::vec2(RING, 0.0)), Some(Handle::Move(0)));
        assert_eq!(
            hit(&g, c + egui::vec2(RING + 1.0, 5.0)),
            Some(Handle::Turn(2))
        );
        assert_eq!(hit(&g, egui::pos2(f32::NAN, 0.0)), None);
    }

    #[test]
    fn a_drag_reads_as_mm_along_the_arrow_and_degrees_about_the_ring() {
        let g = layout(top, [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.5, ALL).unwrap();
        let c = g.centre;
        // 40 points to the right is 20 mm along X; across the arrow is nothing.
        let mm = move_amount(&g, 0, c, c + egui::vec2(40.0, 7.0)).unwrap();
        assert!((mm - 20.0).abs() < 1e-9, "{mm}");
        let mm = move_amount(&g, 1, c, c + egui::vec2(0.0, 30.0)).unwrap();
        assert!((mm + 15.0).abs() < 1e-9, "{mm}");
        assert_eq!(move_amount(&g, 2, c, c + egui::vec2(10.0, 0.0)), None);
        // A quarter turn counter-clockwise on screen, seen from above, is +90° about Z.
        let a = c + egui::vec2(RING, 0.0);
        let b = c + egui::vec2(0.0, -RING);
        let d = turn_delta(&g, 2, a, b).unwrap();
        assert!((d - 90.0).abs() < 1e-9, "{d}");
        // Seen from below, the same sweep is −90°.
        let mut under = g.clone();
        under.facing = [0.0, 0.0, -1.0];
        let d = turn_delta(&under, 2, a, b).unwrap();
        assert!((d + 90.0).abs() < 1e-9, "{d}");
        // The shorter way round; at the centre nothing.
        let d = turn_delta(
            &g,
            2,
            c + egui::vec2(-RING, 1.0),
            c + egui::vec2(-RING, -1.0),
        );
        assert!(d.unwrap().abs() < 2.0);
        assert_eq!(turn_delta(&g, 2, c, b), None);
        // A ring seen edge-on reads nothing.
        assert_eq!(turn_delta(&g, 0, a, b), None);
    }
}
