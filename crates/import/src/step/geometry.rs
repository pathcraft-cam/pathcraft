//! The curves and surfaces of the solid's edges and faces, read and evaluated by PathCraft:
//! points, first and second derivatives, the parameters of a point (inversion), periods and
//! singular points, and bounds on the second derivatives that the tessellation's error bound
//! uses.
//!
//! Source: ISO 10303-42 §4.4 (geometry schema): `axis2_placement_3d` with its axes
//! (`build_axes`, `first_proj_axis`), `line`, `circle`, `ellipse`, `polyline`,
//! `b_spline_curve_with_knots` and its rational, uniform, quasi-uniform and Bézier forms,
//! `surface_curve`, `seam_curve` and `trimmed_curve` (their 3D curve), `plane`,
//! `cylindrical_surface`, `conical_surface`, `spherical_surface`, `toroidal_surface`,
//! `b_spline_surface_with_knots` and its rational form, `surface_of_linear_extrusion` and
//! `surface_of_revolution`, each with the parameterisation the standard gives; ISO 10303-41 for
//! the plane angle unit of a cone's semi-angle. Point inversion by Newton's method on the
//! squared distance: L. Piegl and W. Tiller, "The NURBS Book", 2nd ed., 1997, §6.1 (eqs. 6.3
//! and 6.6), started from the nearest of a grid of samples. Transcendentals go through
//! `geom::m` (architecture §10).

use super::StepError;
use super::bspline::BCurve;
use super::bspline::BSurface;
use super::bspline::D2;
use super::bspline::Hom;
use super::bspline::Knots;
use super::model::Index;
use super::model::Inst;
use super::model::arg;
use super::model::arg_list;
use super::model::arg_real;
use super::model::arg_ref;
use super::model::args;
use super::model::as_real;
use super::model::as_ref;
use super::model::direction;
use super::model::malformed;
use super::model::point;
use super::work::Work;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use truck_stepio::r#in::ruststep::ast::Parameter;
use truck_stepio::r#in::ruststep::ast::Record;

const TAU: f64 = 2.0 * m::PI;
/// Control points of one curve or surface.
const MAX_POINTS: usize = 1_000_000;
/// Curves defined through curves (a surface curve's 3D curve, a trimmed curve's basis, the
/// swept curve of a swept surface).
const MAX_DEPTH: usize = 8;
/// Newton iterations of one inversion.
const NEWTON_STEPS: usize = 30;

/// A right-handed orthonormal frame (`axis2_placement_3d`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Frame {
    pub o: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

impl Frame {
    /// `cos u x + sin u y` and its derivative.
    fn radial(&self, u: f64) -> (Vec3, Vec3) {
        let (s, c) = (m::sin(u), m::cos(u));
        (self.x * c + self.y * s, self.y * c - self.x * s)
    }

    /// `p` in the frame's coordinates.
    fn local(&self, p: Vec3) -> Vec3 {
        let d = p - self.o;
        Vec3::new(d.dot(self.x), d.dot(self.y), d.dot(self.z))
    }
}

fn unit(v: Vec3) -> Option<Vec3> {
    let l = v.length();
    (l > 0.0 && l.is_finite()).then(|| v * (1.0 / l))
}

/// The frame of an `AXIS2_PLACEMENT_3D` (ISO 10303-42 `build_axes`: z the axis or +Z, x the
/// reference direction made perpendicular to z, or +X (+Z when z is +X) when it is missing).
pub(super) fn frame(index: &Index<'_>, id: u64) -> Result<Frame, StepError> {
    let inst = index.get(id)?;
    let r = inst
        .simple("AXIS2_PLACEMENT_3D")
        .ok_or_else(|| StepError::Unsupported {
            id: Some(id),
            what: format!("the placement {}", inst.name()),
        })?;
    let o = point(index, arg_ref(id, r, 1)?)?;
    let z = match args(r).get(2) {
        Some(p) => direction(index, p)?,
        None => None,
    }
    .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let given = match args(r).get(3) {
        Some(p) => direction(index, p)?,
        None => None,
    };
    let default = if z == Vec3::new(1.0, 0.0, 0.0) {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let candidates = [given.unwrap_or(default), default, Vec3::new(0.0, 1.0, 0.0)];
    let x = candidates
        .iter()
        .find_map(|&a| {
            let p = a - z * a.dot(z);
            (p.length() > 1e-9).then(|| unit(p)).flatten()
        })
        .ok_or_else(|| malformed(id, r, 3, "a reference direction off the axis"))?;
    let y = z.cross(x);
    Ok(Frame { o, x, y, z })
}

/// The location and unit axis of an `AXIS1_PLACEMENT` (axis +Z when missing).
fn axis1(index: &Index<'_>, id: u64) -> Result<(Vec3, Vec3), StepError> {
    let inst = index.get(id)?;
    let r = inst
        .simple("AXIS1_PLACEMENT")
        .ok_or_else(|| StepError::Unsupported {
            id: Some(id),
            what: format!("the axis {}", inst.name()),
        })?;
    let o = point(index, arg_ref(id, r, 1)?)?;
    let z = match args(r).get(2) {
        Some(p) => direction(index, p)?,
        None => None,
    }
    .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    Ok((o, z))
}

/// A `VECTOR`: its unit orientation times its magnitude.
fn vector(index: &Index<'_>, id: u64) -> Result<Vec3, StepError> {
    let inst = index.get(id)?;
    let r = inst.simple("VECTOR").ok_or_else(|| StepError::Malformed {
        id: Some(id),
        message: format!("{} is not a VECTOR", inst.name()),
    })?;
    let d = direction(index, arg(id, r, 1)?)?.ok_or_else(|| malformed(id, r, 1, "a direction"))?;
    Ok(d * arg_real(id, r, 2)?)
}

fn positive(id: u64, r: &Record, i: usize) -> Result<f64, StepError> {
    let x = arg_real(id, r, i)?;
    if x > 0.0 {
        Ok(x)
    } else {
        Err(malformed(id, r, i, "a positive length"))
    }
}

fn int(id: u64, r: &Record, i: usize) -> Result<usize, StepError> {
    match arg(id, r, i)? {
        Parameter::Integer(n) => usize::try_from(*n).map_err(|_| malformed(id, r, i, "a count")),
        _ => Err(malformed(id, r, i, "an integer")),
    }
}

fn ints(id: u64, r: &Record, i: usize) -> Result<Vec<usize>, StepError> {
    arg_list(id, r, i)?
        .iter()
        .map(|p| match p {
            Parameter::Integer(n) => usize::try_from(*n).ok(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| malformed(id, r, i, "a list of counts"))
}

fn reals(id: u64, r: &Record, i: usize) -> Result<Vec<f64>, StepError> {
    arg_list(id, r, i)?
        .iter()
        .map(as_real)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| malformed(id, r, i, "a list of finite numbers"))
}

fn points(index: &Index<'_>, id: u64, r: &Record, i: usize) -> Result<Vec<Vec3>, StepError> {
    let list = arg_list(id, r, i)?;
    if list.len() > MAX_POINTS {
        return Err(StepError::TooLarge {
            what: "control points in a curve",
            limit: MAX_POINTS,
        });
    }
    list.iter()
        .map(|p| {
            let pid = as_ref(p).ok_or_else(|| malformed(id, r, i, "a list of points"))?;
            point(index, pid)
        })
        .collect()
}

fn hom(p: Vec3, w: f64) -> Hom {
    [p.x * w, p.y * w, p.z * w, w]
}

fn bad_spline(id: u64) -> impl Fn(String) -> StepError {
    move |what| StepError::Malformed {
        id: Some(id),
        message: format!("a B-spline with {what}"),
    }
}

/// A curve of an edge (file units).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Curve {
    /// `p + t d`.
    Line {
        p: Vec3,
        d: Vec3,
    },
    /// `o + r (cos t x + sin t y)`.
    Circle {
        f: Frame,
        r: f64,
    },
    /// `o + a cos t x + b sin t y`.
    Ellipse {
        f: Frame,
        a: f64,
        b: f64,
    },
    BSpline(BCurve),
    /// Piecewise linear, `t` from 0 at the first point to `n - 1` at the last.
    Polyline(Vec<Vec3>),
}

impl Curve {
    pub(super) fn read(index: &Index<'_>, id: u64, depth: usize) -> Result<Curve, StepError> {
        if depth > MAX_DEPTH {
            return Err(StepError::TooLarge {
                what: "levels of curves defined by curves",
                limit: MAX_DEPTH,
            });
        }
        let inst = index.get(id)?;
        if let Inst::Simple(r) = inst {
            match r.name.as_str() {
                "LINE" => {
                    let p = point(index, arg_ref(id, r, 1)?)?;
                    let d = vector(index, arg_ref(id, r, 2)?)?;
                    if d.length().is_nan() || d.length() <= 0.0 {
                        return Err(malformed(id, r, 2, "a non-zero vector"));
                    }
                    return Ok(Curve::Line { p, d });
                }
                "CIRCLE" => {
                    let f = frame(index, arg_ref(id, r, 1)?)?;
                    return Ok(Curve::Circle {
                        f,
                        r: positive(id, r, 2)?,
                    });
                }
                "ELLIPSE" => {
                    let f = frame(index, arg_ref(id, r, 1)?)?;
                    return Ok(Curve::Ellipse {
                        f,
                        a: positive(id, r, 2)?,
                        b: positive(id, r, 3)?,
                    });
                }
                "POLYLINE" => {
                    let pts = points(index, id, r, 1)?;
                    if pts.len() < 2 {
                        return Err(malformed(id, r, 1, "two or more points"));
                    }
                    return Ok(Curve::Polyline(pts));
                }
                "B_SPLINE_CURVE_WITH_KNOTS" => {
                    let degree = int(id, r, 1)?;
                    let pts = points(index, id, r, 2)?;
                    let knots = Knots::new(degree, &ints(id, r, 6)?, &reals(id, r, 7)?, pts.len())
                        .map_err(bad_spline(id))?;
                    let ctrl = pts.into_iter().map(|p| hom(p, 1.0)).collect();
                    return Ok(Curve::BSpline(BCurve { knots, ctrl }));
                }
                "BEZIER_CURVE" | "UNIFORM_CURVE" | "QUASI_UNIFORM_CURVE" => {
                    let degree = int(id, r, 1)?;
                    let pts = points(index, id, r, 2)?;
                    let knots = Knots::implicit(degree, pts.len(), r.name != "UNIFORM_CURVE")
                        .map_err(bad_spline(id))?;
                    let ctrl = pts.into_iter().map(|p| hom(p, 1.0)).collect();
                    return Ok(Curve::BSpline(BCurve { knots, ctrl }));
                }
                "SURFACE_CURVE" | "SEAM_CURVE" | "TRIMMED_CURVE" => {
                    // The edge's vertices bound it on its 3D curve (a trimmed curve's basis).
                    return Curve::read(index, arg_ref(id, r, 1)?, depth + 1);
                }
                _ => {}
            }
        }
        if let Some(b) = inst.part("B_SPLINE_CURVE") {
            let degree = int(id, b, 0)?;
            let pts = points(index, id, b, 1)?;
            let n = pts.len();
            let knots = if let Some(k) = inst.part("B_SPLINE_CURVE_WITH_KNOTS") {
                Knots::new(degree, &ints(id, k, 0)?, &reals(id, k, 1)?, n)
            } else if inst.part("UNIFORM_CURVE").is_some() {
                Knots::implicit(degree, n, false)
            } else if inst.part("QUASI_UNIFORM_CURVE").is_some()
                || inst.part("BEZIER_CURVE").is_some()
            {
                Knots::implicit(degree, n, true)
            } else {
                return Err(StepError::Unsupported {
                    id: Some(id),
                    what: format!("the curve {}", inst.name()),
                });
            }
            .map_err(bad_spline(id))?;
            let weights = match inst.part("RATIONAL_B_SPLINE_CURVE") {
                Some(w) => reals(id, w, 0)?,
                None => vec![1.0; n],
            };
            if weights.len() != n || weights.iter().any(|&w| w.is_nan() || w <= 0.0) {
                return Err(StepError::Unsupported {
                    id: Some(id),
                    what: "a rational B-spline whose weights are not one positive number per control point".into(),
                });
            }
            let ctrl = pts
                .into_iter()
                .zip(weights)
                .map(|(p, w)| hom(p, w))
                .collect();
            return Ok(Curve::BSpline(BCurve { knots, ctrl }));
        }
        Err(StepError::Unsupported {
            id: Some(id),
            what: format!("the edge curve {}", inst.name()),
        })
    }

    /// The point and its first and second derivatives at `t`.
    pub(super) fn eval(&self, t: f64) -> [Vec3; 3] {
        match self {
            Curve::Line { p, d } => [*p + *d * t, *d, Vec3::ZERO],
            Curve::Circle { f, r } => {
                let (e, de) = f.radial(t);
                [f.o + e * *r, de * *r, e * -*r]
            }
            Curve::Ellipse { f, a, b } => {
                let (s, c) = (m::sin(t), m::cos(t));
                let p = f.x * (a * c) + f.y * (b * s);
                [f.o + p, f.y * (b * c) - f.x * (a * s), -p]
            }
            Curve::BSpline(c) => c.eval(t),
            Curve::Polyline(pts) => {
                let n = pts.len().saturating_sub(1);
                let t = t.clamp(0.0, n as f64);
                let i = (t.floor() as usize).min(n.saturating_sub(1));
                let (a, b) = match (pts.get(i), pts.get(i + 1)) {
                    (Some(&a), Some(&b)) => (a, b),
                    _ => return [Vec3::ZERO; 3],
                };
                let s = t - i as f64;
                [a + (b - a) * s, b - a, Vec3::ZERO]
            }
        }
    }

    pub(super) fn point(&self, t: f64) -> Vec3 {
        self.eval(t)[0]
    }

    pub(super) fn period(&self) -> Option<f64> {
        matches!(self, Curve::Circle { .. } | Curve::Ellipse { .. }).then_some(TAU)
    }

    /// The finite parameter range of a bounded curve.
    pub(super) fn domain(&self) -> Option<(f64, f64)> {
        match self {
            Curve::BSpline(c) => Some(c.domain()),
            Curve::Polyline(p) => Some((0.0, p.len().saturating_sub(1) as f64)),
            _ => None,
        }
    }

    /// The parameters strictly between `t0 < t1` where the curve is not smooth (knots,
    /// polyline corners).
    pub(super) fn breaks(&self, t0: f64, t1: f64) -> Vec<f64> {
        let inside = |k: &f64| *k > t0 && *k < t1;
        match self {
            Curve::BSpline(c) => c.knots.breaks().into_iter().filter(inside).collect(),
            Curve::Polyline(p) => (1..p.len().saturating_sub(1))
                .map(|i| i as f64)
                .filter(inside)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// A bound on `|C''|` over `[t0, t1]`, which holds no break: exact for lines, circles and
    /// ellipses, sampled at `degree + 3` points with a margin of 1.5 for B-splines.
    pub(super) fn d2_bound(&self, t0: f64, t1: f64, work: &mut Work) -> Result<f64, StepError> {
        Ok(match self {
            Curve::Line { .. } | Curve::Polyline(_) => 0.0,
            Curve::Circle { r, .. } => *r,
            Curve::Ellipse { a, b, .. } => a.max(*b),
            Curve::BSpline(c) => {
                let n = c.knots.degree + 3;
                work.charge(n as u64)?;
                let mut most: f64 = 0.0;
                for i in 0..=n {
                    let t = t0 + (t1 - t0) * (i as f64 / n as f64);
                    most = most.max(c.eval(t)[2].length());
                }
                1.5 * most
            }
        })
    }

    /// The parameter of the point of the curve nearest to `p` (for a periodic curve in
    /// `[0, 2π)`), and its distance.
    pub(super) fn invert(&self, p: Vec3, work: &mut Work) -> Result<(f64, f64), StepError> {
        work.charge(1)?;
        let t = match self {
            Curve::Line { p: o, d } => (p - *o).dot(*d) / d.dot(*d),
            Curve::Circle { f, .. } => {
                let l = f.local(p);
                m::atan2(l.y, l.x).rem_euclid(TAU)
            }
            Curve::Ellipse { f, a, b } => {
                let l = f.local(p);
                m::atan2(l.y / b, l.x / a).rem_euclid(TAU)
            }
            Curve::Polyline(pts) => {
                let mut best = (f64::INFINITY, 0.0);
                for (i, w) in pts.windows(2).enumerate() {
                    let [a, b] = w else { continue };
                    let ab = *b - *a;
                    let s = if ab.dot(ab) > 0.0 {
                        ((p - *a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d = (*a + ab * s - p).length();
                    if d < best.0 {
                        best = (d, i as f64 + s);
                    }
                }
                work.charge(pts.len() as u64)?;
                best.1
            }
            Curve::BSpline(c) => {
                let (lo, hi) = c.domain();
                let breaks = c.knots.breaks();
                let per = (400 / breaks.len().max(1)).clamp(1, 8);
                let mut best = (f64::INFINITY, lo);
                for w in breaks.windows(2) {
                    let [a, b] = w else { continue };
                    for i in 0..=per {
                        let t = a + (b - a) * (i as f64 / per as f64);
                        let d = (c.eval(t)[0] - p).length();
                        if d < best.0 {
                            best = (d, t);
                        }
                    }
                    work.charge(per as u64 + 1)?;
                }
                let mut t = best.1;
                for _ in 0..NEWTON_STEPS {
                    work.charge(1)?;
                    let [q, d1, d2] = c.eval(t);
                    let r = q - p;
                    let den = d2.dot(r) + d1.dot(d1);
                    if den.is_nan() || den == 0.0 {
                        break;
                    }
                    let next = (t - d1.dot(r) / den).clamp(lo, hi);
                    if !next.is_finite() {
                        break;
                    }
                    let done = (next - t).abs() <= 1e-15 * (hi - lo).max(1.0);
                    t = next;
                    if done {
                        break;
                    }
                }
                if (c.eval(t)[0] - p).length() > best.0 {
                    t = best.1;
                }
                t
            }
        };
        Ok((t, (self.point(t) - p).length()))
    }
}

/// A parameter range `(low, high)`.
type Range = (f64, f64);

/// Which surface parameter is free at a singular point (a pole: every value of it gives the
/// same point).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Free {
    U,
    V,
}

/// A line of the parameter domain that the surface maps to one point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pole {
    pub free: Free,
    /// The other parameter's value.
    pub at: f64,
    pub point: Vec3,
}

/// A surface of a face (file units).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Surface {
    /// `o + u x + v y`.
    Plane(Frame),
    /// `o + r (cos u x + sin u y) + v z`.
    Cylinder { f: Frame, r: f64 },
    /// `o + (r + v tan) (cos u x + sin u y) + v z`.
    Cone { f: Frame, r: f64, tan: f64 },
    /// `o + r cos v (cos u x + sin u y) + r sin v z`.
    Sphere { f: Frame, r: f64 },
    /// `o + (major + minor cos v) (cos u x + sin u y) + minor sin v z`.
    Torus { f: Frame, major: f64, minor: f64 },
    /// The curve (parameter v) turned about the frame's z axis through `o` by the angle u.
    Revolution { f: Frame, curve: Box<Curve> },
    /// `curve(u) + v d`.
    Extrusion { curve: Box<Curve>, d: Vec3 },
    /// `periodic`: the surface closes up in that parameter (its first and last rows of
    /// points coincide), so its parameter wraps around.
    BSpline { s: BSurface, periodic: (bool, bool) },
}

impl Surface {
    /// `angle`: radians per plane angle unit of the file, if it states one.
    pub(super) fn read(
        index: &Index<'_>,
        id: u64,
        angle: Option<f64>,
        work: &mut Work,
    ) -> Result<Surface, StepError> {
        let inst = index.get(id)?;
        if let Inst::Simple(r) = inst {
            match r.name.as_str() {
                "PLANE" => return Ok(Surface::Plane(frame(index, arg_ref(id, r, 1)?)?)),
                "CYLINDRICAL_SURFACE" => {
                    return Ok(Surface::Cylinder {
                        f: frame(index, arg_ref(id, r, 1)?)?,
                        r: positive(id, r, 2)?,
                    });
                }
                "CONICAL_SURFACE" => {
                    let f = frame(index, arg_ref(id, r, 1)?)?;
                    let radius = arg_real(id, r, 2)?;
                    let a = arg_real(id, r, 3)?;
                    let per = angle.ok_or(StepError::Unsupported {
                        id: Some(id),
                        what: "a conical surface in a file without a plane angle unit".into(),
                    })?;
                    let a = a * per;
                    if radius < 0.0 || a.is_nan() || a <= 0.0 || a >= m::PI / 2.0 {
                        return Err(malformed(id, r, 3, "a semi-angle between 0 and 90 degrees"));
                    }
                    return Ok(Surface::Cone {
                        f,
                        r: radius,
                        tan: m::tan(a),
                    });
                }
                "SPHERICAL_SURFACE" => {
                    return Ok(Surface::Sphere {
                        f: frame(index, arg_ref(id, r, 1)?)?,
                        r: positive(id, r, 2)?,
                    });
                }
                "TOROIDAL_SURFACE" => {
                    let f = frame(index, arg_ref(id, r, 1)?)?;
                    let (major, minor) = (positive(id, r, 2)?, positive(id, r, 3)?);
                    if minor >= major {
                        return Err(StepError::Unsupported {
                            id: Some(id),
                            what: "a torus whose minor radius is not smaller than its major radius"
                                .into(),
                        });
                    }
                    return Ok(Surface::Torus { f, major, minor });
                }
                "SURFACE_OF_REVOLUTION" => {
                    let curve = Curve::read(index, arg_ref(id, r, 1)?, 1)?;
                    let (o, z) = axis1(index, arg_ref(id, r, 2)?)?;
                    let x = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)]
                        .iter()
                        .find_map(|&a| unit(a - z * a.dot(z)).filter(|v| v.length() > 0.5))
                        .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
                    let f = Frame {
                        o,
                        x,
                        y: z.cross(x),
                        z,
                    };
                    return Ok(Surface::Revolution {
                        f,
                        curve: Box::new(curve),
                    });
                }
                "SURFACE_OF_LINEAR_EXTRUSION" => {
                    let curve = Curve::read(index, arg_ref(id, r, 1)?, 1)?;
                    let d = vector(index, arg_ref(id, r, 2)?)?;
                    if d.length().is_nan() || d.length() <= 0.0 {
                        return Err(malformed(id, r, 2, "a non-zero extrusion vector"));
                    }
                    return Ok(Surface::Extrusion {
                        curve: Box::new(curve),
                        d,
                    });
                }
                "B_SPLINE_SURFACE_WITH_KNOTS" => {
                    let (p, q) = (int(id, r, 1)?, int(id, r, 2)?);
                    let pts = grid(index, id, r, 3)?;
                    let (nu, nv) = (pts.len(), pts.first().map_or(0, Vec::len));
                    let u = Knots::new(p, &ints(id, r, 8)?, &reals(id, r, 10)?, nu)
                        .map_err(bad_spline(id))?;
                    let v = Knots::new(q, &ints(id, r, 9)?, &reals(id, r, 11)?, nv)
                        .map_err(bad_spline(id))?;
                    return bspline_surface(id, u, v, pts, None, work);
                }
                "BEZIER_SURFACE" | "UNIFORM_SURFACE" | "QUASI_UNIFORM_SURFACE" => {
                    let (p, q) = (int(id, r, 1)?, int(id, r, 2)?);
                    let pts = grid(index, id, r, 3)?;
                    let (nu, nv) = (pts.len(), pts.first().map_or(0, Vec::len));
                    let clamped = r.name != "UNIFORM_SURFACE";
                    let u = Knots::implicit(p, nu, clamped).map_err(bad_spline(id))?;
                    let v = Knots::implicit(q, nv, clamped).map_err(bad_spline(id))?;
                    return bspline_surface(id, u, v, pts, None, work);
                }
                _ => {}
            }
        }
        if let Some(b) = inst.part("B_SPLINE_SURFACE") {
            let (p, q) = (int(id, b, 0)?, int(id, b, 1)?);
            let pts = grid(index, id, b, 2)?;
            let (nu, nv) = (pts.len(), pts.first().map_or(0, Vec::len));
            let (u, v) = if let Some(k) = inst.part("B_SPLINE_SURFACE_WITH_KNOTS") {
                (
                    Knots::new(p, &ints(id, k, 0)?, &reals(id, k, 2)?, nu),
                    Knots::new(q, &ints(id, k, 1)?, &reals(id, k, 3)?, nv),
                )
            } else if inst.part("UNIFORM_SURFACE").is_some() {
                (Knots::implicit(p, nu, false), Knots::implicit(q, nv, false))
            } else if inst.part("QUASI_UNIFORM_SURFACE").is_some()
                || inst.part("BEZIER_SURFACE").is_some()
            {
                (Knots::implicit(p, nu, true), Knots::implicit(q, nv, true))
            } else {
                return Err(StepError::Unsupported {
                    id: Some(id),
                    what: format!("the surface {}", inst.name()),
                });
            };
            let (u, v) = (u.map_err(bad_spline(id))?, v.map_err(bad_spline(id))?);
            let weights = match inst.part("RATIONAL_B_SPLINE_SURFACE") {
                Some(w) => {
                    let rows = arg_list(id, w, 0)?;
                    let mut out = Vec::with_capacity(rows.len());
                    for row in rows {
                        let Parameter::List(row) = row else {
                            return Err(malformed(id, w, 0, "a list of lists of weights"));
                        };
                        out.push(
                            row.iter()
                                .map(as_real)
                                .collect::<Option<Vec<f64>>>()
                                .ok_or_else(|| malformed(id, w, 0, "finite weights"))?,
                        );
                    }
                    Some(out)
                }
                None => None,
            };
            return bspline_surface(id, u, v, pts, weights, work);
        }
        Err(StepError::Unsupported {
            id: Some(id),
            what: format!("the face surface {}", inst.name()),
        })
    }

    /// The point and its derivatives `[S, Su, Sv, Suu, Suv, Svv]` at `(u, v)`.
    pub(super) fn eval(&self, u: f64, v: f64) -> D2 {
        let z = Vec3::ZERO;
        match self {
            Surface::Plane(f) => [f.o + f.x * u + f.y * v, f.x, f.y, z, z, z],
            Surface::Cylinder { f, r } => {
                let (e, de) = f.radial(u);
                [f.o + e * *r + f.z * v, de * *r, f.z, e * -*r, z, z]
            }
            Surface::Cone { f, r, tan } => {
                let (e, de) = f.radial(u);
                let rho = r + v * tan;
                [
                    f.o + e * rho + f.z * v,
                    de * rho,
                    e * *tan + f.z,
                    e * -rho,
                    de * *tan,
                    z,
                ]
            }
            Surface::Sphere { f, r } => {
                let (e, de) = f.radial(u);
                let (s, c) = (m::sin(v), m::cos(v));
                [
                    f.o + e * (r * c) + f.z * (r * s),
                    de * (r * c),
                    (f.z * c - e * s) * *r,
                    e * -(r * c),
                    de * -(r * s),
                    (e * c + f.z * s) * -*r,
                ]
            }
            Surface::Torus { f, major, minor } => {
                let (e, de) = f.radial(u);
                let (s, c) = (m::sin(v), m::cos(v));
                let rho = major + minor * c;
                [
                    f.o + e * rho + f.z * (minor * s),
                    de * rho,
                    (f.z * c - e * s) * *minor,
                    e * -rho,
                    de * -(minor * s),
                    (e * c + f.z * s) * -*minor,
                ]
            }
            Surface::Revolution { f, curve } => {
                let [l, l1, l2] = curve.eval(v);
                let (s, c) = (m::sin(u), m::cos(u));
                // A vector w turned by u about z: (w·z) z + cos u w⊥ + sin u z × w⊥.
                let turn = |w: Vec3, s: f64, c: f64, along: f64| {
                    let a = w.dot(f.z);
                    let perp = w - f.z * a;
                    f.z * (a * along) + perp * c + f.z.cross(perp) * s
                };
                let w = l - f.o;
                [
                    f.o + turn(w, s, c, 1.0),
                    turn(w, c, -s, 0.0),
                    turn(l1, s, c, 1.0),
                    turn(w, -s, -c, 0.0),
                    turn(l1, c, -s, 0.0),
                    turn(l2, s, c, 1.0),
                ]
            }
            Surface::Extrusion { curve, d } => {
                let [l, l1, l2] = curve.eval(u);
                [l + *d * v, l1, *d, l2, z, z]
            }
            Surface::BSpline { s, periodic } => {
                let ((u0, u1), (v0, v1)) = s.domain();
                let wrap = |x: f64, lo: f64, hi: f64, on: bool| {
                    if on {
                        lo + (x - lo).rem_euclid(hi - lo)
                    } else {
                        x
                    }
                };
                s.eval(wrap(u, u0, u1, periodic.0), wrap(v, v0, v1, periodic.1))
            }
        }
    }

    pub(super) fn point(&self, u: f64, v: f64) -> Vec3 {
        self.eval(u, v)[0]
    }

    /// The periods of u and v, where the parameter wraps around.
    pub(super) fn periods(&self) -> (Option<f64>, Option<f64>) {
        match self {
            Surface::Plane(_) => (None, None),
            Surface::Cylinder { .. }
            | Surface::Cone { .. }
            | Surface::Sphere { .. }
            | Surface::Revolution { .. } => (Some(TAU), None),
            Surface::Torus { .. } => (Some(TAU), Some(TAU)),
            Surface::Extrusion { curve, .. } => (curve.period(), None),
            Surface::BSpline { s, periodic } => {
                let ((u0, u1), (v0, v1)) = s.domain();
                (periodic.0.then_some(u1 - u0), periodic.1.then_some(v1 - v0))
            }
        }
    }

    /// The bounded parameter ranges (`None` where the parameter is unbounded or periodic).
    fn bounds(&self) -> (Option<Range>, Option<Range>) {
        let h = m::PI / 2.0;
        match self {
            Surface::Sphere { .. } => (None, Some((-h, h))),
            Surface::Revolution { curve, .. } => (None, curve.domain()),
            Surface::Extrusion { curve, .. } => (curve.domain(), None),
            Surface::BSpline { s, periodic } => {
                let (u, v) = s.domain();
                ((!periodic.0).then_some(u), (!periodic.1).then_some(v))
            }
            _ => (None, None),
        }
    }

    /// The lines of the domain the surface maps to single points (sphere poles, a cone's
    /// apex, a collapsed boundary row of a B-spline surface).
    pub(super) fn poles(&self) -> Vec<Pole> {
        match self {
            Surface::Sphere { f, r } => vec![
                Pole {
                    free: Free::U,
                    at: -m::PI / 2.0,
                    point: f.o - f.z * *r,
                },
                Pole {
                    free: Free::U,
                    at: m::PI / 2.0,
                    point: f.o + f.z * *r,
                },
            ],
            Surface::Cone { f, r, tan } => {
                let v = -r / tan;
                vec![Pole {
                    free: Free::U,
                    at: v,
                    point: f.o + f.z * v,
                }]
            }
            Surface::BSpline { s, periodic } => {
                let ((u0, u1), (v0, v1)) = s.domain();
                let size = s
                    .ctrl
                    .iter()
                    .flatten()
                    .map(|h| Vec3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]).length())
                    .fold(0.0_f64, f64::max)
                    .max(1.0);
                let collapsed = |pts: &[Vec3]| {
                    let &first = pts.first()?;
                    pts.iter()
                        .all(|&p| (p - first).length() <= 1e-9 * size)
                        .then_some(first)
                };
                let mut out = Vec::new();
                let samples = |k: usize, lo: f64, hi: f64| lo + (hi - lo) * (k as f64 / 8.0);
                if !periodic.0 {
                    for at in [u0, u1] {
                        let pts: Vec<Vec3> =
                            (0..=8).map(|k| s.eval(at, samples(k, v0, v1))[0]).collect();
                        if let Some(point) = collapsed(&pts) {
                            out.push(Pole {
                                free: Free::V,
                                at,
                                point,
                            });
                        }
                    }
                }
                if !periodic.1 {
                    for at in [v0, v1] {
                        let pts: Vec<Vec3> =
                            (0..=8).map(|k| s.eval(samples(k, u0, u1), at)[0]).collect();
                        if let Some(point) = collapsed(&pts) {
                            out.push(Pole {
                                free: Free::U,
                                at,
                                point,
                            });
                        }
                    }
                }
                out
            }
            _ => Vec::new(),
        }
    }

    /// Bounds on `|Suu|`, `|Svv|` and `|Suv|` over the parameter box, where they are known in
    /// closed form (`None` for B-spline and swept surfaces, which are sampled instead).
    pub(super) fn hessian(&self, u: (f64, f64), v: (f64, f64)) -> Option<[f64; 3]> {
        let max_cos = |a: f64, b: f64| {
            if b - a >= m::PI || ((a / m::PI).floor() != (b / m::PI).floor()) {
                1.0
            } else {
                m::cos(a).abs().max(m::cos(b).abs())
            }
        };
        let max_sin = |a: f64, b: f64| max_cos(a - m::PI / 2.0, b - m::PI / 2.0);
        let _ = u; // No surface read in closed form has second derivatives that vary with u.
        match self {
            Surface::Plane(_) => Some([0.0; 3]),
            Surface::Cylinder { r, .. } => Some([*r, 0.0, 0.0]),
            Surface::Cone { r, tan, .. } => {
                let rho = (r + v.0 * tan).abs().max((r + v.1 * tan).abs());
                Some([rho, 0.0, tan.abs()])
            }
            Surface::Sphere { r, .. } => Some([r * max_cos(v.0, v.1), *r, r * max_sin(v.0, v.1)]),
            Surface::Torus { major, minor, .. } => {
                // major + minor cos v > 0 (minor < major) is largest where cos v is: 1 when the
                // interval holds a multiple of 2π.
                let cos_hi = if v.1 - v.0 >= TAU || (v.0 / TAU).floor() != (v.1 / TAU).floor() {
                    1.0
                } else {
                    m::cos(v.0).max(m::cos(v.1))
                };
                Some([major + minor * cos_hi, *minor, minor * max_sin(v.0, v.1)])
            }
            _ => None,
        }
    }

    /// The parameters of `p` (canonical in a periodic parameter: `(-π, π]` for angles) and its
    /// distance from the surface point there. `hint` is a nearby parameter pair, if any; the
    /// grid search runs when it is missing or Newton's method from it lands farther than
    /// `near`.
    pub(super) fn invert(
        &self,
        p: Vec3,
        hint: Option<(f64, f64)>,
        near: f64,
        work: &mut Work,
    ) -> Result<(f64, f64, f64), StepError> {
        work.charge(1)?;
        let analytic = match self {
            Surface::Plane(f) => {
                let l = f.local(p);
                Some((l.x, l.y))
            }
            Surface::Cylinder { f, .. } => {
                let l = f.local(p);
                Some((m::atan2(l.y, l.x), l.z))
            }
            Surface::Cone { f, r, tan } => {
                let l = f.local(p);
                let rho = r + l.z * tan;
                let u = if rho >= 0.0 {
                    m::atan2(l.y, l.x)
                } else {
                    m::atan2(-l.y, -l.x)
                };
                Some((u, l.z))
            }
            Surface::Sphere { f, .. } => {
                let l = f.local(p);
                let rad = (l.x * l.x + l.y * l.y).sqrt();
                Some((m::atan2(l.y, l.x), m::atan2(l.z, rad)))
            }
            Surface::Torus { f, major, .. } => {
                let l = f.local(p);
                let rad = (l.x * l.x + l.y * l.y).sqrt() - major;
                Some((m::atan2(l.y, l.x), m::atan2(l.z, rad)))
            }
            _ => None,
        };
        if let Some((u, v)) = analytic {
            return Ok((u, v, (self.point(u, v) - p).length()));
        }
        if let Some(h) = hint {
            let (u, v, d) = self.newton(p, h, work)?;
            if d <= near {
                return Ok((u, v, d));
            }
        }
        let mut best = (f64::INFINITY, 0.0, 0.0);
        for seed in self.seeds(work)? {
            let d = (self.point(seed.0, seed.1) - p).length();
            if d < best.0 {
                best = (d, seed.0, seed.1);
            }
        }
        let (u, v, d) = self.newton(p, (best.1, best.2), work)?;
        if d <= best.0 {
            Ok((u, v, d))
        } else {
            Ok((best.1, best.2, best.0))
        }
    }

    /// A grid of parameter pairs over the surface: a few per knot span of a B-spline, a few per
    /// break of a swept curve.
    fn seeds(&self, work: &mut Work) -> Result<Vec<(f64, f64)>, StepError> {
        let line = |breaks: Vec<f64>, cap: usize| -> Vec<f64> {
            let spans = breaks.len().saturating_sub(1).max(1);
            let per = (cap / spans).clamp(1, 6);
            let mut out = Vec::new();
            for w in breaks.windows(2) {
                let [a, b] = w else { continue };
                for i in 0..per {
                    out.push(a + (b - a) * (i as f64 / per as f64));
                }
            }
            if let Some(&l) = breaks.last() {
                out.push(l);
            }
            out
        };
        let periodic = |n: usize| {
            (0..n)
                .map(|i| TAU * i as f64 / n as f64)
                .collect::<Vec<_>>()
        };
        let curve_breaks = |c: &Curve| -> Vec<f64> {
            match c.domain() {
                Some((lo, hi)) => {
                    let mut b = vec![lo];
                    b.extend(c.breaks(lo, hi));
                    b.push(hi);
                    b
                }
                None => vec![0.0, TAU],
            }
        };
        let (us, vs) = match self {
            Surface::BSpline { s, .. } => (line(s.u.breaks(), 40), line(s.v.breaks(), 40)),
            Surface::Revolution { curve, .. } => (periodic(16), line(curve_breaks(curve), 40)),
            Surface::Extrusion { curve, d } => {
                if curve.domain().is_none() && curve.period().is_none() {
                    return Err(StepError::Unsupported {
                        id: None,
                        what: "a linear extrusion of an unbounded curve".into(),
                    });
                }
                // v follows from u: the seeds are along the curve at v = 0, and Newton finds v.
                let _ = d;
                (line(curve_breaks(curve), 200), vec![0.0])
            }
            _ => (vec![0.0], vec![0.0]),
        };
        if matches!(self, Surface::Revolution { curve, .. } if curve.domain().is_none() && curve.period().is_none())
        {
            return Err(StepError::Unsupported {
                id: None,
                what: "a surface of revolution of an unbounded curve".into(),
            });
        }
        work.charge((us.len() * vs.len()) as u64)?;
        Ok(us
            .iter()
            .flat_map(|&u| vs.iter().map(move |&v| (u, v)))
            .collect())
    }

    /// Newton's method on the squared distance from `start`, kept inside bounded parameter
    /// ranges.
    fn newton(
        &self,
        p: Vec3,
        start: (f64, f64),
        work: &mut Work,
    ) -> Result<(f64, f64, f64), StepError> {
        let (bu, bv) = self.bounds();
        let clamp = |x: f64, b: Option<(f64, f64)>| match b {
            Some((lo, hi)) => x.clamp(lo, hi),
            None => x,
        };
        let (mut u, mut v) = start;
        let mut best = (f64::INFINITY, u, v);
        for _ in 0..NEWTON_STEPS {
            work.charge(1)?;
            let [s, su, sv, suu, suv, svv] = self.eval(u, v);
            let r = s - p;
            let d = r.length();
            if d < best.0 {
                best = (d, u, v);
            }
            let (g0, g1) = (r.dot(su), r.dot(sv));
            let j00 = su.dot(su) + r.dot(suu);
            let j01 = su.dot(sv) + r.dot(suv);
            let j11 = sv.dot(sv) + r.dot(svv);
            let det = j00 * j11 - j01 * j01;
            if det.is_nan() || det.abs() <= 1e-300 {
                break;
            }
            let du = (j11 * g0 - j01 * g1) / det;
            let dv = (j00 * g1 - j01 * g0) / det;
            if !(du.is_finite() && dv.is_finite()) {
                break;
            }
            let (nu, nv) = (clamp(u - du, bu), clamp(v - dv, bv));
            let moved = (su * (nu - u) + sv * (nv - v)).length();
            u = nu;
            v = nv;
            if moved <= 1e-13 * (1.0 + s.length()) {
                break;
            }
        }
        let d = (self.point(u, v) - p).length();
        if d < best.0 {
            best = (d, u, v);
        }
        Ok((best.1, best.2, best.0))
    }
}

/// The control points of a B-spline surface (a list of lists at attribute `i`).
fn grid(index: &Index<'_>, id: u64, r: &Record, i: usize) -> Result<Vec<Vec<Vec3>>, StepError> {
    let rows = arg_list(id, r, i)?;
    let mut out = Vec::with_capacity(rows.len());
    let mut count = 0usize;
    for row in rows {
        let Parameter::List(row) = row else {
            return Err(malformed(id, r, i, "a list of lists of points"));
        };
        count = count.saturating_add(row.len());
        if count > MAX_POINTS {
            return Err(StepError::TooLarge {
                what: "control points in a surface",
                limit: MAX_POINTS,
            });
        }
        let pts = row
            .iter()
            .map(|p| {
                let pid = as_ref(p).ok_or_else(|| malformed(id, r, i, "a list of points"))?;
                point(index, pid)
            })
            .collect::<Result<Vec<_>, _>>()?;
        out.push(pts);
    }
    let nv = out.first().map_or(0, Vec::len);
    if out.iter().any(|row| row.len() != nv) {
        return Err(malformed(id, r, i, "rows of equal length"));
    }
    Ok(out)
}

fn bspline_surface(
    id: u64,
    u: Knots,
    v: Knots,
    pts: Vec<Vec<Vec3>>,
    weights: Option<Vec<Vec<f64>>>,
    work: &mut Work,
) -> Result<Surface, StepError> {
    let mut ctrl = Vec::with_capacity(pts.len());
    for (i, row) in pts.into_iter().enumerate() {
        let wrow = weights.as_ref().map(|w| w.get(i));
        let mut out = Vec::with_capacity(row.len());
        for (j, p) in row.into_iter().enumerate() {
            let w = match wrow {
                None => 1.0,
                Some(r) => r.and_then(|r| r.get(j)).copied().unwrap_or(f64::NAN),
            };
            if w.is_nan() || w <= 0.0 {
                return Err(StepError::Unsupported {
                    id: Some(id),
                    what: "a rational B-spline surface whose weights are not one positive number per control point".into(),
                });
            }
            out.push(hom(p, w));
        }
        ctrl.push(out);
    }
    if weights.as_ref().is_some_and(|w| w.len() != ctrl.len()) {
        return Err(StepError::Unsupported {
            id: Some(id),
            what: "a rational B-spline surface with more rows of weights than of points".into(),
        });
    }
    let s = BSurface { u, v, ctrl };
    let periodic = closed(&s, work)?;
    Ok(Surface::BSpline { s, periodic })
}

/// Whether a B-spline surface closes up in u and in v: its boundary curves at both ends of the
/// parameter coincide (sampled at 17 points, within 1e-9 of the surface's size).
fn closed(s: &BSurface, work: &mut Work) -> Result<(bool, bool), StepError> {
    let ((u0, u1), (v0, v1)) = s.domain();
    let size = s
        .ctrl
        .iter()
        .flatten()
        .map(|h| Vec3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]).length())
        .fold(0.0_f64, f64::max)
        .max(1.0);
    work.charge(68)?;
    let at = |k: usize, lo: f64, hi: f64| lo + (hi - lo) * (k as f64 / 16.0);
    let along = |f: &dyn Fn(f64) -> (Vec3, Vec3), lo: f64, hi: f64| {
        (0..=16).all(|k| {
            let (a, b) = f(at(k, lo, hi));
            (a - b).length() <= 1e-9 * size
        })
    };
    let cu = along(&|v| (s.eval(u0, v)[0], s.eval(u1, v)[0]), v0, v1);
    let cv = along(&|u| (s.eval(u, v0)[0], s.eval(u, v1)[0]), u0, u1);
    Ok((cu, cv))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fr() -> Frame {
        Frame {
            o: Vec3::new(1.0, 2.0, 3.0),
            x: Vec3::new(0.0, 1.0, 0.0),
            y: Vec3::new(0.0, 0.0, 1.0),
            z: Vec3::new(1.0, 0.0, 0.0),
        }
    }

    fn surfaces() -> Vec<Surface> {
        let f = fr();
        vec![
            Surface::Plane(f),
            Surface::Cylinder { f, r: 4.0 },
            Surface::Cone {
                f,
                r: 2.0,
                tan: 0.5,
            },
            Surface::Sphere { f, r: 3.0 },
            Surface::Torus {
                f,
                major: 5.0,
                minor: 1.5,
            },
            Surface::Revolution {
                f,
                curve: Box::new(Curve::Circle {
                    f: Frame {
                        o: Vec3::new(1.0, 7.0, 3.0),
                        x: Vec3::new(0.0, 1.0, 0.0),
                        y: Vec3::new(1.0, 0.0, 0.0),
                        z: Vec3::new(0.0, 0.0, -1.0),
                    },
                    r: 1.0,
                }),
            },
            Surface::Extrusion {
                curve: Box::new(Curve::Ellipse { f, a: 3.0, b: 2.0 }),
                d: Vec3::new(1.0, 0.0, 0.5),
            },
        ]
    }

    #[test]
    fn derivatives_match_differences() {
        let h = 1e-6;
        for s in surfaces() {
            for (u, v) in [(0.3, 0.4), (2.0, -0.7), (-1.0, 1.2)] {
                let d = s.eval(u, v);
                let pu = |du: f64| s.eval(u + du, v);
                let pv = |dv: f64| s.eval(u, v + dv);
                let fd = [
                    (pu(h)[0] - pu(-h)[0]) * (0.5 / h),
                    (pv(h)[0] - pv(-h)[0]) * (0.5 / h),
                    (pu(h)[1] - pu(-h)[1]) * (0.5 / h),
                    (pv(h)[1] - pv(-h)[1]) * (0.5 / h),
                    (pv(h)[2] - pv(-h)[2]) * (0.5 / h),
                ];
                for (k, a) in [d[1], d[2], d[3], d[4], d[5]].iter().enumerate() {
                    assert!((*a - fd[k]).length() < 1e-5, "{s:?} {k}: {a} {}", fd[k]);
                }
            }
        }
    }

    #[test]
    fn inversion_finds_the_parameters() {
        let mut work = Work::new(u64::MAX);
        for s in surfaces() {
            for (u, v) in [(0.3, 0.4), (2.0, -0.7), (-1.0, 1.2)] {
                let p = s.point(u, v);
                let (_, _, d) = s.invert(p, None, 1e-9, &mut work).unwrap();
                assert!(d < 1e-9, "{s:?} at {u} {v}: {d}");
            }
        }
    }

    #[test]
    fn hessian_bounds_hold() {
        for s in surfaces().into_iter().take(5) {
            let (u0, v0) = (0.2, -0.4);
            let (u1, v1) = (1.1, 0.9);
            let [a, b, c] = s.hessian((u0, u1), (v0, v1)).unwrap();
            for i in 0..=10 {
                for j in 0..=10 {
                    let u = u0 + (u1 - u0) * f64::from(i) / 10.0;
                    let v = v0 + (v1 - v0) * f64::from(j) / 10.0;
                    let d = s.eval(u, v);
                    assert!(d[3].length() <= a + 1e-12, "{s:?}");
                    assert!(d[5].length() <= b + 1e-12, "{s:?}");
                    assert!(d[4].length() <= c + 1e-12, "{s:?}");
                }
            }
        }
    }

    #[test]
    fn surfaces_are_oriented_by_the_standard() {
        // Su × Sv points away from the axis of the cylinder, sphere and torus.
        for s in surfaces().into_iter().skip(1).take(4) {
            let d = s.eval(0.7, 0.3);
            let n = d[1].cross(d[2]);
            let f = fr();
            let off = d[0] - f.o;
            let radial = off - f.z * off.dot(f.z);
            assert!(n.dot(radial) > 0.0, "{s:?}");
        }
    }
}
