//! Rotary setups (architecture §12.1, D44, D63, D64): the axis a setup's part turns about, the
//! radii of its clearance cylinder with their defaults, and the check that the stock and the
//! workpiece-frame fixtures turn freely inside `safe_r`.
//!
//! The axis is the workholding joint's line. Its direction is the machine axis' `dir`, the same
//! in the workpiece frame since the workpiece axes are the machine's (a turned workpiece frame is
//! refused elsewhere). Its position in the workpiece frame is the WCS origin (D63: the operator
//! zeroes the two axes across it on the centreline). The radii are distances from that line.
//! The unit's `body` is in machine coordinates, so its distance is taken from the axis in
//! machine coordinates: the workholding's measured `pivot`, else the machine's.

use crate::error::DataError;
use crate::error::code;
use crate::error::ptr;
use crate::job::*;
use crate::machine::Axis;
use crate::machine::Machine;

/// How far beyond the farthest material the default `safe_r` lies (mm, D64), as the plane's
/// default `safe_z` lies above the highest top.
pub const SAFE_R_MARGIN: f64 = 5.0;

/// How far (mm) the WCS origin may lie from the rotary axis, both in machine coordinates, when
/// the machine's `wcs_hint` places the origin (D63): the post's linear resolution.
pub const ON_AXIS_TOL: f64 = 0.001;

/// A setup's clearance cylinder, its defaults filled in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylinderRadii {
    pub clearance_r: f64,
    pub safe_r: f64,
}

/// The stock of a rotary setup in the job frame, as far as the job alone gives it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StockSolid {
    Box {
        min: [f64; 3],
        max: [f64; 3],
    },
    Cylinder {
        axis: [f64; 3],
        center: [f64; 3],
        radius: f64,
        length: f64,
    },
}

impl StockSolid {
    /// The stock as the job gives it; `None` for stock that needs a part's geometry or a mesh.
    pub fn of(shape: &StockShape) -> Option<StockSolid> {
        match *shape {
            StockShape::Box { min, max } => Some(StockSolid::Box { min, max }),
            StockShape::Cylinder {
                axis,
                center,
                radius,
                length,
            } => Some(StockSolid::Cylinder {
                axis,
                center,
                radius,
                length,
            }),
            StockShape::FromPart { .. } | StockShape::FromMesh { .. } => None,
        }
    }

    /// Its axis-aligned bounding box in the job frame (min, max).
    pub fn bbox(&self) -> ([f64; 3], [f64; 3]) {
        match *self {
            StockSolid::Box { min, max } => (min, max),
            StockSolid::Cylinder {
                axis,
                center,
                radius,
                length,
            } => {
                let a = unit(axis).unwrap_or([0.0, 0.0, 1.0]);
                let mut lo = [0.0; 3];
                let mut hi = [0.0; 3];
                for i in 0..3 {
                    let ai = a[i];
                    let e = length / 2.0 * ai.abs() + radius * (1.0 - ai * ai).max(0.0).sqrt();
                    lo[i] = center[i] - e;
                    hi[i] = center[i] + e;
                }
                (lo, hi)
            }
        }
    }

    /// The largest distance of its points from the line through `p` along the unit `u`. Exact
    /// for a box (the distance is convex, so a corner is farthest); for a cylinder the distance
    /// of an end disc's centre plus the radius, never less than the true value.
    fn reach(&self, p: [f64; 3], u: [f64; 3]) -> f64 {
        match *self {
            StockSolid::Box { min, max } => corners(min, max)
                .iter()
                .map(|c| distance(*c, p, u))
                .fold(0.0, f64::max),
            StockSolid::Cylinder {
                axis,
                center,
                radius,
                length,
            } => {
                let a = unit(axis).unwrap_or([0.0, 0.0, 1.0]);
                [-0.5, 0.5]
                    .iter()
                    .map(|s| {
                        let e = add(center, scale(a, s * length));
                        distance(e, p, u) + radius
                    })
                    .fold(0.0, f64::max)
            }
        }
    }
}

impl WcsOrigin {
    /// The origin in the job frame for a stock whose bounding box is `min`–`max` (job frame).
    pub fn in_stock(&self, min: [f64; 3], max: [f64; 3]) -> [f64; 3] {
        let side = |s: Side, i: usize| match s {
            Side::Min => min[i],
            Side::Max => max[i],
        };
        match self {
            WcsOrigin::StockCorner { x, y, z } => [
                side(*x, 0),
                side(*y, 1),
                match z {
                    Face::Top => max[2],
                    Face::Bottom => min[2],
                },
            ],
            WcsOrigin::StockTopCenter => [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, max[2]],
            WcsOrigin::PartPoint { point, .. } => *point,
            WcsOrigin::Explicit(p) => *p,
        }
    }
}

/// The rotary axis of setup `s` on `machine`: its joint's direction and pivot (machine
/// coordinates, the workholding's measured `pivot` first); `None` for table workholding or a
/// joint that is no rotary axis of the machine.
pub fn setup_axis(s: &Setup, machine: &Machine) -> Option<([f64; 3], [f64; 3])> {
    let Workholding::Rotary { joint, pivot } = &s.workholding else {
        return None;
    };
    match machine.axis(joint)? {
        Axis::Rotary {
            dir,
            pivot: nominal,
            ..
        } => Some((unit(*dir)?, pivot.unwrap_or(*nominal))),
        Axis::Linear { .. } => None,
    }
}

/// The rotary axis of setup `s` on `machine` in the job frame, as a point and a unit
/// direction: through the WCS origin (D63) for the stock `stock`, along the joint's direction
/// turned back by the WCS orientation (job → workpiece). `None` where [`setup_axis`] has none.
pub fn axis_in_job(
    s: &Setup,
    machine: &Machine,
    stock: &StockSolid,
) -> Option<([f64; 3], [f64; 3])> {
    let (d, _) = setup_axis(s, machine)?;
    let (lo, hi) = stock.bbox();
    let origin = s.wcs.origin.in_stock(lo, hi);
    let r = s.wcs.orientation;
    let u = unit([
        r[0][0] * d[0] + r[1][0] * d[1] + r[2][0] * d[2],
        r[0][1] * d[0] + r[1][1] * d[1] + r[2][1] * d[2],
        r[0][2] * d[0] + r[1][2] * d[1] + r[2][2] * d[2],
    ])?;
    Some((origin, u))
}

/// How far the axis of cylinder stock lies from the rotary axis of setup `s` on `machine`: the
/// larger distance of its two end discs' centres from the axis line (mm), so that both a shift
/// and a tilt count. `None` for stock that is no cylinder, where [`axis_in_job`] has no axis,
/// or where a distance is not finite.
pub fn cylinder_off_axis(s: &Setup, machine: &Machine) -> Option<f64> {
    let stock = StockSolid::of(&s.stock.shape)?;
    let StockSolid::Cylinder {
        axis,
        center,
        length,
        ..
    } = stock
    else {
        return None;
    };
    let a = unit(axis)?;
    let (origin, u) = axis_in_job(s, machine, &stock)?;
    // `try_fold`, not `fold(0.0, f64::max)`: a NaN distance is no answer, never a 0.
    [-0.5, 0.5].iter().try_fold(0.0_f64, |m, t| {
        let d = distance(add(center, scale(a, t * length)), origin, u);
        d.is_finite().then_some(m.max(d))
    })
}

impl Job {
    /// The clearance cylinder of rotary setup `setup` (D64): the given radii, or their defaults,
    /// and the check that `stock` (job frame) and every workpiece-frame fixture lie inside
    /// `safe_r`. `stock` is the setup's stock as far as it is known (from a part's geometry, for
    /// `from_part`). Errors are located in the job; `None` when the setup is no rotary setup
    /// with a cylinder clearance on a rotary joint of `machine`.
    pub fn cylinder_radii(
        &self,
        setup: usize,
        machine: &Machine,
        stock: &StockSolid,
    ) -> Option<Result<CylinderRadii, DataError>> {
        let s = self.setups.get(setup)?;
        let Clearance::Cylinder {
            clearance_r,
            safe_r,
        } = s.clearance
        else {
            return None;
        };
        let (d, pivot) = setup_axis(s, machine)?;
        let at = format!("/setups/{setup}");
        let (origin, u) = axis_in_job(s, machine, stock)?;
        let mut farthest = vec![("the stock".to_owned(), stock.reach(origin, u))];
        for (i, f) in s.fixtures.iter().enumerate() {
            if f.frame != FixtureFrame::Workpiece {
                continue;
            }
            let FixtureShape::Box { min, max } = f.shape;
            let name = if f.name.is_empty() {
                format!("fixture {i}")
            } else {
                format!("fixture `{}`", f.name)
            };
            farthest.push((name, StockSolid::Box { min, max }.reach(origin, u)));
        }
        let bound = farthest.iter().map(|(_, r)| *r).fold(0.0, f64::max);
        // The tops of the keep-outs that do not turn: the unit's body, in machine coordinates.
        let body = machine
            .axes
            .iter()
            .filter_map(|a| match a {
                Axis::Rotary {
                    body: Some(FixtureShape::Box { min, max }),
                    ..
                } => Some(
                    corners(*min, *max)
                        .iter()
                        .filter(|c| c[2] == max[2])
                        .map(|c| distance(*c, pivot, d))
                        .fold(0.0, f64::max),
                ),
                _ => None,
            })
            .fold(0.0, f64::max);
        let cyl = ptr(&ptr(&at, "clearance"), "cylinder");
        let safe = match safe_r {
            None => bound.max(body) + SAFE_R_MARGIN,
            Some(v) => {
                if let Some((what, reach)) = farthest.iter().find(|(_, r)| *r > v) {
                    return Some(Err(DataError::at(
                        code::INVALID_VALUE,
                        ptr(&cyl, "safe_r"),
                        format!(
                            "{v} mm is inside {what}, which reaches {} mm from the rotary axis: \
                             the stock and the fixtures that turn with it must lie within \
                             `safe_r`, so the part turns freely under a tool on the clearance \
                             surface",
                            (reach * 1000.0).ceil() / 1000.0
                        ),
                    )));
                }
                v
            }
        };
        Some(Ok(CylinderRadii {
            clearance_r: clearance_r.unwrap_or(safe),
            safe_r: safe,
        }))
    }
}

/// The eight corners of a box.
fn corners(min: [f64; 3], max: [f64; 3]) -> [[f64; 3]; 8] {
    let mut out = [[0.0; 3]; 8];
    for (k, c) in out.iter_mut().enumerate() {
        for i in 0..3 {
            c[i] = if k >> i & 1 == 0 { min[i] } else { max[i] };
        }
    }
    out
}

/// The distance of `q` from the line through `p` along the unit `u`.
fn distance(q: [f64; 3], p: [f64; 3], u: [f64; 3]) -> f64 {
    let w = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let t = w[0] * u[0] + w[1] * u[1] + w[2] * u[2];
    let n = [w[0] - t * u[0], w[1] - t * u[1], w[2] - t * u[2]];
    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `a` scaled to length 1; `None` for a zero or non-finite vector.
pub(crate) fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    (l.is_finite() && l > 0.0).then(|| scale(a, 1.0 / l))
}

/// The distance of the point `q` from the line through `p` along `d` (any length).
pub(crate) fn off_line(q: [f64; 3], p: [f64; 3], d: [f64; 3]) -> Option<f64> {
    Some(distance(q, p, unit(d)?))
}
