//! The oracle's own cutter shapes and profile function (architecture §2, "Common-mode risk with
//! `tool`"): `pathcraft-tool` supplies the data, this module re-derives the shape, so a bug in
//! `tool::Cutter::profile` cannot hide itself.
//!
//! Source: the lower-envelope convention of architecture §3 ("Tool"): the height of the cutter
//! surface above the tip as a function of the radial distance from the tool axis. A flat end mill
//! is a cylinder, so its envelope is 0 for `r ≤ R` (elementary geometry).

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
}

impl CutterShape {
    pub fn radius(&self) -> f64 {
        match *self {
            CutterShape::Flat { radius, .. } => radius,
        }
    }

    pub fn flute_length(&self) -> f64 {
        match *self {
            CutterShape::Flat { flute_length, .. } => flute_length,
        }
    }

    pub fn shank_radius(&self) -> f64 {
        match *self {
            CutterShape::Flat { shank_radius, .. } => shank_radius,
        }
    }
}

/// Height of the cutter's lower envelope above the tip at radial distance `r`; `None` outside
/// the cutter (beyond the radius, negative or NaN).
pub fn height(c: &CutterShape, r: f64) -> Option<f64> {
    match *c {
        CutterShape::Flat { radius, .. } => (0.0..=radius).contains(&r).then_some(0.0),
    }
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
        // passed (the caller turns it into a blocking finding). Unreachable while `Flat` is the
        // only kind; kept for the kinds M3.2 adds until M3.3 simulates them.
        #[allow(unreachable_patterns)]
        let nominal = match t.cutter {
            Cutter::Flat { d } => d,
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
            _ => return Err(unsupported_kind(&t.cutter)),
        };
        Ok(ToolModel {
            number: t.number,
            shape,
            max_ramp_deg: ramp,
        })
    }
}
