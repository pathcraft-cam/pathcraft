//! The cylinder that selected faces of a mesh lie on (M5.53, D139; architecture §3 "A thread's
//! faces"): its axis, diameter and extent along the axis, and whether the faces bound a hole
//! (their normals point at the axis) or a boss (away from it). A `thread` on a 3D part's faces
//! reads its target from it.
//!
//! Source: a cylinder's surface normals are perpendicular to its axis (M. P. do Carmo,
//! "Differential Geometry of Curves and Surfaces", 1976, §3-2), so the axis is the cross product
//! of the two least parallel facet normals, and every normal is checked against it. The section
//! is a circle fitted to the vertices projected onto the plane across the axis by the algebraic
//! least-squares fit of I. Kåsa ("A circle fitting procedure and its error analysis", IEEE
//! Transactions on Instrumentation and Measurement IM-25(1), 1976), exact for points on a circle;
//! every vertex is then checked against the fitted radius. A tessellation's vertices lie on the
//! surface it approximates (a STEP face's on the exact cylinder, an STL's as it was written), so
//! the fit is the surface's, not the facets' inscribed polygon.
//!
//! **Rule 7.** The axis is whatever the faces say; nothing here assumes +Z. The caller decides
//! which axes it supports (a `thread` takes +Z only, `unsupported_axis_mode` otherwise). The
//! axis's sign is canonical: z > 0, or z = 0 and y > 0, or z = y = 0 and x > 0.
//!
//! **Hostile input** (AGENTS.md rule 3). Triangle indices come from a job: each is looked up with
//! `get()`, an unknown one is an error naming it. The work and memory are linear in the selected
//! triangles; nothing panics or indexes unchecked.

use crate::Mesh;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::collections::BTreeSet;
use std::fmt;

/// Normals within this of perpendicular to the axis, and the axis found from two normals at
/// least this far from parallel, in radians (0.01°, the owner's value, D139).
pub const ANGLE_TOL: f64 = 0.01 * std::f64::consts::PI / 180.0;
/// Every vertex within this of the fitted radius, mm (the owner's value, D139).
pub const RADIAL_TOL: f64 = 1e-3;

/// Which side of its surface the material lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CylinderSide {
    /// The normals point at the axis: the material is outside the cylinder (a drilled hole).
    Hole,
    /// The normals point away from the axis: the material is inside (a boss, a stud).
    Boss,
}

/// The cylinder the faces lie on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cylinder {
    pub side: CylinderSide,
    /// The axis's point at the faces' lowest extent along the axis.
    pub base: Vec3,
    /// The axis direction (sign canonical, module note).
    pub axis: UnitVec3,
    /// mm.
    pub diameter: f64,
    /// The faces' extent along the axis from `base`, mm (≥ 0).
    pub length: f64,
}

/// Why the faces are not one cylinder. `face` is an index into the caller's list of faces.
#[derive(Debug, Clone, PartialEq)]
pub enum CylinderError {
    /// No face, or no triangle of any area among them.
    Empty,
    /// A triangle index past the mesh.
    UnknownTriangle { face: usize, triangle: usize },
    /// Every normal is parallel: the faces are planar.
    Planar,
    /// A triangle whose normal is not across the axis.
    NotAcrossAxis { face: usize, triangle: usize },
    /// The vertices are on no circle across the axis (collinear in section).
    NoCircle,
    /// A vertex off the fitted radius by `off` mm.
    OffRadius {
        face: usize,
        triangle: usize,
        off: f64,
    },
    /// Triangles facing the axis and others facing away: not one hole or one boss.
    MixedSides { face: usize, triangle: usize },
}

impl fmt::Display for CylinderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CylinderError::Empty => write!(f, "no triangle of any area among the faces"),
            CylinderError::UnknownTriangle { face, triangle } => {
                write!(f, "face {face}: triangle {triangle} is past the mesh")
            }
            CylinderError::Planar => write!(f, "the faces are planar, not a cylinder"),
            CylinderError::NotAcrossAxis { face, triangle } => write!(
                f,
                "face {face}: triangle {triangle} does not face across the cylinder's axis"
            ),
            CylinderError::NoCircle => {
                write!(f, "the faces' section across their axis is no circle")
            }
            CylinderError::OffRadius {
                face,
                triangle,
                off,
            } => write!(
                f,
                "face {face}: triangle {triangle} lies {off:.4} mm off the faces' cylinder"
            ),
            CylinderError::MixedSides { face, triangle } => write!(
                f,
                "face {face}: triangle {triangle} faces the other way: the faces are not one \
                 hole or one boss"
            ),
        }
    }
}

impl std::error::Error for CylinderError {}

/// A selected triangle: where it came from, its corners and its area-weighted normal.
struct Tri {
    face: usize,
    index: usize,
    corners: [u32; 3],
    p: [Vec3; 3],
    normal: Vec3,
}

/// The cylinder that `faces` (each a list of triangle indices of `mesh`) lie on.
pub fn fit(mesh: &Mesh, faces: &[&[usize]]) -> Result<Cylinder, CylinderError> {
    let mut tris = Vec::new();
    for (face, list) in faces.iter().enumerate() {
        for &index in list.iter() {
            let corners = *mesh
                .triangles()
                .get(index)
                .ok_or(CylinderError::UnknownTriangle {
                    face,
                    triangle: index,
                })?;
            let p = mesh.triangle(index).ok_or(CylinderError::UnknownTriangle {
                face,
                triangle: index,
            })?;
            let [a, b, c] = p;
            let normal = (b - a).cross(c - a);
            if normal.length() > 0.0 && normal.is_finite() {
                tris.push(Tri {
                    face,
                    index,
                    corners,
                    p,
                    normal,
                });
            }
        }
    }
    let first = tris.first().ok_or(CylinderError::Empty)?;
    let n0 = unit(first.normal).ok_or(CylinderError::Empty)?;
    // The normal least parallel to the first: the axis is across both.
    let mut best = (0.0, Vec3::new(0.0, 0.0, 0.0));
    for t in &tris {
        if let Some(n) = unit(t.normal) {
            let c = n0.cross(n);
            if c.length() > best.0 {
                best = (c.length(), c);
            }
        }
    }
    if best.0 < m::sin(ANGLE_TOL) {
        return Err(CylinderError::Planar);
    }
    let axis = canonical(unit(best.1).ok_or(CylinderError::Planar)?);
    for t in &tris {
        let n = unit(t.normal).ok_or(CylinderError::Empty)?;
        if n.dot(axis).abs() > m::sin(ANGLE_TOL) {
            return Err(CylinderError::NotAcrossAxis {
                face: t.face,
                triangle: t.index,
            });
        }
    }
    // A basis of the plane across the axis.
    let helper = if axis.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = unit(axis.cross(helper)).ok_or(CylinderError::Planar)?;
    let v = axis.cross(u);
    // Each vertex once, in index order (deterministic).
    let mut seen = BTreeSet::new();
    let mut pts = Vec::new();
    for t in &tris {
        for (k, p) in t.corners.iter().zip(t.p.iter()) {
            if seen.insert(*k) {
                pts.push(*p);
            }
        }
    }
    let (cu, cv, r) = kasa(&pts, u, v).ok_or(CylinderError::NoCircle)?;
    let centre = u * cu + v * cv;
    // Along the axis: the extent, and each vertex's radius checked.
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for t in &tris {
        for p in t.p {
            let off = (radial(p, axis, centre).length() - r).abs();
            if off > RADIAL_TOL {
                return Err(CylinderError::OffRadius {
                    face: t.face,
                    triangle: t.index,
                    off,
                });
            }
            let h = p.dot(axis);
            lo = lo.min(h);
            hi = hi.max(h);
        }
    }
    // The side: every triangle's normal against the direction from the axis.
    let mut side = None;
    for t in &tris {
        let [a, b, c] = t.p;
        let mid = (a + b + c) * (1.0 / 3.0);
        let s = if t.normal.dot(radial(mid, axis, centre)) > 0.0 {
            CylinderSide::Boss
        } else {
            CylinderSide::Hole
        };
        match side {
            None => side = Some(s),
            Some(x) if x != s => {
                return Err(CylinderError::MixedSides {
                    face: t.face,
                    triangle: t.index,
                });
            }
            Some(_) => {}
        }
    }
    let side = side.ok_or(CylinderError::Empty)?;
    let base = centre + axis * lo;
    let axis = UnitVec3::new(axis).ok_or(CylinderError::Planar)?;
    Ok(Cylinder {
        side,
        base,
        axis,
        diameter: 2.0 * r,
        length: hi - lo,
    })
}

/// `p`'s offset from the axis through `centre` (a point of the plane across the axis through
/// the origin), across the axis.
fn radial(p: Vec3, axis: Vec3, centre: Vec3) -> Vec3 {
    let d = p - centre;
    d - axis * d.dot(axis)
}

fn unit(v: Vec3) -> Option<Vec3> {
    let l = v.length();
    (l > 0.0 && l.is_finite()).then(|| v * (1.0 / l))
}

fn canonical(a: Vec3) -> Vec3 {
    let flip = a.z < 0.0 || (a.z == 0.0 && (a.y < 0.0 || (a.y == 0.0 && a.x < 0.0)));
    if flip { -a } else { a }
}

/// Kåsa's fit of a circle to the points' coordinates in the basis `u`, `v`: its centre and
/// radius. The points are shifted to their mean first, which keeps the normal equations well
/// conditioned far from the origin.
fn kasa(pts: &[Vec3], u: Vec3, v: Vec3) -> Option<(f64, f64, f64)> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let xy: Vec<(f64, f64)> = pts.iter().map(|p| (p.dot(u), p.dot(v))).collect();
    let nf = n as f64;
    let mx = xy.iter().map(|p| p.0).sum::<f64>() / nf;
    let my = xy.iter().map(|p| p.1).sum::<f64>() / nf;
    // Minimise Σ (x² + y² + D x + E y + F)²: the normal equations in D, E, F.
    let (mut sxx, mut sxy, mut syy, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut sxz, mut syz, mut sz) = (0.0, 0.0, 0.0);
    for &(x0, y0) in &xy {
        let (x, y) = (x0 - mx, y0 - my);
        let z = x * x + y * y;
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sx += x;
        sy += y;
        sxz += x * z;
        syz += y * z;
        sz += z;
    }
    let m = [[sxx, sxy, sx], [sxy, syy, sy], [sx, sy, nf]];
    let rhs = [-sxz, -syz, -sz];
    let [d, e, f] = solve3(m, rhs)?;
    let (cx, cy) = (-d / 2.0, -e / 2.0);
    let r2 = cx * cx + cy * cy - f;
    if !(r2 > 0.0 && r2.is_finite()) {
        return None;
    }
    Some((cx + mx, cy + my, r2.sqrt()))
}

/// Cramer's rule; `None` for a (nearly) singular matrix.
fn solve3(m: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| {
        let [[a, b, c], [d, e, f], [g, h, i]] = m;
        a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    };
    let d = det(m);
    let scale = m.iter().flatten().map(|x| x.abs()).fold(0.0, f64::max);
    if !(d.is_finite() && d.abs() > 1e-12 * scale * scale * scale) {
        return None;
    }
    let col = |k: usize| {
        let mut c = m;
        for (row, &bv) in c.iter_mut().zip(b.iter()) {
            if let Some(x) = row.get_mut(k) {
                *x = bv;
            }
        }
        det(c) / d
    };
    let out = [col(0), col(1), col(2)];
    out.iter().all(|x| x.is_finite()).then_some(out)
}

#[cfg(test)]
#[path = "cylinder_tests.rs"]
mod tests;
