//! The clearance surface (architecture §12.1, "Cylindrical clearance"): a plane above the
//! workpiece, or a cylinder about a rotary axis. Rapids across the work stay on or beyond it.
//!
//! Source: no published algorithm; elementary geometry. A plane `z = h` seen along the tool axis
//! +Z is the height h. A tool whose axis u is perpendicular to the cylinder's axis lies wholly
//! outside the cylinder of radius r when its tip is at least r above the axis line along u: the
//! tool extends from the tip along u, and every point at height at least r along a direction
//! perpendicular to the axis is at least r from the axis. So the cylinder, seen along u, is the
//! plane `x·u = c·u + r` (c a point on the axis), its tangent plane normal to u.

use crate::UnitVec3;
use crate::Vec3;
use std::fmt;

/// Unit vectors whose components differ by at most this are the same direction; a dot product of
/// unit vectors within this of 0 is perpendicular.
const AXIS_TOL: f64 = 1e-12;

/// The clearance surface in the workpiece frame. Build it with [`ClearanceSurface::plane`] or
/// [`ClearanceSurface::cylinder`], which reject hostile numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClearanceSurface {
    /// The plane `z = z`: a tool is on or beyond it when its tip is at least that high along +Z.
    Plane { z: f64 },
    /// The cylinder of `radius` about the line through `point` along `axis` (a rotary axis).
    Cylinder {
        point: Vec3,
        axis: UnitVec3,
        radius: f64,
    },
}

/// Why a clearance surface cannot be built or used; each names the field it concerns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClearanceError {
    /// The plane's height is NaN or infinite.
    PlaneHeight { z: f64 },
    /// The cylinder's point is NaN or infinite.
    CylinderPoint { point: Vec3 },
    /// The cylinder's radius is NaN, infinite, or not above 0.
    CylinderRadius { radius: f64 },
    /// No tangent height for this tool axis: a plane is seen only along +Z, a cylinder only
    /// across its axis (architecture §12.1; other axes are `unsupported_axis_mode`).
    ToolAxis { tool_axis: Vec3 },
}

impl fmt::Display for ClearanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClearanceError::PlaneHeight { z } => {
                write!(f, "clearance plane height {z} is not finite")
            }
            ClearanceError::CylinderPoint { point } => {
                write!(f, "clearance cylinder point {point} is not finite")
            }
            ClearanceError::CylinderRadius { radius } => {
                write!(
                    f,
                    "clearance cylinder radius {radius} must be finite and above 0"
                )
            }
            ClearanceError::ToolAxis { tool_axis } => write!(
                f,
                "the clearance surface has no tangent height for tool axis {tool_axis}: a plane \
                 takes +Z, a cylinder an axis across its own"
            ),
        }
    }
}

impl std::error::Error for ClearanceError {}

impl ClearanceSurface {
    pub fn plane(z: f64) -> Result<ClearanceSurface, ClearanceError> {
        if !z.is_finite() {
            return Err(ClearanceError::PlaneHeight { z });
        }
        Ok(ClearanceSurface::Plane { z })
    }

    pub fn cylinder(
        point: Vec3,
        axis: UnitVec3,
        radius: f64,
    ) -> Result<ClearanceSurface, ClearanceError> {
        if !point.is_finite() {
            return Err(ClearanceError::CylinderPoint { point });
        }
        if !(radius.is_finite() && radius > 0.0) {
            return Err(ClearanceError::CylinderRadius { radius });
        }
        Ok(ClearanceSurface::Cylinder {
            point,
            axis,
            radius,
        })
    }

    /// The height along `tool_axis` (from the workpiece origin) of the surface's tangent plane
    /// normal to that axis: a tool whose tip is at least this high along its axis is wholly on
    /// or beyond the surface. A plane gives its `z` exactly for +Z; a cylinder gives
    /// `point·u + radius` for an axis u across its own.
    pub fn tangent_height(&self, tool_axis: UnitVec3) -> Result<f64, ClearanceError> {
        let u = tool_axis.get();
        match *self {
            ClearanceSurface::Plane { z } if z.is_finite() => {
                if tool_axis.approx_eq(UnitVec3::Z, AXIS_TOL) {
                    Ok(z)
                } else {
                    Err(ClearanceError::ToolAxis { tool_axis: u })
                }
            }
            ClearanceSurface::Plane { z } => Err(ClearanceError::PlaneHeight { z }),
            ClearanceSurface::Cylinder {
                point,
                axis,
                radius,
            } => {
                if !point.is_finite() {
                    return Err(ClearanceError::CylinderPoint { point });
                }
                if !(radius.is_finite() && radius > 0.0) {
                    return Err(ClearanceError::CylinderRadius { radius });
                }
                if u.dot(axis.get()).abs() > AXIS_TOL {
                    return Err(ClearanceError::ToolAxis { tool_axis: u });
                }
                Ok(point.dot(u) + radius)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m;

    fn unit(x: f64, y: f64, z: f64) -> UnitVec3 {
        UnitVec3::new(Vec3::new(x, y, z)).unwrap()
    }

    /// Rule 7: a plane clearance gives exactly the height 3-axis code reads as `safe_z`.
    #[test]
    fn a_plane_gives_its_height_exactly_along_z() {
        for z in [0.0, 5.0, -3.25, 1e-9, 123.456_789, 0.1 + 0.2] {
            let p = ClearanceSurface::plane(z).unwrap();
            assert_eq!(
                p.tangent_height(UnitVec3::Z).unwrap().to_bits(),
                z.to_bits()
            );
        }
        let p = ClearanceSurface::plane(5.0).unwrap();
        for u in [UnitVec3::X, -UnitVec3::Z, unit(0.0, 1e-6, 1.0)] {
            assert_eq!(
                p.tangent_height(u),
                Err(ClearanceError::ToolAxis { tool_axis: u.get() })
            );
        }
    }

    #[test]
    fn a_cylinder_is_its_radius_above_the_axis_across_it() {
        // About X through the origin (D63: the WCS origin on the rotary axis).
        let c = ClearanceSurface::cylinder(Vec3::ZERO, UnitVec3::X, 40.0).unwrap();
        let s = 0.5f64.sqrt();
        for u in [UnitVec3::Z, UnitVec3::Y, -UnitVec3::Z, unit(0.0, s, s)] {
            assert_eq!(c.tangent_height(u).unwrap(), 40.0);
        }
        // Turned by A about X: the axis turns, the height stays.
        for deg in [0.0, 30.0, 90.0, 215.0] {
            let (sn, cs) = m::sin_cos_deg(deg);
            let u = unit(0.0, -sn, cs);
            assert!((c.tangent_height(u).unwrap() - 40.0).abs() <= 1e-12);
        }
        // An axis off the origin: its point's height along u adds.
        let c = ClearanceSurface::cylinder(Vec3::new(7.0, 2.0, -3.0), UnitVec3::X, 10.0).unwrap();
        assert_eq!(c.tangent_height(UnitVec3::Z).unwrap(), 7.0);
        assert_eq!(c.tangent_height(UnitVec3::Y).unwrap(), 12.0);
        // Along or oblique to its own axis: no tangent height.
        for u in [UnitVec3::X, unit(1.0, 0.0, 1.0)] {
            assert_eq!(
                c.tangent_height(u),
                Err(ClearanceError::ToolAxis { tool_axis: u.get() })
            );
        }
    }

    #[test]
    fn hostile_numbers_are_errors_naming_their_field() {
        for z in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                ClearanceSurface::plane(z),
                Err(ClearanceError::PlaneHeight { .. })
            ));
        }
        for r in [0.0, -1.0, -0.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                ClearanceSurface::cylinder(Vec3::ZERO, UnitVec3::X, r),
                Err(ClearanceError::CylinderRadius { .. })
            ));
        }
        assert!(matches!(
            ClearanceSurface::cylinder(Vec3::new(f64::NAN, 0.0, 0.0), UnitVec3::X, 5.0),
            Err(ClearanceError::CylinderPoint { .. })
        ));
        // Built by hand around the constructors: still refused when used.
        let bad = ClearanceSurface::Cylinder {
            point: Vec3::ZERO,
            axis: UnitVec3::X,
            radius: -2.0,
        };
        assert!(matches!(
            bad.tangent_height(UnitVec3::Z),
            Err(ClearanceError::CylinderRadius { .. })
        ));
        let bad = ClearanceSurface::Plane { z: f64::NAN };
        assert!(matches!(
            bad.tangent_height(UnitVec3::Z),
            Err(ClearanceError::PlaneHeight { .. })
        ));
        assert!(
            ClearanceError::CylinderRadius { radius: 0.0 }
                .to_string()
                .contains("radius 0")
        );
    }
}
