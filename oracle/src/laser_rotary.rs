//! A laser program's geometric checks on a rotary setup (M7.22, D158; docs/oracle.md §2b item
//! 6): the head against the part, the stock and the fixtures at any angle and along moves that
//! turn the joint, and the burnt track against a drawing wrapped onto a cylinder.
//!
//! **The machine frame.** At a fixed angle θ of the one part-side rotary joint (direction `k`
//! through `c`), the oracle's forward kinematics puts the focus at `p = R(−θ)·(x − c) + c` for
//! the linear axes' point `x`, with the head along `R(−θ)·Ẑ` ([`crate::fk`]). So in machine
//! coordinates, where every workpiece point `p` stands at `R(θ)·(p − c) + c`, the head is M5's:
//! along +Z, its focus at the joints' XYZ. The part, a box stock and the workpiece-frame
//! fixtures are turned into that frame ([`MachineFrames`]), and M5's checks run there
//! unchanged; machine-frame fixtures do not turn. A cylinder stock is judged in closed form
//! ([`cylinder_feed_depth`], [`cylinder_box_depth`]).
//!
//! **A feed move that turns the joint.** In the machine frame the head moves on the straight
//! line of the joints' XYZ, exactly; only the material turns. A piece of the move judged at the
//! angle `θₘ` of its middle has every material point turned from there by at most half the
//! piece's turn, so moved by at most `ρ·|Δθₚ|/2` (radians) for a point `ρ` from the axis line.
//! The part, the stock and the workpiece-frame fixtures lie within `safe_r` of it
//! (`rotary::clearance_cylinder`), so the head grown by `ε = safe_r·|Δθₚ|/2` (its radius, and
//! its lowest point lowered) and swept at `θₘ` holds every contact of the true move. The move
//! is split evenly into the fewest pieces whose `ε` stays within the sweep tolerance.
//!
//! **A rapid that turns the joint** keeps the whole tool on or beyond the clearance cylinder
//! (D64). A laser's tool is its head, from `focus_distance` above the focus up: its lowest
//! point, the focus lifted along the tool axis, is held at or beyond `safe_r` at the move's
//! lower end (the tangent height is invariant under the turn and linear in the linear joints).
//! The beam is not material; holding the focus itself there would refuse every rotation at
//! engraving height.
//!
//! **The wrapped drawing** ([`Wrap`]): the drawing's point `(x, s)` lies at
//! `O + x·u + r_w·R_u(−s/r_w)·Ẑ` (M7.7's map, D145; `u` the joint's direction). A focus point
//! `p` maps back to `x = (p − O)·u`, `s = −r_w·atan2((p − O)·(u × Ẑ), (p − O)·Ẑ)` and its
//! distance `ρ` from the axis. Along a feed move whose focus stays on the line straight above
//! the axis in the machine frame (exactly; there the beam, along +Z, meets the wrap cylinder at
//! the focus's own angle, whatever its height), `x` and `s` are linear in the move, so the move is a straight piece of
//! the unrolled plane, which the track judges as M5's on the plane, its `s` taken modulo the
//! circumference ([`crate::laser::judge_track`] with a period). The map is an isometry of the
//! cylinder of radius `r_w` onto the plane, so the track's distances are distances on it.
//!
//! Source: the rotation of a point about a line, Rodrigues' formula (K. M. Lynch and F. C.
//! Park, "Modern Robotics" (2017), §3.2.3.3); the unrolling of a cylinder (M. P. do Carmo,
//! "Differential Geometry of Curves and Surfaces" (1976), §4-2, Example 2); the distance of a
//! point from a line and convexity of compositions (S. Boyd and L. Vandenberghe, "Convex
//! Optimization" (2004), §3.2.4); golden-section search (J. Kiefer, Proc. AMS 4 (1953) 502–506).

use crate::exact::ExactPart;
use crate::turned::box_mesh;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;

/// Most machine frames kept at once.
const CACHE: usize = 8;

/// The rotation into the machine frame at `deg` about the line through `c` along the unit `k`:
/// a workpiece point `p` stands at `apply(p)` in machine coordinates (the inverse of the
/// forward kinematics' part motion, [`crate::fk`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Turn {
    k: Vec3,
    c: Vec3,
    s: f64,
    co: f64,
}

impl Turn {
    pub fn new(k: Vec3, c: Vec3, deg: f64) -> Turn {
        let (s, co) = m::sin_cos_deg(deg);
        Turn { k, c, s, co }
    }

    /// Rodrigues about `c`.
    pub fn apply(&self, p: Vec3) -> Vec3 {
        self.dir(p - self.c) + self.c
    }

    /// The rotation of a direction: `v·cos + (k × v)·sin + k·(k·v)·(1 − cos)`.
    pub fn dir(&self, v: Vec3) -> Vec3 {
        v * self.co + self.k.cross(v) * self.s + self.k * (self.k.dot(v) * (1.0 - self.co))
    }

    /// The inverse: a machine point back in the workpiece frame.
    pub fn back(&self, p: Vec3) -> Vec3 {
        let inv = Turn {
            s: -self.s,
            ..*self
        };
        inv.apply(p)
    }

    fn mesh(&self, m: &Mesh) -> Option<Mesh> {
        let v: Vec<Vec3> = m.vertices().iter().map(|&p| self.apply(p)).collect();
        Mesh::new(v, m.triangles().to_vec()).ok()
    }
}

/// The stock as the laser checks see it, in the workpiece frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum StockBody {
    /// A box, as a closed mesh judged like the part.
    Box { min: Vec3, max: Vec3 },
    /// A cylinder from `base` along the unit `axis` for `length`, of `radius`.
    Cylinder {
        base: Vec3,
        axis: Vec3,
        radius: f64,
        length: f64,
    },
}

/// A cylinder stock in the machine frame: `(base, axis, radius, length)`.
pub(crate) type StockCylinder = (Vec3, Vec3, f64, f64);

/// What the laser checks judge at one angle, in machine coordinates.
#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub turn: Turn,
    pub part: Option<ExactPart>,
    /// A box stock's solid; `None` for a cylinder stock, judged in closed form.
    pub stock_box: Option<ExactPart>,
    pub stock_cylinder: Option<StockCylinder>,
    /// `(fixture index, solid)` per workpiece-frame fixture.
    pub fixtures: Vec<(usize, ExactPart)>,
}

/// The machine frames by angle (its exact bits), newest last.
#[derive(Debug, Clone)]
pub(crate) struct MachineFrames {
    k: Vec3,
    c: Vec3,
    part: Option<Mesh>,
    stock: StockBody,
    fixtures: Vec<(usize, Vec3, Vec3)>,
    items: Vec<(u64, Frame)>,
}

impl MachineFrames {
    pub fn new(
        k: Vec3,
        c: Vec3,
        part: Option<Mesh>,
        stock: StockBody,
        fixtures: Vec<(usize, Vec3, Vec3)>,
    ) -> MachineFrames {
        MachineFrames {
            k,
            c,
            part,
            stock,
            fixtures,
            items: Vec::new(),
        }
    }

    /// The frame at `deg`, built on first use. `Err` names what could not be turned.
    pub fn at(&mut self, deg: f64) -> Result<&Frame, String> {
        let key = deg.to_bits();
        if let Some(i) = self.items.iter().position(|(b, _)| *b == key) {
            let it = self.items.remove(i);
            self.items.push(it);
        } else {
            let turn = Turn::new(self.k, self.c, deg);
            let solid = |m: &Mesh| turn.mesh(m).map(|tm| ExactPart::new(&tm));
            let part = match &self.part {
                Some(m) => {
                    Some(solid(m).ok_or("the part cannot be turned into the machine frame")?)
                }
                None => None,
            };
            let (stock_box, stock_cylinder) = match self.stock {
                StockBody::Box { min, max } => (
                    Some(
                        box_mesh(min, max)
                            .as_ref()
                            .and_then(solid)
                            .ok_or("the stock cannot be turned into the machine frame")?,
                    ),
                    None,
                ),
                StockBody::Cylinder {
                    base,
                    axis,
                    radius,
                    length,
                } => (
                    None,
                    Some((turn.apply(base), turn.dir(axis), radius, length)),
                ),
            };
            let mut fixtures = Vec::new();
            for &(i, lo, hi) in &self.fixtures {
                let s = box_mesh(lo, hi).as_ref().and_then(solid).ok_or_else(|| {
                    format!("fixture {i} cannot be turned into the machine frame")
                })?;
                fixtures.push((i, s));
            }
            if self.items.len() >= CACHE {
                self.items.remove(0);
            }
            self.items.push((
                key,
                Frame {
                    turn,
                    part,
                    stock_box,
                    stock_cylinder,
                    fixtures,
                },
            ));
        }
        self.items
            .last()
            .map(|(_, f)| f)
            .ok_or_else(|| "no machine frame (internal)".to_owned())
    }
}

/// Golden-section search of a convex `f` on `[lo, hi]` to `tol` of the parameter: the least
/// value found and where (the ends are tried too).
fn golden_min(f: &dyn Fn(f64) -> f64, lo: f64, hi: f64, tol: f64) -> (f64, f64) {
    let g = 0.618_033_988_749_894_9;
    let (mut a, mut b) = (lo, hi);
    let mut x1 = b - g * (b - a);
    let mut x2 = a + g * (b - a);
    let (mut f1, mut f2) = (f(x1), f(x2));
    let mut steps = 0;
    while b - a > tol && steps < 200 {
        steps += 1;
        if f1 <= f2 {
            b = x2;
            x2 = x1;
            f2 = f1;
            x1 = b - g * (b - a);
            f1 = f(x1);
        } else {
            a = x1;
            x1 = x2;
            f1 = f2;
            x2 = a + g * (b - a);
            f2 = f(x2);
        }
    }
    let mut best = (f(lo), lo);
    for t in [hi, x1, x2, 0.5 * (a + b)] {
        let v = f(t);
        if v < best.0 {
            best = (v, t);
        }
    }
    best
}

/// How deep the head enters a cylinder stock (machine frame, its axis normal to +Z) while its
/// lowest point's centre moves from `a` to `b`: the head is the column of `r` from there up
/// along +Z. The depth is `radius − D(t)`, `D` the least distance from the stock's axis of a
/// column point over the stock's length: `D = √(max(h, 0)² + max(0, |e| − √(r² − δ²))²)` with
/// `h` the height above the axis, `e` the offset across it and `δ` the distance along it past
/// the stock's ends. `D` is convex in the move's parameter where `δ < r`, so its least value is
/// a golden-section search. `None` when the column stays `noise` or more outside.
pub(crate) fn cylinder_feed_depth(
    stock: StockCylinder,
    a: Vec3,
    b: Vec3,
    r: f64,
    noise: f64,
) -> Option<(f64, Vec3)> {
    let (base, axis, radius, length) = stock;
    let z = Vec3::new(0.0, 0.0, 1.0);
    let w = axis.cross(z);
    let at = |t: f64| a + (b - a) * t;
    let d_of = |t: f64| -> f64 {
        let q = at(t) - base;
        let (x, e, h) = (q.dot(axis), q.dot(w), q.dot(z));
        let delta = if x < 0.0 {
            -x
        } else if x > length {
            x - length
        } else {
            0.0
        };
        if delta >= r {
            return f64::INFINITY;
        }
        let reach = (r * r - delta * delta).max(0.0).sqrt();
        let across = (e.abs() - reach).max(0.0);
        let up = h.max(0.0);
        (up * up + across * across).sqrt()
    };
    // The stretch of the move whose column overlaps the stock's length: `x(t)` is linear.
    let (x0, x1) = ((a - base).dot(axis), (b - base).dot(axis));
    let (lo_x, hi_x) = (-r, length + r);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let dx = x1 - x0;
    if dx == 0.0 {
        if !(x0 > lo_x && x0 < hi_x) {
            return None;
        }
    } else {
        let (ta, tb) = ((lo_x - x0) / dx, (hi_x - x0) / dx);
        t0 = t0.max(ta.min(tb));
        t1 = t1.min(ta.max(tb));
        if t0 >= t1 {
            return None;
        }
    }
    let (dmin, t) = golden_min(&d_of, t0, t1, 1e-9);
    let depth = radius - dmin;
    (depth > noise).then(|| (depth, at(t)))
}

/// How deep the head over a rapid's box enters a cylinder stock (machine frame): the column of
/// `r` from height `z_low` up over `[x0, x1] × [y0, y1]` grown by `r`, read as that box (a
/// superset of the disc's sweep, so it can only over-report), its extent across and along the
/// stock's axis taken from the box's corners. `None` within `noise`.
pub(crate) fn cylinder_box_depth(
    stock: StockCylinder,
    (x0, x1, y0, y1): (f64, f64, f64, f64),
    z_low: f64,
    r: f64,
    noise: f64,
) -> Option<f64> {
    let (base, axis, radius, length) = stock;
    let z = Vec3::new(0.0, 0.0, 1.0);
    let w = axis.cross(z);
    let corners = [
        Vec3::new(x0 - r, y0 - r, z_low),
        Vec3::new(x1 + r, y0 - r, z_low),
        Vec3::new(x0 - r, y1 + r, z_low),
        Vec3::new(x1 + r, y1 + r, z_low),
    ];
    let range = |d: Vec3| {
        corners
            .iter()
            .map(|&p| (p - base).dot(d))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
                (l.min(v), h.max(v))
            })
    };
    let (a0, a1) = range(axis);
    if a1 < 0.0 || a0 > length {
        return None;
    }
    let (e0, e1) = range(w);
    let across = if e0 > 0.0 {
        e0
    } else if e1 < 0.0 {
        -e1
    } else {
        0.0
    };
    let up = (z_low - base.z).max(0.0);
    let depth = radius - (across * across + up * up).sqrt();
    (depth > noise).then_some(depth)
}

/// A drawing wrapped onto a cylinder (M7.7's map, D145): the WCS origin `origin` on the axis,
/// the rotary joint's unit direction `axis` (normal to Z), the wrap radius `radius`. The
/// drawing given with it ([`crate::LaserInput`]'s lines and fills) is in the unrolled plane:
/// `x` along the axis, `y` the arc length `s` at the wrap radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wrap {
    pub origin: Vec3,
    pub axis: Vec3,
    pub radius: f64,
}

impl Wrap {
    /// The circumference: the period of `s`.
    pub fn period(&self) -> f64 {
        2.0 * m::PI * self.radius
    }

    /// `(x, s, ρ)` of a workpiece point: along the axis, unrolled around it at the wrap radius,
    /// and its distance from the axis.
    pub fn unroll(&self, p: Vec3) -> Vec3 {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let q = p - self.origin;
        let x = q.dot(self.axis);
        let rad = q - self.axis * x;
        let a = m::atan2(rad.dot(self.axis.cross(z)), rad.dot(z));
        Vec3::new(x, -self.radius * a, rad.length())
    }

    /// The workpiece point of `(x, s, ρ)`.
    pub fn roll(&self, u: Vec3) -> Vec3 {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let a = -u.y / self.radius;
        let (s, c) = (m::sin(a), m::cos(a));
        // R_u(a)·Ẑ for Ẑ normal to u.
        let dir = z * c + self.axis.cross(z) * s;
        self.origin + self.axis * u.x + dir * u.z
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn unroll_and_roll_are_inverse() {
        let w = Wrap {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(1.0, 0.0, 0.0),
            radius: 10.0,
        };
        for (x, s, r) in [(3.0, 0.0, 10.0), (-2.0, 7.5, 9.0), (5.0, -20.0, 11.0)] {
            let u = w.unroll(w.roll(Vec3::new(x, s, r)));
            assert!((u.x - x).abs() < 1e-12 && (u.y - s).abs() < 1e-9 && (u.z - r).abs() < 1e-12);
        }
        // s = 0 is the top.
        let top = w.roll(Vec3::new(0.0, 0.0, 10.0));
        assert!((top - Vec3::new(0.0, 0.0, 10.0)).length() < 1e-12);
    }

    #[test]
    fn the_turn_is_the_inverse_of_the_forward_kinematics() {
        use pathcraft_geom::UnitVec3;
        use pathcraft_kin::Chain;
        use pathcraft_kin::Joint;
        use pathcraft_kin::JointKind;
        use pathcraft_kin::Range;
        let lin = |name: &str, d: Vec3| Joint {
            name: name.into(),
            dir: UnitVec3::new(d).expect("unit"),
            kind: JointKind::Linear { limits: None },
            max_feed: 5000.0,
            max_accel: 500.0,
        };
        let c = Vec3::new(0.0, 2.0, -1.0);
        let a = Joint {
            name: "A".into(),
            dir: UnitVec3::X,
            kind: JointKind::Rotary {
                pivot: c,
                range: Range::Continuous,
            },
            max_feed: 3600.0,
            max_accel: 500.0,
        };
        let chain = Chain::new(
            vec![
                lin("X", Vec3::new(1.0, 0.0, 0.0)),
                lin("Y", Vec3::new(0.0, 1.0, 0.0)),
                lin("Z", Vec3::new(0.0, 0.0, 1.0)),
                a,
            ],
            &["A"],
            &["X", "Y", "Z"],
        )
        .expect("chain");
        for deg in [0.0, 30.0, -77.0, 450.5] {
            let x = Vec3::new(3.0, -4.0, 12.0);
            let pose = crate::fk::pose(&chain, &[x.x, x.y, x.z, deg]).expect("pose");
            let t = Turn::new(Vec3::new(1.0, 0.0, 0.0), c, deg);
            assert!((t.apply(pose.p) - x).length() < 1e-12, "{deg}");
            assert!((t.dir(pose.axis.get()) - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12);
            assert!((t.back(x) - pose.p).length() < 1e-12);
        }
    }

    /// The closed form against dense sampling of the column's lowest discs.
    #[test]
    fn the_cylinder_depth_matches_dense_sampling() {
        let stock = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            10.0,
            40.0,
        );
        let r = 0.5;
        for (a, b) in [
            (Vec3::new(5.0, 3.0, 9.8), Vec3::new(20.0, -2.0, 9.9)),
            (Vec3::new(-0.3, 0.0, 9.7), Vec3::new(-0.3, 4.0, 9.7)),
            (Vec3::new(10.0, 9.6, 2.0), Vec3::new(10.0, 9.8, -2.0)),
            (Vec3::new(41.0, 0.0, 5.0), Vec3::new(42.0, 0.0, 5.0)),
        ] {
            let got = cylinder_feed_depth(stock, a, b, r, 0.0).map(|g| g.0);
            let mut best = f64::NEG_INFINITY;
            for i in 0..=400 {
                let p = a + (b - a) * (i as f64 / 400.0);
                for j in 0..=40 {
                    for k in 0..=40 {
                        let (dx, dy) = (
                            -r + 2.0 * r * j as f64 / 40.0,
                            -r + 2.0 * r * k as f64 / 40.0,
                        );
                        if dx * dx + dy * dy > r * r {
                            continue;
                        }
                        let q = p + Vec3::new(dx, dy, 0.0);
                        if q.x < 0.0 || q.x > 40.0 {
                            continue;
                        }
                        // Up the column, the point nearest the axis is at the axis's height
                        // while below it, else the lowest.
                        let up = q.z.max(0.0);
                        best = best.max(10.0 - (q.y * q.y + up * up).sqrt());
                    }
                }
            }
            match got {
                Some(d) => assert!(d >= best - 1e-9 && d <= best + 0.02, "{d} vs {best}"),
                None => assert!(best <= 1e-9, "missed {best}"),
            }
        }
    }
}
