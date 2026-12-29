//! Rotary setups (M6.6; docs/oracle.md §2 step 3 "Rapids", architecture §12.1): the clearance
//! cylinder and the tool's height above it.
//!
//! The cylinder is the line of the chain's one part-side rotary joint (D63: the WCS origin lies
//! on it) with radius `safe_r`; the stock and the workpiece-frame fixtures lie within it. A
//! tool whose axis `u` is perpendicular to the cylinder's axis is on or beyond the cylinder
//! when its tip stands at least `safe_r` above the axis line, measured along `u`: the
//! tangent height of `geom::ClearanceSurface::tangent_height`. The lowest point of a flat or
//! ball cutter's bottom along `u` is its tip, so the tip's height is the tool's. The height is
//! invariant under a rotation about the axis (the tip and `u` turn together), so an index
//! rotation keeps the height it starts at.
//!
//! Source: architecture §12.1 (the clearance surface, D63, D64); the distance of a point from
//! a line and the projection onto a plane, elementary vector geometry.

use crate::VerifyInput;
use crate::input::StockShape;
use crate::report::code;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_kin::JointKind;

/// How far from perpendicular to the cylinder's axis a tool axis may be (the cosine): the
/// forward kinematics' rounding of a quarter turn, not a tolerance on motion.
pub(crate) const PERPENDICULAR: f64 = 1e-9;
/// How far two copies of one line (a cylinder's axis and the rotary joint's, from the same job)
/// may differ: in direction (the cross product of their unit vectors) and in place (relative to
/// `1 + |pivot|`). An identity check, so rounding alone, not a tolerance on motion.
pub(crate) const SAME_LINE: f64 = 1e-9;

/// The clearance cylinder of a rotary setup, with the stock's extent along its axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cylinder {
    pub point: Vec3,
    pub axis: UnitVec3,
    pub radius: f64,
    /// The stock's and part's extent along the axis, from `point` (mm).
    pub along: (f64, f64),
}

impl Cylinder {
    /// The tip's height above the axis line along the tool axis (the tangent height's
    /// measure); `None` when the tool axis is not perpendicular to the cylinder's axis.
    pub fn height(&self, pose: &Pose) -> Option<f64> {
        let u = pose.axis.get();
        (u.dot(self.axis.get()).abs() <= PERPENDICULAR).then(|| (pose.p - self.point).dot(u))
    }

    /// Whether a tool of radius `r` with axis `u`, its tip swept over the box spanned by `a`
    /// and `b` (the dog-leg box), comes over the cylinder: its footprint across the axis within
    /// `radius + r` of the axis, and along the axis within the stock's extent widened by `r`.
    pub fn crossed_by(&self, a: Vec3, b: Vec3, u: Vec3, r: f64) -> bool {
        let ax = self.axis.get();
        let w = u.cross(ax);
        let wl = w.length();
        if wl == 0.0 {
            return true;
        }
        let w = w * (1.0 / wl);
        let across = |p: Vec3| (p - self.point).dot(w);
        let along = |p: Vec3| (p - self.point).dot(ax);
        let (c0, c1) = (across(a).min(across(b)), across(a).max(across(b)));
        let (l0, l1) = (along(a).min(along(b)), along(a).max(along(b)));
        c0 - r <= self.radius
            && c1 + r >= -self.radius
            && l0 - r <= self.along.1
            && l1 + r >= self.along.0
    }

    /// The distance of `p` from the axis line.
    fn distance(&self, p: Vec3) -> f64 {
        let d = p - self.point;
        let ax = self.axis.get();
        (d - ax * d.dot(ax)).length()
    }
}

/// The clearance cylinder `point`, `axis`, `radius` of `input`, checked: a finite radius above
/// 0; the line of the chain's one part-side rotary joint; the stock, the part and the
/// workpiece-frame fixtures within `radius − margin` of the axis. A rapid is held to
/// `radius − margin` (the height noise), so every body must lie within that too: a tool there
/// then touches none of them. The error is a finding's code and message.
pub(crate) fn clearance_cylinder(
    input: &VerifyInput,
    point: Vec3,
    axis: UnitVec3,
    radius: f64,
    margin: f64,
) -> Result<Cylinder, (&'static str, String)> {
    if !(radius.is_finite() && radius > 0.0 && point.is_finite()) {
        return Err((
            code::INVALID_INPUT,
            format!(
                "the clearance cylinder needs a finite point and a radius above 0, not {radius}"
            ),
        ));
    }
    let chain = &input.kinematics;
    let joint = chain
        .single_part_rotary()
        .and_then(|i| chain.joints().get(i))
        .ok_or_else(|| {
            (
                code::UNSUPPORTED_AXIS_MODE,
                "a clearance cylinder needs a machine with exactly one rotary joint, on the part \
                 side (architecture §12.1)"
                    .to_owned(),
            )
        })?;
    let JointKind::Rotary { pivot, .. } = joint.kind else {
        return Err((
            code::INVALID_INPUT,
            "the rotary joint has no pivot".to_owned(),
        ));
    };
    // The cylinder and the joint come from the same job: this is an identity check of two
    // copies of one line, not a tolerance on motion, so it allows only rounding.
    let same_dir = axis.get().cross(joint.dir.get()).length() <= SAME_LINE;
    let c = Cylinder {
        point,
        axis,
        radius,
        along: (0.0, 0.0),
    };
    if !same_dir || c.distance(pivot) > SAME_LINE * (1.0 + pivot.length()) {
        return Err((
            code::INVALID_INPUT,
            format!(
                "the clearance cylinder's axis is not the line of rotary joint {}",
                joint.name
            ),
        ));
    }
    // The stock, the part and the workpiece-frame fixtures lie within the cylinder less the
    // margin (§12.1), so a tool the rapid rule lets pass touches none of them. The part by its
    // vertices (its bounding box's corners may lie farther out than any of its points).
    let inner = radius - margin;
    let mut corners: Vec<(&str, Vec3)> = Vec::new();
    let boxed = |min: Vec3, max: Vec3| -> Vec<Vec3> {
        (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                )
            })
            .collect()
    };
    match input.stock {
        StockShape::Box { min, max } => {
            corners.extend(boxed(min, max).into_iter().map(|p| ("the stock", p)));
        }
        StockShape::Cylinder {
            base,
            axis: sa,
            radius: sr,
            length,
        } => {
            if sa.get().cross(axis.get()).length() > SAME_LINE || c.distance(base) + sr > inner {
                return Err((
                    code::INVALID_INPUT,
                    format!(
                        "the cylinder stock does not lie within the clearance cylinder less its \
                         margin ({inner} mm; safe_r {radius} mm)"
                    ),
                ));
            }
            corners.push(("the stock", base));
            corners.push(("the stock", base + sa.get() * length));
        }
    }
    // The part is its triangles: a vertex no triangle uses is not part of it.
    let verts = input.part.vertices();
    corners.extend(
        input
            .part
            .triangles()
            .iter()
            .flatten()
            .filter_map(|&i| verts.get(i as usize))
            .map(|&p| ("the part", p)),
    );
    for f in input
        .fixtures
        .iter()
        .filter(|f| f.frame == crate::FixtureFrame::Workpiece)
    {
        corners.extend(
            boxed(f.min, f.max)
                .into_iter()
                .map(|p| ("a workpiece-frame fixture", p)),
        );
    }
    let mut along = (f64::INFINITY, f64::NEG_INFINITY);
    for (what, p) in &corners {
        let is_stock_cylinder =
            *what == "the stock" && matches!(input.stock, StockShape::Cylinder { .. });
        if !is_stock_cylinder && c.distance(*p) > inner {
            return Err((
                code::INVALID_INPUT,
                format!(
                    "{what} reaches {} mm from the rotary axis, beyond the clearance cylinder \
                     less its margin ({inner} mm; safe_r {radius} mm)",
                    c.distance(*p)
                ),
            ));
        }
        let l = (*p - point).dot(axis.get());
        along = (along.0.min(l), along.1.max(l));
    }
    Ok(Cylinder { along, ..c })
}
