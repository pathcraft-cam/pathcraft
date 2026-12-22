//! The 3D view's camera: an orthographic orbit camera about a target point, Z up (the workpiece
//! frame's +Z), with fit-to-bounds and the standard views. Pure math, no renderer.
//!
//! Source: the orthographic projection and look-at view matrices of the classic graphics texts
//! (Shirley and Marschner, *Fundamentals of Computer Graphics*, 3rd ed., §7.1–7.2), mapped to
//! the wgpu clip volume (x, y in −1…1, depth in 0…1, WebGPU spec §23.2 "Rasterization").

use super::scene::Bounds;
use pathcraft_geom::m;

/// Closest the camera tilts to straight up or down, rad (89.9°): the basis stays defined.
const MAX_PITCH: f64 = 89.9 * m::PI / 180.0;
/// Smallest and largest half height of the view, mm.
const MIN_HALF_HEIGHT: f64 = 1e-3;
const MAX_HALF_HEIGHT: f64 = 1e7;
/// How much room fit-to-bounds leaves around the bounds.
const FIT_MARGIN: f64 = 1.1;

/// The standard views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardView {
    /// Looking down −Z, +X right, +Y up.
    Top,
    /// Looking along +Y, +X right, +Z up.
    Front,
    /// Looking along −X, +Y right, +Z up.
    Right,
    /// From +X −Y +Z (an isometric view).
    Iso,
}

impl StandardView {
    pub const ALL: [StandardView; 4] = [
        StandardView::Top,
        StandardView::Front,
        StandardView::Right,
        StandardView::Iso,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StandardView::Top => "Top",
            StandardView::Front => "Front",
            StandardView::Right => "Right",
            StandardView::Iso => "Iso",
        }
    }

    /// What the view shows, for its button's tooltip (M2b.21): the axes of the frame the view
    /// draws in (the setup's workpiece frame), not the tool's.
    pub fn tooltip(self) -> &'static str {
        match self {
            StandardView::Top => "Top view: looking down on the X–Y plane",
            StandardView::Front => "Front view: looking at the X–Z plane from the front (−Y)",
            StandardView::Right => "Right view: looking at the Y–Z plane from the right (+X)",
            StandardView::Iso => "Iso view: from above, the front and the right at once",
        }
    }

    /// (yaw, pitch) in degrees.
    fn angles(self) -> (f64, f64) {
        match self {
            StandardView::Top => (-90.0, 90.0),
            StandardView::Front => (-90.0, 0.0),
            StandardView::Right => (0.0, 0.0),
            // atan(1 / √2): the elevation of a cube's diagonal.
            StandardView::Iso => (-45.0, 35.264_389_682_754_654),
        }
    }
}

type V3 = [f64; 3];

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

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add_scaled(a: V3, b: V3, s: f64) -> V3 {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

/// A ray in the workpiece frame: the points `origin + t · dir` for `t ≥ 0`; `dir` is a unit
/// vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: V3,
    pub dir: V3,
}

impl Ray {
    pub fn at(&self, t: f64) -> V3 {
        add_scaled(self.origin, self.dir, t)
    }
}

/// Where an eased turn of the camera is at `t` (0…1) from `from` to `to` (yaw and pitch,
/// rad; M2g.12): smoothstep in time, the yaw the short way round.
pub fn eased(from: [f64; 2], to: [f64; 2], t: f64) -> [f64; 2] {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let s = t * t * (3.0 - 2.0 * t);
    let turn = 2.0 * m::PI;
    let mut dy = (to[0] - from[0]).rem_euclid(turn);
    if dy > m::PI {
        dy -= turn;
    }
    if t >= 1.0 {
        return [to[0], to[1]];
    }
    [from[0] + dy * s, from[1] + (to[1] - from[1]) * s]
}

/// A turn of the whole scene for drawing (M6.17): every point `p` drawn at
/// `rot · (p − point) + point`. Playback of a rotary setup turns the part, its stock, its path and the tool by the
/// rotary joint's angle, so the tool stands as on the machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTurn {
    /// A rotation matrix, rows.
    pub rot: [[f64; 3]; 3],
    pub point: V3,
}

impl SceneTurn {
    /// The turn by `deg` degrees about the line through `point` along the unit vector `dir`
    /// (right-hand rule; Rodrigues' formula).
    pub fn about(point: V3, dir: V3, deg: f64) -> SceneTurn {
        let (s, c) = (m::sin(deg.to_radians()), m::cos(deg.to_radians()));
        let [x, y, z] = dir;
        let k = 1.0 - c;
        SceneTurn {
            rot: [
                [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
                [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
                [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
            ],
            point,
        }
    }

    /// Where `p` is drawn.
    pub fn apply(&self, p: V3) -> V3 {
        let q = self.rotate(sub(p, self.point));
        [
            q[0] + self.point[0],
            q[1] + self.point[1],
            q[2] + self.point[2],
        ]
    }

    fn rotate(&self, v: V3) -> V3 {
        self.rot.map(|row| dot(row, v))
    }

    /// The inverse rotation of `v` (the transpose).
    fn unrotate(&self, v: V3) -> V3 {
        let r = &self.rot;
        [0, 1, 2].map(|i| r[0][i] * v[0] + r[1][i] * v[1] + r[2][i] * v[2])
    }

    /// The point drawn at `p`.
    fn unapply(&self, p: V3) -> V3 {
        let q = self.unrotate(sub(p, self.point));
        [
            q[0] + self.point[0],
            q[1] + self.point[1],
            q[2] + self.point[2],
        ]
    }
}

/// An orthographic orbit camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The point the camera orbits and looks at, mm.
    pub target: V3,
    /// Rotation of the eye about +Z from +X, rad.
    pub yaw: f64,
    /// Elevation of the eye above the XY plane, rad.
    pub pitch: f64,
    /// Half the view's height, mm (the zoom).
    pub half_height: f64,
    /// Radius of what must stay between the near and far planes, about `target`, mm.
    pub depth_radius: f64,
    /// The scene drawn turned (playback of a rotary setup, M6.17); the camera itself, its
    /// target and its moves stay as they are. [`Camera::view_proj`], [`Camera::project`] and
    /// [`Camera::ray`] see the turned scene.
    pub turn: Option<SceneTurn>,
}

impl Default for Camera {
    fn default() -> Self {
        let mut c = Camera {
            target: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            half_height: 50.0,
            depth_radius: 100.0,
            turn: None,
        };
        c.set_view(StandardView::Iso);
        c
    }
}

impl Camera {
    /// Unit vector from the target towards the eye.
    pub fn eye_dir(&self) -> V3 {
        let (cp, sp) = (m::cos(self.pitch), m::sin(self.pitch));
        let (cy, sy) = (m::cos(self.yaw), m::sin(self.yaw));
        [cp * cy, cp * sy, sp]
    }

    /// Screen right, screen up and the eye direction, in the workpiece frame. Right stays
    /// horizontal, so the basis is defined at every pitch.
    pub fn basis(&self) -> (V3, V3, V3) {
        let d = self.eye_dir();
        let r = [-m::sin(self.yaw), m::cos(self.yaw), 0.0];
        let u = cross(d, r);
        (r, u, d)
    }

    /// [`Camera::basis`] and the target as the scene sees them: drawing the turned scene with
    /// the camera is drawing the scene with the camera turned back.
    pub fn view_basis(&self) -> (V3, V3, V3, V3) {
        let (r, u, d) = self.basis();
        match &self.turn {
            None => (r, u, d, self.target),
            Some(t) => (
                t.unrotate(r),
                t.unrotate(u),
                t.unrotate(d),
                t.unapply(self.target),
            ),
        }
    }

    pub fn set_view(&mut self, v: StandardView) {
        let (yaw, pitch) = v.angles();
        self.yaw = yaw * m::PI / 180.0;
        self.pitch = (pitch * m::PI / 180.0).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Looks from `dir` (the direction from the target to the eye, in the workpiece frame, any
    /// length), Z up (M2g.11, the view cube). Straight down or up keeps +X to the right, as the
    /// Top view does. A zero or non-finite `dir` changes nothing.
    pub fn look_from(&mut self, dir: V3) {
        if !dir.iter().all(|c| c.is_finite()) {
            return;
        }
        let flat = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
        if flat == 0.0 && dir[2] == 0.0 {
            return;
        }
        self.yaw = if flat < 1e-12 {
            -m::PI / 2.0
        } else {
            m::atan2(dir[1], dir[0])
        };
        self.pitch = m::atan2(dir[2], flat).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// The yaw and pitch after turning `yaw_deg` about the frame's Z and tilting `pitch_deg`
    /// towards the top (M2g.12, the view cube's arrows): the yaw within one turn, the pitch
    /// within the pitch limit, so a tilt stops at the top or the bottom.
    pub fn turned(&self, yaw_deg: f64, pitch_deg: f64) -> (f64, f64) {
        let yaw = (self.yaw + m::deg_to_rad(yaw_deg)).rem_euclid(2.0 * m::PI);
        let pitch = (self.pitch + m::deg_to_rad(pitch_deg)).clamp(-MAX_PITCH, MAX_PITCH);
        (yaw, pitch)
    }

    /// Centres `b` and zooms so that it fits a viewport of `aspect` (width / height) from any
    /// direction.
    pub fn fit(&mut self, b: &Bounds, aspect: f64) {
        self.target = b.center();
        let r = b.radius().max(MIN_HALF_HEIGHT);
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        self.half_height =
            (r * FIT_MARGIN / aspect.min(1.0)).clamp(MIN_HALF_HEIGHT, MAX_HALF_HEIGHT);
        self.depth_radius = r * 2.0 + 1.0;
    }

    /// Keeps `b` between the near and far planes wherever the target moved.
    pub fn cover(&mut self, b: &Bounds) {
        let off = sub(b.center(), self.target);
        self.depth_radius = dot(off, off).sqrt() + b.radius() * 2.0 + 1.0;
    }

    /// Orbits by a drag of `dx`, `dy` points: a full turn per 720 points sideways.
    pub fn orbit(&mut self, dx: f64, dy: f64) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        let k = m::PI / 360.0;
        self.yaw = (self.yaw - dx * k).rem_euclid(2.0 * m::PI);
        self.pitch = (self.pitch + dy * k).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Moves the target with a drag of `dx`, `dy` points in a viewport `height` points high, so
    /// the scene follows the pointer.
    pub fn pan(&mut self, dx: f64, dy: f64, height: f64) {
        if !(dx.is_finite() && dy.is_finite() && height > 0.0) {
            return;
        }
        let s = 2.0 * self.half_height / height;
        let (r, u, _) = self.basis();
        self.target = add_scaled(add_scaled(self.target, r, -dx * s), u, dy * s);
    }

    /// Zooms by `factor` (< 1 zooms in) about the point under normalised device coordinates
    /// `ndc` (−1…1, +y up), which stays where it is on screen.
    pub fn zoom_at(&mut self, factor: f64, ndc: [f64; 2], aspect: f64) {
        if !(factor.is_finite() && factor > 0.0 && ndc[0].is_finite() && ndc[1].is_finite()) {
            return;
        }
        let new = (self.half_height * factor).clamp(MIN_HALF_HEIGHT, MAX_HALF_HEIGHT);
        let applied = new / self.half_height;
        let (r, u, _) = self.basis();
        let k = 1.0 - applied;
        self.target = add_scaled(
            add_scaled(self.target, r, ndc[0] * self.half_height * aspect * k),
            u,
            ndc[1] * self.half_height * k,
        );
        self.half_height = new;
    }

    /// The view-projection matrix for positions relative to `origin`, column-major (as WGSL's
    /// `mat4x4<f32>` takes it): clip x and y in −1…1, depth 0 (near) to 1 (far). Computed in
    /// `f64` and rounded once, so positions far from the origin keep their precision.
    pub fn view_proj(&self, aspect: f64, origin: V3) -> [[f32; 4]; 4] {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let (r, u, d, target) = self.view_basis();
        let t = sub(target, origin);
        let sx = self.half_height * aspect;
        let sy = self.half_height;
        let rr = self.depth_radius.max(1e-3);
        let rows: [[f64; 4]; 3] = [
            [r[0] / sx, r[1] / sx, r[2] / sx, -dot(r, t) / sx],
            [u[0] / sy, u[1] / sy, u[2] / sy, -dot(u, t) / sy],
            [
                -d[0] / (2.0 * rr),
                -d[1] / (2.0 * rr),
                -d[2] / (2.0 * rr),
                (rr + dot(d, t)) / (2.0 * rr),
            ],
        ];
        let mut cols = [[0f32; 4]; 4];
        for (j, col) in cols.iter_mut().enumerate() {
            for (i, row) in rows.iter().enumerate() {
                if let (Some(c), Some(v)) = (col.get_mut(i), row.get(j)) {
                    *c = *v as f32;
                }
            }
        }
        cols[3][3] = 1.0;
        cols
    }

    /// The ray through normalised device point `ndc` (−1…1, +y up), the inverse of
    /// [`Camera::project`]: orthographic, so it runs along the view direction (away from the
    /// eye, whatever the orientation; nothing assumes −Z), from the near plane. A point on it
    /// projects to `ndc` at every depth.
    pub fn ray(&self, ndc: [f64; 2], aspect: f64) -> Ray {
        let (r, u, d, target) = self.view_basis();
        let on_screen = add_scaled(
            add_scaled(target, r, ndc[0] * self.half_height * aspect),
            u,
            ndc[1] * self.half_height,
        );
        Ray {
            origin: add_scaled(on_screen, d, self.depth_radius.max(1e-3)),
            dir: [-d[0], -d[1], -d[2]],
        }
    }

    /// Where `p` lands: normalised device x and y (−1…1, +y up) and depth (0 near, 1 far).
    pub fn project(&self, p: V3, aspect: f64) -> [f64; 3] {
        let (r, u, d, target) = self.view_basis();
        let q = sub(p, target);
        let rr = self.depth_radius.max(1e-3);
        [
            dot(r, q) / (self.half_height * aspect),
            dot(u, q) / self.half_height,
            (rr - dot(d, q)) / (2.0 * rr),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// Applies a column-major matrix to (p, 1).
    fn apply(mtx: &[[f32; 4]; 4], p: V3) -> [f64; 4] {
        let mut out = [0.0; 4];
        for (i, o) in out.iter_mut().enumerate() {
            *o = (0..3).map(|j| f64::from(mtx[j][i]) * p[j]).sum::<f64>() + f64::from(mtx[3][i]);
        }
        out
    }

    /// The view cube's arrows and its eased moves (M2g.12).
    #[test]
    fn turns_tilts_and_eased_moves() {
        let mut c = Camera::default();
        c.set_view(StandardView::Front);
        let (yaw, pitch) = c.turned(90.0, 0.0);
        let mut r = Camera::default();
        r.set_view(StandardView::Right);
        assert!(close(yaw, r.yaw) && close(pitch, r.pitch));
        // A tilt up from the front looks from the top, and stops there.
        let (_, pitch) = c.turned(0.0, 90.0);
        assert!(close(pitch, MAX_PITCH));
        c.pitch = MAX_PITCH;
        assert!(close(c.turned(0.0, 90.0).1, MAX_PITCH));
        assert!(close(c.turned(0.0, -90.0).1, MAX_PITCH - m::PI / 2.0));
        // The short way round: from 350° to 10° through 0°.
        let (a, b) = (m::deg_to_rad(350.0), m::deg_to_rad(10.0));
        let mid = eased([a, 0.0], [b, 0.2], 0.5);
        assert!(close(mid[0].rem_euclid(2.0 * m::PI), 0.0) || close(mid[0], 2.0 * m::PI));
        assert!(close(mid[1], 0.1));
        assert_eq!(eased([a, 0.0], [b, 0.2], 1.0), [b, 0.2]);
        assert_eq!(eased([a, 0.0], [b, 0.2], 0.0), [a, 0.0]);
        assert_eq!(eased([a, 0.0], [b, 0.2], f64::NAN), [b, 0.2]);
    }

    /// The view cube's directions (M2g.11): `look_from` agrees with the standard views and
    /// looks along any direction, straight down and up within the pitch limit.
    #[test]
    fn look_from_matches_the_standard_views() {
        for (v, dir) in [
            (StandardView::Top, [0.0, 0.0, 1.0]),
            (StandardView::Front, [0.0, -1.0, 0.0]),
            (StandardView::Right, [1.0, 0.0, 0.0]),
            (StandardView::Iso, [1.0, -1.0, 1.0]),
        ] {
            let mut a = Camera::default();
            a.set_view(v);
            let mut b = Camera::default();
            b.look_from(dir);
            assert!(close(a.yaw, b.yaw) && close(a.pitch, b.pitch), "{v:?}");
        }
        let mut c = Camera::default();
        c.look_from([-2.0, 2.0, -2.0]);
        let d = c.eye_dir();
        let k = 1.0 / 3f64.sqrt();
        assert!(
            close(d[0], -k) && close(d[1], k) && close(d[2], -k),
            "{d:?}"
        );
        c.look_from([0.0, 0.0, -1.0]);
        assert!(c.eye_dir()[2] < -0.999 && close(c.basis().0[0], 1.0));
        let before = c;
        c.look_from([0.0; 3]);
        c.look_from([f64::NAN, 0.0, 1.0]);
        assert_eq!(c, before);
    }

    #[test]
    fn standard_views_put_the_axes_where_a_machinist_expects_them() {
        let mut c = Camera::default();
        c.set_view(StandardView::Top);
        let (r, u, d) = c.basis();
        // Straight down within the 89.9° pitch limit.
        assert!(close(r[0], 1.0) && (u[1] - 1.0).abs() < 1e-5 && d[2] > 0.999);
        c.set_view(StandardView::Front);
        let (r, u, d) = c.basis();
        assert!(close(r[0], 1.0) && close(u[2], 1.0) && close(d[1], -1.0));
        c.set_view(StandardView::Right);
        let (r, u, d) = c.basis();
        assert!(close(r[1], 1.0) && close(u[2], 1.0) && close(d[0], 1.0));
        c.set_view(StandardView::Iso);
        let d = c.eye_dir();
        assert!(d[0] > 0.0 && d[1] < 0.0 && d[2] > 0.0);
        assert!(close(d[0], -d[1]) && close(d[0], d[2]));
        // The basis is orthonormal at every pitch, even straight down.
        for pitch in [-89.9, -45.0, 0.0, 30.0, 89.9] {
            c.pitch = pitch * m::PI / 180.0;
            let (r, u, d) = c.basis();
            for (a, b) in [(r, u), (u, d), (r, d)] {
                assert!(dot(a, b).abs() < 1e-12);
            }
            for v in [r, u, d] {
                assert!(close(dot(v, v), 1.0));
            }
        }
    }

    #[test]
    fn fit_keeps_the_bounds_inside_the_view_from_every_direction() {
        let b = Bounds {
            min: [-50.0, 0.0, -21.0],
            max: [150.0, 60.0, 5.0],
        };
        for aspect in [0.5, 1.0, 1.6, 3.0] {
            for v in StandardView::ALL {
                let mut c = Camera::default();
                c.set_view(v);
                c.fit(&b, aspect);
                for i in 0..8 {
                    let p = [0, 1, 2].map(|k| if i >> k & 1 == 1 { b.max[k] } else { b.min[k] });
                    let [x, y, z] = c.project(p, aspect);
                    assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "{v:?} {aspect} {x} {y}");
                    assert!((0.0..=1.0).contains(&z), "{z}");
                }
            }
        }
    }

    #[test]
    fn the_matrix_agrees_with_project_and_keeps_precision_off_origin() {
        let mut c = Camera::default();
        c.fit(
            &Bounds {
                min: [1000.0, 2000.0, -10.0],
                max: [1010.0, 2010.0, 0.0],
            },
            1.5,
        );
        c.orbit(37.0, -12.0);
        let origin = [1005.0, 2005.0, -5.0];
        let mtx = c.view_proj(1.5, origin);
        for p in [
            [1000.0, 2000.0, -10.0],
            [1010.0, 2003.0, 0.0],
            [1004.2, 2009.9, -3.3],
        ] {
            let local = sub(p, origin);
            let clip = apply(&mtx, local);
            let want = c.project(p, 1.5);
            for k in 0..3 {
                assert!((clip[k] - want[k]).abs() < 1e-5, "{k}: {clip:?} {want:?}");
            }
            assert_eq!(clip[3], 1.0);
        }
        // Nearer to the eye is a smaller depth.
        let d = c.eye_dir();
        let near = c.project(add_scaled(c.target, d, 1.0), 1.5)[2];
        let far = c.project(add_scaled(c.target, d, -1.0), 1.5)[2];
        assert!(near < far);
    }

    /// M2b.6: the ray through a pixel is the inverse of `project`, in every orientation (rule
    /// 7: along the view direction, never assumed to be −Z).
    #[test]
    fn the_pick_ray_through_a_pixel_round_trips_with_project() {
        let b = Bounds {
            min: [-50.0, 0.0, -21.0],
            max: [150.0, 60.0, 5.0],
        };
        for aspect in [0.5, 1.6] {
            for v in StandardView::ALL {
                let mut c = Camera::default();
                c.set_view(v);
                c.fit(&b, aspect);
                c.orbit(13.0, -7.0);
                let d = c.eye_dir();
                for ndc in [[0.0, 0.0], [0.9, -0.4], [-1.0, 1.0], [0.25, 0.75]] {
                    let ray = c.ray(ndc, aspect);
                    // Unit, pointing away from the eye.
                    assert!(close(dot(ray.dir, ray.dir), 1.0));
                    assert!(close(dot(ray.dir, d), -1.0));
                    // Starts on the near plane; every point on it lands on the pixel.
                    assert!(c.project(ray.origin, aspect)[2].abs() < 1e-9);
                    for t in [0.0, 1.0, 37.5, 2.0 * c.depth_radius] {
                        let [x, y, z] = c.project(ray.at(t), aspect);
                        assert!((x - ndc[0]).abs() < 1e-9 && (y - ndc[1]).abs() < 1e-9);
                        assert!((z - t / (2.0 * c.depth_radius)).abs() < 1e-9);
                    }
                }
                // A point projected, then cast back: the ray passes through it.
                for p in [[0.0, 0.0, 0.0], [120.0, 33.0, -4.0], [-50.0, 60.0, 5.0]] {
                    let [x, y, _] = c.project(p, aspect);
                    let ray = c.ray([x, y], aspect);
                    let q = sub(p, ray.origin);
                    let along = dot(q, ray.dir);
                    let off = sub(q, [0, 1, 2].map(|k| ray.dir[k] * along));
                    assert!(dot(off, off).sqrt() < 1e-9, "{v:?} {p:?}");
                    assert!(along > 0.0);
                }
            }
        }
    }

    #[test]
    fn pan_follows_the_pointer_and_zoom_keeps_the_point_under_it() {
        let mut c = Camera::default();
        c.set_view(StandardView::Top);
        c.half_height = 10.0;
        let p = [3.0, 4.0, 0.0];
        let before = c.project(p, 2.0);
        // Dragging right by a quarter of the 400-point height moves the point right on screen.
        c.pan(100.0, 0.0, 400.0);
        let after = c.project(p, 2.0);
        assert!(
            close((after[0] - before[0]) * 2.0, 0.5),
            "{before:?} {after:?}"
        );
        let under = c.project(p, 2.0);
        c.zoom_at(0.5, [under[0], under[1]], 2.0);
        let zoomed = c.project(p, 2.0);
        assert!(close(zoomed[0], under[0]) && close(zoomed[1], under[1]));
        assert!(close(c.half_height, 5.0));
        // Bad input changes nothing.
        let same = c;
        c.orbit(f64::NAN, 1.0);
        c.pan(f64::INFINITY, 0.0, 100.0);
        c.zoom_at(0.0, [0.0, 0.0], 1.0);
        c.zoom_at(f64::NAN, [0.0, 0.0], 1.0);
        assert_eq!(c, same);
        // Zoom is bounded both ways.
        for _ in 0..200 {
            c.zoom_at(0.1, [0.0, 0.0], 1.0);
        }
        assert!(c.half_height >= MIN_HALF_HEIGHT);
        for _ in 0..200 {
            c.zoom_at(10.0, [0.0, 0.0], 1.0);
        }
        assert!(c.half_height <= MAX_HALF_HEIGHT);
        // Orbiting never tips over the pole.
        c.orbit(0.0, 1e6);
        assert!(c.pitch <= MAX_PITCH);
    }
}
