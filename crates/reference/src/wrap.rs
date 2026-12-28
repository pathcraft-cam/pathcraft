//! The part a wrapped 2D job is verified against without `verify_part` (D36, D69; architecture
//! §12.1, "Wrapped 2.5D"; roadmap M7.7): the cylinder minus what each wrapped operation
//! removes, as a closed mesh in the workpiece frame. It reads the job and the drawing alone, its
//! own reading of the wrap (D33), never `strategy::wrap`.
//!
//! Source: the map is the unrolling of a cylinder, an isometry of the plane onto it (M. P. do
//! Carmo, "Differential Geometry of Curves and Surfaces", Prentice-Hall 1976, §4-2, Example 2):
//! drawing point (x, s) at depth d lies at `O + x·u + (r_w − d)·R_u(−s/r_w)·Ẑ` (D145), with u the
//! rotary joint's unit direction (sign included), O the WCS origin on the axis (D63) and
//! R_u(a) the right-hand turn about u. That is the point under the tool when the joint stands at
//! s/r_w rad (pathcraft-kin: the tool axis of a part-side joint at angle a is R_u(−a)·Ẑ), s = 0 is
//! the top (+Z), and the drawing is not mirrored seen from outside: (u, ∂p/∂s, outward normal)
//! is right-handed whatever u's sign.
//!
//! What a flat end mill of radius R removes, with its axis radial (through and perpendicular to
//! the rotary axis) and its centre at drawing point c: on the cylinder of radius ρ, unrolled by
//! s = r_w·φ, the points (x, s) with (x − c_x)² + (ρ·sin((s − c_s)/r_w))² ≤ R², the same shape
//! wherever c is, since turning about the axis shifts s. So the removal at radius ρ is the
//! Minkowski sum of the cutter's centres with that footprint (R. Schneider, "Convex Bodies: The
//! Brunn–Minkowski Theory", 2nd ed., Cambridge 2014, §3.1), and its walls are the cutter's side,
//! parallel to the tool axis where it cut (architecture §12.1), not radial: a slot keeps its
//! width at every depth and so widens in s below the surface. Across the axis the footprint
//! spans r_w·asin(R/ρ) instead of R. The drawn region is read as the cutter's centres grown by
//! R (the plane's reading, D36), so each edge moves out by the footprint's support less R, in
//! closed form ([`chain`]).
//!
//! What the reference adds to a removal beyond the cut, from the wrap: at most
//! [`derive::LINEAR_TOL`] at every wall (a material corner's bound, a facet's departure from the
//! cylinder, the facets between two radii; [`chain::SHARE`], [`chain::LEVEL_SHARE`]), never
//! less than the cut. A drawing's arcs and a profile's band add what they add on the plane.
//!
//! The floor is the cylinder ρ = r_w − d ([`floor_radius`], D144): what a pass along
//! the axis leaves above it (the flat bottom is a chord) is leftover, never a gouge.
//!
//! Where it stops: every wrapped operation of the setup is a pocket, an inside profile, a
//! profile on the curves or a drill on one joint and radius; removals lie strictly between the
//! cylinder's end faces and do not overlap one another; a region spans at most the
//! circumference, and one that closes across the seam (its two edges there one apart by the
//! circumference, within [`derive::LINEAR_TOL`]) runs all the way around. The rest is
//! `unsupported` with its pointer (rule 2).

mod build;
pub mod chain;

use pathcraft_geom::POINT_EPS;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_job::OpKind;
use pathcraft_job::ProfileSide;
use pathcraft_job::ToolAxis;
use pathcraft_job::rotary;
use pathcraft_mesh::Mesh;

pub use chain::Ring;

use crate::Error;
use crate::PartView;
use crate::code;
use crate::derive::LINEAR_TOL;
use crate::derive::MAX_POINTS_PER_CURVE;
use crate::derive::MAX_SEGMENTS;
use crate::derive::Removal as PlaneRemoval;
use crate::select;

/// The cylinder a wrapped setup's drawings lie on, in the workpiece frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cylinder {
    /// The rotary joint's unit direction (perpendicular to Z), through the WCS origin.
    pub axis: Vec3,
    /// The wrap radius r_w (mm): the operations' `radius`, else the stock cylinder's.
    pub radius: f64,
    /// The cylinder's ends along the axis (drawing x, mm), `x0 < x1`.
    pub x0: f64,
    pub x1: f64,
}

impl Cylinder {
    /// The unrolled cylinder's length around: 2π·r_w.
    pub fn circumference(&self) -> f64 {
        2.0 * std::f64::consts::PI * self.radius
    }

    /// The point of drawing coordinates (`x`, `s`) at distance `rho` from the axis (D145).
    pub fn point(&self, x: f64, s: f64, rho: f64) -> Vec3 {
        let u = self.axis;
        let z = Vec3::new(0.0, 0.0, 1.0);
        let w = u.cross(z);
        let th = s / self.radius;
        let (c, sn) = (m::cos(th), m::sin(th));
        Vec3::new(
            x * u.x + rho * (c * z.x - sn * w.x),
            x * u.y + rho * (c * z.y - sn * w.y),
            x * u.z + rho * (c * z.z - sn * w.z),
        )
    }
}

/// The radius of a wrapped operation's floor: the cylinder ρ = r_w + `bottom` (`bottom` a radial
/// height below the wrap cylinder, negative). D144: the floor is the exact cylinder and depth is
/// measured radially; what a flat end mill's chord-shaped bottom leaves above it is leftover.
pub fn floor_radius(radius: f64, bottom: f64) -> f64 {
    radius + bottom
}

/// What one wrapped operation removes: its boundaries on the unrolled plane, its floor's radius
/// and its tool's radius.
#[derive(Debug, Clone, PartialEq)]
pub struct Removal {
    pub rings: Vec<Ring>,
    pub floor: f64,
    pub tool_r: f64,
    /// The operation's JSON pointer.
    pub at: String,
}

/// The cylinder of setup `setup`, whose enabled operations must all be wrapped about one joint
/// with one radius, on `machine`.
pub fn setup_cylinder(job: &Job, setup: usize, machine: &Machine) -> Result<Cylinder, Error> {
    let sp = format!("/setups/{setup}");
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| Error::new(code::INVALID_JOB, &sp, "no such setup"))?;
    let mut wrap: Option<(&str, Option<f64>)> = None;
    for (j, op) in s.operations.iter().enumerate() {
        if !op.enabled {
            continue;
        }
        let at = format!("{sp}/operations/{j}/tool_axis");
        let ToolAxis::Wrapped { joint, radius } = &op.tool_axis else {
            return Err(Error::new(
                code::UNSUPPORTED_AXIS_MODE,
                at,
                "the wrapped reference derives a setup whose operations are all wrapped",
            ));
        };
        match wrap {
            None => wrap = Some((joint.as_str(), *radius)),
            Some((jt, r)) => {
                if jt != joint || r.map(f64::to_bits) != radius.map(f64::to_bits) {
                    return Err(Error::new(
                        code::UNSUPPORTED,
                        at,
                        "the wrapped reference derives a setup wrapped about one joint with one \
                         radius",
                    ));
                }
            }
        }
    }
    let Some((_, radius)) = wrap else {
        return Err(Error::new(
            code::NOTHING_TO_CUT,
            format!("{sp}/operations"),
            "the setup has no enabled operation",
        ));
    };
    let (d, _) = rotary::setup_axis(s, machine).ok_or_else(|| {
        Error::new(
            code::INVALID_JOB,
            format!("{sp}/workholding"),
            "a wrapped drawing needs rotary workholding on a rotary joint of the machine",
        )
    })?;
    let u = Vec3::new(d[0], d[1], d[2]);
    if u.z != 0.0 || !u.is_finite() {
        return Err(Error::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{sp}/workholding"),
            "a wrapped drawing needs a rotary axis perpendicular to the spindle (Z)",
        ));
    }
    let stock = rotary::StockSolid::of(&s.stock.shape).ok_or_else(|| {
        Error::new(
            code::UNSUPPORTED,
            format!("{sp}/stock/shape"),
            "the wrapped reference needs box or cylinder stock",
        )
    })?;
    let (origin, ua) = rotary::axis_in_job(s, machine, &stock).ok_or_else(|| {
        Error::new(
            code::INVALID_JOB,
            format!("{sp}/workholding"),
            "the setup's rotary axis cannot be placed",
        )
    })?;
    let along = |p: [f64; 3]| {
        (p[0] - origin[0]) * ua[0] + (p[1] - origin[1]) * ua[1] + (p[2] - origin[2]) * ua[2]
    };
    let (ends, own_r): (Vec<f64>, Option<f64>) = match stock {
        rotary::StockSolid::Cylinder {
            axis,
            center,
            radius,
            length,
        } => {
            let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
            let e = |t: f64| {
                [
                    center[0] + axis[0] / n * t * length / 2.0,
                    center[1] + axis[1] / n * t * length / 2.0,
                    center[2] + axis[2] / n * t * length / 2.0,
                ]
            };
            (vec![along(e(-1.0)), along(e(1.0))], Some(radius))
        }
        rotary::StockSolid::Box { min, max } => {
            let mut v = Vec::with_capacity(8);
            for c in 0..8 {
                let pick = |i: usize| if c >> i & 1 == 0 { min[i] } else { max[i] };
                v.push(along([pick(0), pick(1), pick(2)]));
            }
            (v, None)
        }
    };
    let rw = match (radius, own_r) {
        (Some(r), _) => r,
        (None, Some(r)) => {
            let off = rotary::cylinder_off_axis(s, machine);
            if !off.is_some_and(|o| o <= rotary::ON_AXIS_TOL) {
                return Err(Error::new(
                    code::INVALID_JOB,
                    format!("{sp}/stock/shape"),
                    "the stock cylinder lies off the rotary axis, so its radius is no wrap radius",
                ));
            }
            r
        }
        (None, None) => {
            return Err(Error::new(
                code::INVALID_JOB,
                format!("{sp}/stock/shape"),
                "a wrapped drawing needs a `radius` or cylinder stock on the axis",
            ));
        }
    };
    if !(rw.is_finite() && rw > 0.0) {
        return Err(Error::new(
            code::INVALID_VALUE,
            format!("{sp}/operations"),
            format!("the wrap radius must be a finite number above 0 (mm), is {rw}"),
        ));
    }
    let x0 = ends.iter().copied().fold(f64::INFINITY, f64::min);
    let x1 = ends.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !(x0.is_finite() && x1.is_finite() && x1 > x0) {
        return Err(Error::new(
            code::INVALID_VALUE,
            format!("{sp}/stock/shape"),
            "the stock has no length along the rotary axis",
        ));
    }
    // The part is the wrap cylinder: it must lie in the stock, or the reference would hold
    // material the stock never had (a false gouge). Inside it, the stock beyond is leftover.
    let past = || {
        Error::new(
            code::UNSUPPORTED,
            format!("{sp}/stock/shape"),
            format!(
                "the wrap cylinder (radius {rw} mm) reaches past the stock; the wrapped \
                 reference derives a part inside the stock"
            ),
        )
    };
    match stock {
        rotary::StockSolid::Cylinder { radius, .. } => {
            let off = rotary::cylinder_off_axis(s, machine);
            if !(off.is_some_and(|o| o <= rotary::ON_AXIS_TOL) && rw <= radius) {
                return Err(past());
            }
        }
        rotary::StockSolid::Box { min, max } => {
            let mid = (x0 + x1) / 2.0;
            let wrap = rotary::StockSolid::Cylinder {
                axis: ua,
                center: [
                    origin[0] + ua[0] * mid,
                    origin[1] + ua[1] * mid,
                    origin[2] + ua[2] * mid,
                ],
                radius: rw,
                length: x1 - x0,
            };
            let (lo, hi) = wrap.bbox();
            if (0..3).any(|i| lo[i] < min[i] || hi[i] > max[i]) {
                return Err(past());
            }
        }
    }
    Ok(Cylinder {
        axis: u,
        radius: rw,
        x0,
        x1,
    })
}

/// What each enabled operation of setup `setup` removes on cylinder `cyl`, in operation order.
/// `parts` gives each part's drawing in unrolled coordinates (x along the axis, y the arc
/// length at the wrap radius).
pub fn wrapped_removals<'p>(
    job: &Job,
    setup: usize,
    cyl: &Cylinder,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
) -> Result<Vec<Removal>, Error> {
    let Some(s) = job.setups.get(setup) else {
        return Ok(Vec::new());
    };
    let l = cyl.circumference();
    let mut out = Vec::new();
    for (j, op) in s.operations.iter().enumerate() {
        if !op.enabled {
            continue;
        }
        let at = format!("/setups/{setup}/operations/{j}");
        let tool_r = crate::tool_diameter(job, op, &at)? / 2.0;
        let bottom = op.heights.bottom.ok_or_else(|| {
            Error::new(
                code::INVALID_JOB,
                format!("{at}/heights/bottom"),
                "a wrapped operation needs heights.bottom",
            )
        })?;
        if !(bottom.is_finite() && bottom < 0.0) {
            return Err(Error::new(
                code::INVALID_VALUE,
                format!("{at}/heights/bottom"),
                format!(
                    "a wrapped operation's bottom is a radial height below the cylinder: \
                     finite and below 0, is {bottom}"
                ),
            ));
        }
        let floor = floor_radius(cyl.radius, bottom);
        if floor.is_nan() || floor <= tool_r {
            return Err(Error::new(
                code::UNSUPPORTED,
                format!("{at}/heights/bottom"),
                format!(
                    "the floor lies {floor} mm from the axis, within the tool's radius \
                     {tool_r} mm: the wrapped reference models floors farther out"
                ),
            ));
        }
        let geometry = format!("{at}/geometry");
        let unsupported = |what: &str| Error::new(code::UNSUPPORTED, &geometry, what);
        let mut drawn: Vec<Vec<Vec2>> = Vec::new();
        let mut rings: Vec<Ring> = Vec::new();
        match &op.kind {
            OpKind::Pocket(_) | OpKind::Drill(_) => {
                drawn = plane_rings(job, setup, j, parts)?;
            }
            OpKind::Profile(p) => match p.side {
                ProfileSide::Inside => drawn = plane_rings(job, setup, j, parts)?,
                ProfileSide::Outside => {
                    return Err(unsupported(
                        "a wrapped outside profile removes the cylinder up to its ends; the \
                         wrapped reference derives removals between the ends only",
                    ));
                }
                ProfileSide::On => {
                    let curves = crate::op_part(job, op)
                        .and_then(parts)
                        .and_then(|p| p.curves)
                        .ok_or_else(|| {
                            Error::new(
                                code::INVALID_VALUE,
                                format!("{at}/geometry/part"),
                                "this operation reads the curves of a 2D drawing (DXF or SVG)",
                            )
                        })?;
                    for (_, c) in select::curves(curves, &op.geometry.select, &at)? {
                        rings.extend(
                            band(c, tool_r + LINEAR_TOL, l)
                                .map_err(|e| unsupported(&format!("the wrapped profile: {e}")))?,
                        );
                    }
                }
            },
            _ => {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    format!("{at}/kind"),
                    "the wrapped reference derives pockets, profiles and drilling; set the \
                     setup's `verify_part` for this operation",
                ));
            }
        }
        for r in oriented(drawn).map_err(|e| Error::new(code::TOO_LARGE, &geometry, e))? {
            rings.extend(close_seam(r, l).map_err(|e| unsupported(&e))?);
        }
        for r in &mut rings {
            if r.pts.iter().any(|p| !p.is_finite()) {
                return Err(Error::new(
                    code::INVALID_VALUE,
                    &geometry,
                    "the drawing has a NaN or infinite coordinate",
                ));
            }
            // A coordinate so large that its neighbouring numbers lie further apart than
            // `geom`'s coincidence distance has lost its place around the cylinder.
            let coarse = |v: f64| f64::from_bits(v.abs().to_bits() + 1) - v.abs() > POINT_EPS;
            if r.pts.iter().any(|p| coarse(p.x) || coarse(p.y)) {
                return Err(unsupported(
                    "a drawing coordinate too large to place around the cylinder",
                ));
            }
            if r.period == 0.0 {
                let lo = r.pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                let hi = r.pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
                if hi - lo > l {
                    return Err(unsupported(&format!(
                        "a region spans {:.3} mm around the cylinder, more than its \
                         circumference {l:.3} mm",
                        hi - lo
                    )));
                }
            }
            // Start each ring in the first turn: copies one circumference apart cover the rest.
            let first = r.pts.first().map_or(0.0, |p| p.y);
            let lo = if r.period == 0.0 {
                r.pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min)
            } else {
                first
            };
            let turns = (lo / l).floor();
            if turns != 0.0 {
                for p in &mut r.pts {
                    p.y -= turns * l;
                }
            }
        }
        if rings.is_empty() {
            continue;
        }
        out.push(Removal {
            rings,
            floor,
            tool_r,
            at,
        });
    }
    Ok(out)
}

/// The part setup `setup` is verified against: its stock cylinder (or the `radius` cylinder)
/// minus what every wrapped operation removes. See [`setup_cylinder`] and
/// [`wrapped_removals`] for what it reads.
pub fn wrapped_part<'p>(
    job: &Job,
    setup: usize,
    machine: &Machine,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
) -> Result<Mesh, Error> {
    let cyl = setup_cylinder(job, setup, machine)?;
    let removals = wrapped_removals(job, setup, &cyl, parts)?;
    build::part(&cyl, &removals, &format!("/setups/{setup}"))
}

/// The part of cylinder `cyl` minus `removals`; `at` locates errors that belong to no one
/// operation.
pub fn part_of(cyl: &Cylinder, removals: &[Removal], at: &str) -> Result<Mesh, Error> {
    build::part(cyl, removals, at)
}

/// The rings the plane's reading gives operation `j` (crate `setup_cuts`): its regions or holes.
fn plane_rings<'p>(
    job: &Job,
    setup: usize,
    j: usize,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
) -> Result<Vec<Vec<Vec2>>, Error> {
    let mut cuts = Vec::new();
    crate::op_cuts(job, setup, j, parts, &[], &mut cuts)?;
    let mut rings = Vec::new();
    for c in cuts {
        match c.removal {
            PlaneRemoval::Inside(r) => rings.extend(r),
            _ => {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    format!("/setups/{setup}/operations/{j}"),
                    "the wrapped reference derives removals inside closed curves",
                ));
            }
        }
    }
    Ok(rings)
}

/// Twice the signed area of a closed ring.
fn area2(r: &[Vec2]) -> f64 {
    let n = r.len();
    (0..n)
        .map(|i| {
            let (a, b) = (r.get(i), r.get((i + 1) % n));
            a.zip(b).map_or(0.0, |(a, b)| a.cross(*b))
        })
        .sum()
}

/// Whether `p` lies inside closed ring `r` (even-odd crossing of the ray towards +x).
fn inside(r: &[Vec2], p: Vec2) -> bool {
    let n = r.len();
    let mut odd = false;
    for i in 0..n {
        let (Some(&a), Some(&b)) = (r.get(i), r.get((i + 1) % n)) else {
            continue;
        };
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > p.x {
                odd = !odd;
            }
        }
    }
    odd
}

/// Closed rings (even-odd) with the region on the left: an outer boundary (inside an even
/// number of the others) counter-clockwise, a hole clockwise. The points tested against rings
/// whose boxes hold them are capped at [`MAX_SEGMENTS`].
fn oriented(rings: Vec<Vec<Vec2>>) -> Result<Vec<Ring>, String> {
    let boxes: Vec<Option<pathcraft_geom::Aabb2>> = rings
        .iter()
        .map(|r| pathcraft_geom::Aabb2::from_points(r.iter().copied()))
        .collect();
    let mut work = 0usize;
    let mut depth = Vec::with_capacity(rings.len());
    for (i, r) in rings.iter().enumerate() {
        let mut d = 0;
        if let Some(&p) = r.first() {
            for (k, other) in rings.iter().enumerate() {
                if k == i
                    || !boxes
                        .get(k)
                        .copied()
                        .flatten()
                        .is_some_and(|b| b.contains(p))
                {
                    continue;
                }
                work = work.saturating_add(other.len());
                if work > MAX_SEGMENTS {
                    return Err(format!(
                        "nesting its curves takes more than {MAX_SEGMENTS} edge tests"
                    ));
                }
                if inside(other, p) {
                    d += 1;
                }
            }
        }
        depth.push(d);
    }
    Ok(rings
        .into_iter()
        .zip(depth)
        .map(|(mut r, d)| {
            let ccw = area2(&r) > 0.0;
            if ccw != (d % 2 == 0) {
                r.reverse();
            }
            Ring {
                pts: r,
                period: 0.0,
            }
        })
        .collect())
}

/// A closed ring as it lies on the cylinder: unchanged, or, where two of its edges lie one
/// circumference `l` apart in opposite directions (within [`LINEAR_TOL`]), the two boundaries
/// that run all the way around once those edges, which meet on the cylinder, are taken out.
fn close_seam(r: Ring, l: f64) -> Result<Vec<Ring>, String> {
    let p = &r.pts;
    let n = p.len();
    let lo = p.iter().map(|q| q.y).fold(f64::INFINITY, f64::min);
    let hi = p.iter().map(|q| q.y).fold(f64::NEG_INFINITY, f64::max);
    if n < 4 || hi - lo < l - 2.0 * LINEAR_TOL {
        return Ok(vec![r]);
    }
    let at = |i: usize| p.get(i % n).copied().unwrap_or_default();
    let near = |a: Vec2, b: Vec2| (a - b).length() <= LINEAR_TOL;
    let mut pairs = Vec::new();
    // Only edges at the bottom and at the top can pair: each scan is linear.
    let low: Vec<usize> = (0..n)
        .filter(|&i| at(i).y - lo <= LINEAR_TOL && at(i + 1).y - lo <= LINEAR_TOL)
        .collect();
    let high: Vec<usize> = (0..n)
        .filter(|&j| hi - at(j).y <= LINEAR_TOL && hi - at(j + 1).y <= LINEAR_TOL)
        .collect();
    if low.len().saturating_mul(high.len()) > MAX_SEGMENTS {
        return Err(format!(
            "matching its edges across the seam takes more than {MAX_SEGMENTS} pairs"
        ));
    }
    for &i in &low {
        let (a, b) = (at(i), at(i + 1));
        for &j in &high {
            let (c, d) = (at(j), at(j + 1));
            let w = Vec2::new(0.0, l);
            if near(c, b + w) && near(d, a + w) {
                pairs.push((i, j, l));
            }
        }
    }
    match pairs.as_slice() {
        [] => Ok(vec![r]),
        [(i, j, w)] => {
            // From the end of edge i to the start of edge j, which is that end one turn on.
            let path = |from: usize, to: usize| -> Vec<Vec2> {
                let mut v = Vec::new();
                let mut k = from;
                while k % n != to % n {
                    v.push(at(k));
                    k += 1;
                }
                v
            };
            let a = path(i + 1, *j);
            let b = path(j + 1, *i);
            if a.is_empty() || b.is_empty() {
                return Err("a region closes across the seam with no wall".to_owned());
            }
            Ok(vec![
                Ring { pts: a, period: *w },
                Ring {
                    pts: b,
                    period: -*w,
                },
            ])
        }
        _ => Err("a region meets itself across the seam more than once".to_owned()),
    }
}

/// The outline of the band a tool of radius `r` sweeps with its centre on curve `c` (a
/// profile on the curves): closed rings with the band on the left. Arcs about the curve's
/// vertices are circumscribed polygons within [`LINEAR_TOL`] outside the band (the removal
/// holds all the tool may cut). An open curve whose end lies one circumference `l` from its
/// start along the arc (within [`LINEAR_TOL`]) runs all the way around: its band is two
/// boundaries that repeat.
fn band(c: &Polyline, r: f64, l: f64) -> Result<Vec<Ring>, String> {
    let pts = c
        .linearize(LINEAR_TOL, MAX_POINTS_PER_CURVE)
        .map_err(|e| e.to_string())?;
    if pts.iter().any(|p| !p.is_finite()) {
        return Err("the drawing has a NaN or infinite coordinate".to_owned());
    }
    let mut p: Vec<Vec2> = Vec::with_capacity(pts.len());
    for q in pts {
        if p.last().is_none_or(|l: &Vec2| *l != q) {
            p.push(q);
        }
    }
    let mut closed = c.is_closed();
    if closed && p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    let mut period = 0.0;
    if !closed
        && let (Some(&a), Some(&b)) = (p.first(), p.last())
        && p.len() > 1
    {
        for w in [l, -l] {
            if (b - a - Vec2::new(0.0, w)).length() <= LINEAR_TOL {
                period = w;
                p.pop();
                closed = true;
            }
        }
    }
    let n = p.len();
    let least = if period != 0.0 {
        1
    } else if closed {
        3
    } else {
        2
    };
    if n < least {
        return Err("a curve too short to profile".to_owned());
    }
    let at = |i: isize| -> Vec2 {
        let m = n as isize;
        let k = i.rem_euclid(m);
        let turns = (i - k) / m;
        p.get(k as usize).copied().unwrap_or_default() + Vec2::new(0.0, period * turns as f64)
    };
    let dir = |i: isize| -> Vec2 {
        let e = at(i + 1) - at(i);
        e * (1.0 / e.length())
    };
    let max_step = 2.0 * m::acos(r / (r + LINEAR_TOL));
    // The circumscribed polygon of the arc about `o` from normal `from` turning
    // counter-clockwise by `sweep`, without its first point.
    let arc = |o: Vec2, from: Vec2, sweep: f64, out: &mut Vec<Vec2>| {
        let k = ((sweep / max_step).ceil().max(1.0)) as usize;
        let step = sweep / k as f64;
        let a0 = m::atan2(from.y, from.x);
        let far = r / m::cos(step / 2.0);
        for j in 0..k {
            let b = a0 + step * (j as f64 + 0.5);
            out.push(o + Vec2::new(m::cos(b), m::sin(b)) * far);
        }
        let e = a0 + sweep;
        out.push(o + Vec2::new(m::cos(e), m::sin(e)) * r);
    };
    // One side of the band: the curve's points offset by `side` (1: right, −1: left) along
    // `idx` (vertex indices in travel order), the band on the left of travel.
    let side = |idx: &[isize], sgn: f64, out: &mut Vec<Vec2>| -> Result<(), String> {
        let ends = !closed;
        for (q, &i) in idx.iter().enumerate() {
            let last = q + 1 == idx.len();
            if ends && (q == 0 || last) {
                continue;
            }
            // Travel along the side runs `sgn`·forward; its edges before and after vertex i.
            let (d0, d1) = if sgn > 0.0 {
                (dir(i - 1), dir(i))
            } else {
                (-dir(i), -dir(i - 1))
            };
            let nr0 = Vec2::new(d0.y, -d0.x);
            let nr1 = Vec2::new(d1.y, -d1.x);
            let o = at(i);
            let turn = d0.cross(d1);
            if turn > 0.0 {
                // Outside of the turn: the arc about the vertex.
                out.push(o + nr0 * r);
                let sweep = m::atan2(turn, d0.dot(d1));
                arc(o, nr0, sweep, out);
            } else if turn < 0.0 {
                // Inside: the two offset edges meet.
                let c0 = nr0.dot(o + nr0 * r);
                let c1 = nr1.dot(o + nr1 * r);
                let det = nr0.cross(nr1);
                let v = Vec2::new(
                    (c0 * nr1.y - c1 * nr0.y) / det,
                    (nr0.x * c1 - nr1.x * c0) / det,
                );
                if !v.is_finite() {
                    return Err(format!("the curve doubles back at {o}"));
                }
                out.push(v);
            } else if d0.dot(d1) > 0.0 {
                out.push(o + nr0 * r);
            } else {
                return Err(format!("the curve doubles back at {o}"));
            }
        }
        Ok(())
    };
    let fwd: Vec<isize> = (0..n as isize).collect();
    let back: Vec<isize> = (0..n as isize).rev().collect();
    if closed {
        let mut right = Vec::new();
        side(&fwd, 1.0, &mut right)?;
        let mut left = Vec::new();
        side(&back, -1.0, &mut left)?;
        if period == 0.0 {
            // A closed curve: an annulus, whichever way the curve runs.
            Ok(vec![
                Ring {
                    pts: right,
                    period: 0.0,
                },
                Ring {
                    pts: left,
                    period: 0.0,
                },
            ])
        } else {
            Ok(vec![
                Ring { pts: right, period },
                Ring {
                    pts: left,
                    period: -period,
                },
            ])
        }
    } else {
        let mut ring = Vec::new();
        let (Some(&first), Some(&last)) = (p.first(), p.last()) else {
            return Err("a curve too short to profile".to_owned());
        };
        let d_end = dir(n as isize - 2);
        let d_start = dir(0);
        // Right side forward, the end cap, the left side back, the start cap.
        ring.push(first + Vec2::new(d_start.y, -d_start.x) * r);
        side(&fwd, 1.0, &mut ring)?;
        ring.push(last + Vec2::new(d_end.y, -d_end.x) * r);
        arc(
            last,
            Vec2::new(d_end.y, -d_end.x),
            std::f64::consts::PI,
            &mut ring,
        );
        side(&back, -1.0, &mut ring)?;
        ring.push(first + Vec2::new(-d_start.y, d_start.x) * r);
        arc(
            first,
            Vec2::new(-d_start.y, d_start.x),
            std::f64::consts::PI,
            &mut ring,
        );
        // The cap ends where the ring started.
        ring.pop();
        Ok(vec![Ring {
            pts: ring,
            period: 0.0,
        }])
    }
}

#[cfg(test)]
mod tests;
