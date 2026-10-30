//! The oracle's own cutter shapes and profile function (architecture §2, "Common-mode risk with
//! `tool`"): `pathcraft-tool` supplies the data, this module re-derives the shape, so a bug in
//! `tool::Cutter::profile` cannot hide itself.
//!
//! Source: the lower-envelope convention of architecture §3 ("Tool"): the height of the cutter
//! surface above the tip as a function of the radial distance from the tool axis (elementary
//! geometry). A flat end mill is a cylinder: 0 for `r ≤ R`. A bull-nose cutter of radius `R` and
//! corner radius `ρ` is flat out to `R − ρ` and a quarter torus beyond: `ρ − √(ρ² − (r − (R −
//! ρ))²)`. A ball end mill is the bull-nose with `ρ = R`: `R − √(R² − r²)`. Every profile is
//! convex and nondecreasing in `r` on `[0, R]`, which the sweep's convex minimisation relies on
//! (oracle.md §2 step 3).

use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// A cutter shape as the simulator sees it (mm, along the tool axis from the tip).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CutterShape {
    /// Flat end mill: a cylinder of `radius` from the tip up to `flute_length`; above it the
    /// shank of `shank_radius`.
    Flat {
        radius: f64,
        flute_length: f64,
        shank_radius: f64,
    },
    /// Ball end mill: a hemisphere of `radius` at the tip, then a cylinder of `radius` up to
    /// `flute_length`; above it the shank.
    Ball {
        radius: f64,
        flute_length: f64,
        shank_radius: f64,
    },
    /// Bull-nose (torus) cutter: flat out to `radius − corner`, then a quarter torus of
    /// `corner`, then a cylinder of `radius` up to `flute_length`; above it the shank.
    /// `0 < corner < radius` (`corner = radius` is a ball, `0` a flat end mill).
    Bull {
        radius: f64,
        corner: f64,
        flute_length: f64,
        shank_radius: f64,
    },
}

impl CutterShape {
    pub fn radius(&self) -> f64 {
        match *self {
            CutterShape::Flat { radius, .. }
            | CutterShape::Ball { radius, .. }
            | CutterShape::Bull { radius, .. } => radius,
        }
    }

    /// The radius of the round part of the profile: 0 (flat), the corner radius (bull-nose) or
    /// the radius (ball).
    pub fn corner(&self) -> f64 {
        match *self {
            CutterShape::Flat { .. } => 0.0,
            CutterShape::Ball { radius, .. } => radius,
            CutterShape::Bull { corner, .. } => corner,
        }
    }

    /// The shape grown by `e` (mm) in every direction about the same axis, its tip `e` lower:
    /// radius, corner and shank radius `+ e`, flute length `+ 2e`. It holds the original shape
    /// moved by any vector of length at most `e` (the Minkowski sum with a ball of radius `e`),
    /// so a chord swept with it stands for every point of its arc within `e` (oracle.md §2 step
    /// 3). The caller lowers the tip by `e`.
    pub fn grown(&self, e: f64) -> CutterShape {
        match *self {
            CutterShape::Flat {
                radius,
                flute_length,
                shank_radius,
            } => CutterShape::Flat {
                radius: radius + e,
                flute_length: flute_length + 2.0 * e,
                shank_radius: shank_radius + e,
            },
            CutterShape::Ball {
                radius,
                flute_length,
                shank_radius,
            } => CutterShape::Ball {
                radius: radius + e,
                flute_length: flute_length + 2.0 * e,
                shank_radius: shank_radius + e,
            },
            CutterShape::Bull {
                radius,
                corner,
                flute_length,
                shank_radius,
            } => CutterShape::Bull {
                radius: radius + e,
                corner: corner + e,
                flute_length: flute_length + 2.0 * e,
                shank_radius: shank_radius + e,
            },
        }
    }

    pub fn flute_length(&self) -> f64 {
        match *self {
            CutterShape::Flat { flute_length, .. }
            | CutterShape::Ball { flute_length, .. }
            | CutterShape::Bull { flute_length, .. } => flute_length,
        }
    }

    pub fn shank_radius(&self) -> f64 {
        match *self {
            CutterShape::Flat { shank_radius, .. }
            | CutterShape::Ball { shank_radius, .. }
            | CutterShape::Bull { shank_radius, .. } => shank_radius,
        }
    }
}

/// Height of the cutter's lower envelope above the tip at radial distance `r`; `None` outside
/// the cutter (beyond the radius, negative or NaN).
pub fn height(c: &CutterShape, r: f64) -> Option<f64> {
    let radius = c.radius();
    if !(0.0..=radius).contains(&r) {
        return None;
    }
    let corner = c.corner();
    let flat = radius - corner;
    if r <= flat {
        return Some(0.0);
    }
    let u = r - flat;
    // u ≤ corner; the square root's argument is ≥ 0 up to rounding.
    Some(corner - (corner * corner - u * u).max(0.0).sqrt())
}

/// A tool as the oracle uses it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolModel {
    pub number: u32,
    pub shape: CutterShape,
    /// Steepest allowed descent into material, degrees from the plane normal to the tool axis.
    pub max_ramp_deg: f64,
}

fn positive(name: &str, x: f64) -> Result<f64, String> {
    if x.is_finite() && x > 0.0 && x < 1e6 {
        Ok(x)
    } else {
        Err(format!(
            "{name} must be finite, above 0 and below 1e6 mm, is {x}"
        ))
    }
}

/// The error for a cutter kind the oracle does not simulate.
fn unsupported_kind(c: &Cutter) -> String {
    format!("cutter kind {c:?} is not supported by the verifier yet")
}

impl ToolModel {
    /// Reads tool data with the oracle's own checks: the measured diameter replaces the nominal
    /// one, and the ramp limit defaults to 90° for centre-cutting tools and 0° otherwise
    /// (oracle.md §2).
    pub fn from_tool(t: &Tool) -> Result<ToolModel, String> {
        // A cutter kind the oracle cannot simulate yet is an error, so a program for it is never
        // passed (the caller turns it into a blocking finding). Unreachable while every kind is
        // simulated; kept for the kinds M5 adds (V-bit, chamfer, engraver).
        #[allow(unreachable_patterns)]
        let nominal = match t.cutter {
            Cutter::Flat { d } | Cutter::Ball { d } | Cutter::Bull { d, .. } => d,
            _ => return Err(unsupported_kind(&t.cutter)),
        };
        let d = positive("cutter diameter", t.measured_d.unwrap_or(nominal))?;
        let flute_length = positive("flute_length", t.flute_length)?;
        let shank_d = positive("shank_d", t.shank_d)?;
        let ramp = match t.max_ramp_angle {
            Some(a) if (0.0..=90.0).contains(&a) => a,
            Some(a) => return Err(format!("max_ramp_angle must be 0 to 90 degrees, is {a}")),
            None if t.center_cutting => 90.0,
            None => 0.0,
        };
        #[allow(unreachable_patterns)]
        let shape = match t.cutter {
            Cutter::Flat { .. } => CutterShape::Flat {
                radius: d / 2.0,
                flute_length,
                shank_radius: shank_d / 2.0,
            },
            // The measured diameter scales a ball.
            Cutter::Ball { .. } => CutterShape::Ball {
                radius: d / 2.0,
                flute_length,
                shank_radius: shank_d / 2.0,
            },
            // A bull-nose's measured diameter is across its side; its corner radius is kept as
            // written, so the flat bottom takes the difference. The oracle checks the corner
            // itself: above 0 and below the radius (equal to it is a ball).
            Cutter::Bull { r, .. } => {
                let corner = positive("cutter corner radius r", r)?;
                if corner >= d / 2.0 {
                    return Err(format!(
                        "corner radius r {corner} must be below the cutter radius {}",
                        d / 2.0
                    ));
                }
                CutterShape::Bull {
                    radius: d / 2.0,
                    corner,
                    flute_length,
                    shank_radius: shank_d / 2.0,
                }
            }
            _ => return Err(unsupported_kind(&t.cutter)),
        };
        Ok(ToolModel {
            number: t.number,
            shape,
            max_ramp_deg: ramp,
        })
    }
}
