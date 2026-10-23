//! Cutter and holder data and the cutter profile function.
//!
//! Lengths are mm along the tool axis from the tip, angles are degrees (data-file convention,
//! architecture §3). `Cutter::profile` is the one description of a cutter's shape that strategies
//! and the simulator use; the oracle re-derives its own (architecture §2).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::fmt;

/// The cutting shape. v1 implements the flat end mill; ball, bull-nose, V-bit, drill, chamfer and
/// engraver follow with the strategies and oracle checks that use them (roadmap M3, M5).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Cutter {
    /// Flat end mill of diameter `d` (mm).
    Flat { d: f64 },
}

impl Cutter {
    /// Nominal cutting diameter.
    pub fn diameter(&self) -> f64 {
        match *self {
            Cutter::Flat { d } => d,
        }
    }

    /// The same shape with cutting diameter `d` (used for a measured diameter).
    pub fn with_diameter(&self, d: f64) -> Cutter {
        match *self {
            Cutter::Flat { .. } => Cutter::Flat { d },
        }
    }

    /// Height of the cutter's lower envelope above the tip at radial distance `r` from the axis;
    /// `None` outside the cutter (r beyond the radius, negative or NaN).
    pub fn profile(&self, r: f64) -> Option<f64> {
        match *self {
            Cutter::Flat { d } => (0.0..=d / 2.0).contains(&r).then_some(0.0),
        }
    }
}

/// One section of the holder stack: a cone frustum from `z0` (diameter `d0`) to `z1` (`d1`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HolderSection {
    pub z0: f64,
    pub z1: f64,
    pub d0: f64,
    pub d1: f64,
}

/// A tool's physical data (architecture §3, "Tool"). The library entry around it (id, feed
/// presets per material) belongs to the job model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// The T word.
    pub number: u32,
    pub name: String,
    /// Cutting shape. v1: `flat`.
    pub cutter: Cutter,
    /// Measured cutting diameter (mm); replaces the nominal one everywhere when set.
    /// Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_d: Option<f64>,
    /// Length of the cutting flutes (mm).
    pub flute_length: f64,
    /// Shank diameter (mm).
    pub shank_d: f64,
    /// Length from the holder face to the tip (mm).
    pub stickout: f64,
    /// Length from the spindle nose to the tip (mm).
    pub gauge_length: f64,
    /// Number of flutes.
    pub flutes: u32,
    /// Whether the tool cuts at its centre (can plunge).
    pub center_cutting: bool,
    /// Steepest ramp into material, degrees from the plane normal to the tool axis.
    /// Default: 90 for centre-cutting tools, 0 otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ramp_angle: Option<f64>,
    /// Holder sections from the tip upwards, starting at or above `stickout`. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holder: Vec<HolderSection>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolError {
    pub number: u32,
    /// The data field at fault, as named in the tool data (`cutter.d`, `holder[1].z0`, …).
    pub field: String,
    pub message: String,
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tool T{}: {}: {}", self.number, self.field, self.message)
    }
}

impl std::error::Error for ToolError {}

impl Tool {
    /// The cutting diameter every consumer uses: the measured one when set.
    pub fn effective_diameter(&self) -> f64 {
        self.measured_d.unwrap_or_else(|| self.cutter.diameter())
    }

    /// The cutter with the effective diameter.
    pub fn effective_cutter(&self) -> Cutter {
        self.cutter.with_diameter(self.effective_diameter())
    }

    /// `profile` of the effective cutter.
    pub fn profile(&self, r: f64) -> Option<f64> {
        self.effective_cutter().profile(r)
    }

    /// The ramp limit in degrees: `max_ramp_angle`, or 90 for centre-cutting tools and 0
    /// otherwise (oracle.md §2).
    pub fn ramp_limit(&self) -> f64 {
        self.max_ramp_angle
            .unwrap_or(if self.center_cutting { 90.0 } else { 0.0 })
    }

    /// Checks every field; the first problem is returned with its field name.
    pub fn validate(&self) -> Result<(), ToolError> {
        let err = |field: &str, message: String| {
            Err(ToolError {
                number: self.number,
                field: field.to_owned(),
                message,
            })
        };
        let positive = |field: &str, x: f64| {
            if x.is_finite() && x > 0.0 {
                Ok(())
            } else {
                err(field, format!("must be a finite number above 0, is {x}"))
            }
        };
        match self.cutter {
            Cutter::Flat { d } => positive("cutter.d", d)?,
        }
        if let Some(d) = self.measured_d {
            positive("measured_d", d)?;
        }
        positive("flute_length", self.flute_length)?;
        positive("shank_d", self.shank_d)?;
        positive("stickout", self.stickout)?;
        positive("gauge_length", self.gauge_length)?;
        if self.stickout < self.flute_length {
            return err(
                "stickout",
                format!(
                    "{} is shorter than flute_length {}",
                    self.stickout, self.flute_length
                ),
            );
        }
        if self.gauge_length < self.stickout {
            return err(
                "gauge_length",
                format!(
                    "{} is shorter than stickout {}",
                    self.gauge_length, self.stickout
                ),
            );
        }
        if self.flutes == 0 {
            return err("flutes", "must be at least 1".to_owned());
        }
        if let Some(a) = self.max_ramp_angle
            && !(0.0..=90.0).contains(&a)
        {
            return err("max_ramp_angle", format!("must be 0 to 90 degrees, is {a}"));
        }
        let mut below = self.stickout;
        for (i, h) in self.holder.iter().enumerate() {
            let field = |name: &str| format!("holder[{i}].{name}");
            positive(&field("d0"), h.d0)?;
            positive(&field("d1"), h.d1)?;
            if !h.z0.is_finite() || h.z0 < below {
                return err(
                    &field("z0"),
                    format!(
                        "{} lies below the previous section or the stickout {below}",
                        h.z0
                    ),
                );
            }
            if !h.z1.is_finite() || h.z1 <= h.z0 {
                return err(&field("z1"), format!("{} must lie above z0 {}", h.z1, h.z0));
            }
            below = h.z1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> Tool {
        Tool {
            number: 1,
            name: "6 mm flat".to_owned(),
            cutter: Cutter::Flat { d: 6.0 },
            measured_d: None,
            flute_length: 20.0,
            shank_d: 6.0,
            stickout: 30.0,
            gauge_length: 70.0,
            flutes: 2,
            center_cutting: true,
            max_ramp_angle: None,
            holder: vec![HolderSection {
                z0: 30.0,
                z1: 50.0,
                d0: 20.0,
                d1: 30.0,
            }],
        }
    }

    #[test]
    fn flat_profile() {
        let c = Cutter::Flat { d: 6.0 };
        assert_eq!(c.profile(0.0), Some(0.0));
        assert_eq!(c.profile(3.0), Some(0.0));
        assert_eq!(c.profile(3.0 + 1e-12), None);
        assert_eq!(c.profile(-0.1), None);
        assert_eq!(c.profile(f64::NAN), None);
    }

    #[test]
    fn measured_diameter_replaces_nominal() {
        let mut t = tool();
        assert_eq!(t.profile(3.0), Some(0.0));
        t.measured_d = Some(5.9);
        assert_eq!(t.effective_diameter(), 5.9);
        assert_eq!(t.profile(2.95), Some(0.0));
        assert_eq!(t.profile(3.0), None);
    }

    #[test]
    fn ramp_limit_defaults() {
        let mut t = tool();
        assert_eq!(t.ramp_limit(), 90.0);
        t.center_cutting = false;
        assert_eq!(t.ramp_limit(), 0.0);
        t.max_ramp_angle = Some(3.0);
        assert_eq!(t.ramp_limit(), 3.0);
    }

    #[test]
    fn valid_tool_passes() {
        assert_eq!(tool().validate(), Ok(()));
    }

    #[test]
    fn invalid_fields_are_named() {
        let field = |f: fn(&mut Tool)| {
            let mut t = tool();
            f(&mut t);
            t.validate().unwrap_err().field
        };
        assert_eq!(field(|t| t.cutter = Cutter::Flat { d: 0.0 }), "cutter.d");
        assert_eq!(
            field(|t| t.cutter = Cutter::Flat { d: f64::NAN }),
            "cutter.d"
        );
        assert_eq!(field(|t| t.measured_d = Some(-1.0)), "measured_d");
        assert_eq!(field(|t| t.flute_length = f64::INFINITY), "flute_length");
        assert_eq!(field(|t| t.stickout = 10.0), "stickout");
        assert_eq!(field(|t| t.gauge_length = 25.0), "gauge_length");
        assert_eq!(field(|t| t.flutes = 0), "flutes");
        assert_eq!(field(|t| t.max_ramp_angle = Some(91.0)), "max_ramp_angle");
        assert_eq!(
            field(|t| t.max_ramp_angle = Some(f64::NAN)),
            "max_ramp_angle"
        );
        assert_eq!(field(|t| t.holder[0].z0 = 29.0), "holder[0].z0");
        assert_eq!(field(|t| t.holder[0].z1 = 30.0), "holder[0].z1");
        assert_eq!(field(|t| t.holder[0].d1 = 0.0), "holder[0].d1");
        let e = {
            let mut t = tool();
            t.flutes = 0;
            t.validate().unwrap_err().to_string()
        };
        assert_eq!(e, "tool T1: flutes: must be at least 1");
    }
}
