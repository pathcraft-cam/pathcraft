//! Cutter and holder data and the cutter profile function; a laser head's data (`laser`).
//!
//! Lengths are mm along the tool axis from the tip, angles are degrees (data-file convention,
//! architecture §3). `Cutter::profile` is the one description of a cutter's shape that strategies
//! and the simulator use; the oracle re-derives its own (architecture §2).
//!
//! Source: elementary solid geometry of surfaces of revolution. A ball end mill's lower envelope
//! is a hemisphere of radius R = d/2 centred R above the tip: z(ρ) = R − √(R² − ρ²). A bull-nose
//! (toroidal) end mill's is a flat disc of radius R − r and, outside it, the lower half of a torus
//! tube of radius r whose centre circle lies r above the tip at radius R − r:
//! z(ρ) = r − √(r² − (ρ − (R − r))²). The flat end mill (r = 0) and the ball (r = R) are the two
//! ends of this corner-radius family.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod laser;

pub use laser::Laser;
pub use laser::LaserError;
pub use laser::check_power_range;
pub use laser::power_in_range;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::fmt;

/// The cutting shape. Flat, ball and bull-nose end mills are defined; V-bit, drill, chamfer and
/// engraver follow with the strategies and oracle checks that use them (roadmap M5). Which
/// operations accept which shape is each strategy's decision (architecture §3, "Tool").
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Cutter {
    /// Flat end mill of diameter `d` (mm).
    Flat { d: f64 },
    /// Ball end mill of diameter `d` (mm): a hemisphere of radius d/2 at the tip.
    Ball { d: f64 },
    /// Bull-nose (corner-radius) end mill of diameter `d` (mm) with corner radius `r` (mm),
    /// 0 < r < d/2: a flat bottom of diameter d − 2r rounding into the side. A corner radius of
    /// d/2 is written as `ball`, none as `flat`.
    Bull {
        d: f64,
        /// Corner radius (mm), above 0 and below d/2.
        r: f64,
    },
}

impl Cutter {
    /// Nominal cutting diameter.
    pub fn diameter(&self) -> f64 {
        match *self {
            Cutter::Flat { d } | Cutter::Ball { d } | Cutter::Bull { d, .. } => d,
        }
    }

    /// The radius of the rounding where the bottom meets the side: 0 for a flat end mill, d/2
    /// for a ball, `r` for a bull-nose.
    pub fn corner_radius(&self) -> f64 {
        match *self {
            Cutter::Flat { .. } => 0.0,
            Cutter::Ball { d } => d / 2.0,
            Cutter::Bull { r, .. } => r,
        }
    }

    /// The kind as users read it in messages ("ball end mill").
    pub fn kind_name(&self) -> &'static str {
        match self {
            Cutter::Flat { .. } => "flat end mill",
            Cutter::Ball { .. } => "ball end mill",
            Cutter::Bull { .. } => "bull-nose end mill",
        }
    }

    /// The same shape with cutting diameter `d` (used for a measured diameter). A ball stays a
    /// ball: its radius is half the diameter by definition. A bull-nose keeps its corner radius:
    /// a measured diameter is taken across the side, where wear and runout show, and says nothing
    /// about the separately ground corner, so the nominal `r` stays the best known value and the
    /// difference goes into the width of the flat bottom; scaling `r` would model a corner change
    /// nobody measured. `Tool::validate` rejects a measured diameter that leaves no flat bottom.
    pub fn with_diameter(&self, d: f64) -> Cutter {
        match *self {
            Cutter::Flat { .. } => Cutter::Flat { d },
            Cutter::Ball { .. } => Cutter::Ball { d },
            Cutter::Bull { r, .. } => Cutter::Bull { d, r },
        }
    }

    /// Height of the cutter's lower envelope above the tip at radial distance `rho` from the
    /// axis (the module's `Source:` note has the formulas). `None` outside the cutter (`rho`
    /// negative, beyond the radius or NaN) and for a shape that is none (a bull-nose corner
    /// radius outside 0 < r ≤ d/2, a height that is not finite).
    pub fn profile(&self, rho: f64) -> Option<f64> {
        let big_r = self.diameter() / 2.0;
        if !(0.0..=big_r).contains(&rho) {
            return None;
        }
        // a − √(a² − t²), with the root taken as √((a − t)(a + t)), which is accurate near the
        // rim, and never of a negative number (t may pass a by an ulp there).
        let rise = |a: f64, t: f64| a - ((a - t) * (a + t)).max(0.0).sqrt();
        let z = match *self {
            Cutter::Flat { .. } => 0.0,
            Cutter::Ball { .. } => rise(big_r, rho),
            Cutter::Bull { r, .. } => {
                if !(r > 0.0 && r <= big_r) {
                    return None;
                }
                let flat = big_r - r;
                if rho <= flat {
                    0.0
                } else {
                    rise(r, rho - flat)
                }
            }
        };
        z.is_finite().then_some(z)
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
    /// Cutting shape: `flat`, `ball` or `bull`.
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
            Cutter::Flat { d } | Cutter::Ball { d } => positive("cutter.d", d)?,
            Cutter::Bull { d, r } => {
                positive("cutter.d", d)?;
                if !(r.is_finite() && r > 0.0) {
                    return err(
                        "cutter.r",
                        format!(
                            "must be a finite number above 0, is {r}; a cutter without a corner \
                             radius is a flat end mill (kind `flat`)"
                        ),
                    );
                }
                if r >= d / 2.0 {
                    return err(
                        "cutter.r",
                        format!(
                            "{r} is not below half the diameter, {}; a corner radius of half the \
                             diameter is a ball end mill (kind `ball`)",
                            d / 2.0
                        ),
                    );
                }
            }
        }
        if let Some(d) = self.measured_d {
            positive("measured_d", d)?;
            if let Cutter::Bull { r, .. } = self.cutter
                && d <= 2.0 * r
            {
                return err(
                    "measured_d",
                    format!(
                        "{d} leaves no flat bottom for the corner radius {r}; it must be above \
                         2 × cutter.r = {}",
                        2.0 * r
                    ),
                );
            }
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

    /// Radii from below the axis to past the rim: the axis, the rim, the bull-nose's flat edge
    /// and the floats next to each, and an even sweep in between.
    fn radii(big_r: f64, flat: f64) -> Vec<f64> {
        let mut v: Vec<f64> = (0..=1000).map(|i| big_r * f64::from(i) / 1000.0).collect();
        for x in [0.0, flat, big_r] {
            v.extend([x, x.next_down(), x.next_up()]);
        }
        v.extend([
            -1.0,
            big_r + 1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ]);
        v
    }

    #[test]
    fn ball_profile_is_the_hemisphere() {
        for d in [0.5, 3.0, 6.0, 12.7, 25.0] {
            let c = Cutter::Ball { d };
            let big_r = d / 2.0;
            for rho in radii(big_r, 0.0) {
                let got = c.profile(rho);
                if !(0.0..=big_r).contains(&rho) {
                    assert_eq!(got, None, "d {d} rho {rho}");
                    continue;
                }
                let z = got.unwrap();
                // The closed form (within the rounding of its naive evaluation, which grows
                // without bound at the rim), and the point on the sphere about (0, R).
                let arg = big_r * big_r - rho * rho;
                let closed = big_r - arg.sqrt();
                let tol = 1e-12 * d + 8.0 * f64::EPSILON * big_r * big_r / arg.sqrt();
                assert!(
                    (z - closed).abs() <= tol,
                    "d {d} rho {rho}: {z} vs {closed}"
                );
                let on_sphere = rho * rho + (big_r - z) * (big_r - z) - big_r * big_r;
                assert!(on_sphere.abs() <= 1e-12 * d * d, "d {d} rho {rho}");
                assert!((0.0..=big_r).contains(&z), "d {d} rho {rho}: {z}");
            }
            assert_eq!(c.profile(0.0), Some(0.0));
            assert_eq!(c.profile(big_r), Some(big_r));
            // Rising all the way out.
            let zs: Vec<f64> = (0..=200)
                .map(|i| c.profile(big_r * f64::from(i) / 200.0).unwrap())
                .collect();
            assert!(zs.windows(2).all(|w| w[0] < w[1]), "d {d}");
        }
    }

    #[test]
    fn bull_profile_is_flat_then_the_torus() {
        for (d, r) in [
            (6.0, 0.5),
            (6.0, 1.0),
            (6.0, 2.999),
            (10.0, 0.2),
            (25.0, 5.0),
        ] {
            let c = Cutter::Bull { d, r };
            let big_r = d / 2.0;
            let flat = big_r - r;
            for rho in radii(big_r, flat) {
                let got = c.profile(rho);
                if !(0.0..=big_r).contains(&rho) {
                    assert_eq!(got, None, "d {d} r {r} rho {rho}");
                    continue;
                }
                let z = got.unwrap();
                if rho <= flat {
                    assert_eq!(z, 0.0, "d {d} r {r} rho {rho}");
                    continue;
                }
                let t = rho - flat;
                let arg = (r * r - t * t).max(0.0);
                let closed = r - arg.sqrt();
                let tol = 1e-12 * d + 8.0 * f64::EPSILON * big_r * big_r / arg.sqrt();
                assert!((z - closed).abs() <= tol, "d {d} r {r} rho {rho}");
                // On the tube circle about (R − r, r).
                let on_torus = t * t + (r - z) * (r - z) - r * r;
                assert!(on_torus.abs() <= 1e-12 * d * d, "d {d} r {r} rho {rho}");
                assert!((0.0..=r).contains(&z), "d {d} r {r} rho {rho}: {z}");
            }
            assert_eq!(c.profile(flat), Some(0.0));
            assert!(c.profile(flat.next_up()).unwrap() < 1e-6);
            assert!((c.profile(big_r).unwrap() - r).abs() <= 1e-12 * d);
            assert_eq!(c.corner_radius(), r);
        }
    }

    #[test]
    fn the_corner_radius_family_meets_flat_and_ball() {
        // A tiny corner radius is nearly flat, one of almost d/2 nearly a ball.
        let flat = Cutter::Flat { d: 6.0 };
        let ball = Cutter::Ball { d: 6.0 };
        let nearly_flat = Cutter::Bull { d: 6.0, r: 1e-9 };
        let nearly_ball = Cutter::Bull {
            d: 6.0,
            r: 3.0 - 1e-12,
        };
        for i in 0..=300 {
            let rho = f64::from(i) / 100.0;
            let near =
                |a: Cutter, b: Cutter| (a.profile(rho).unwrap() - b.profile(rho).unwrap()).abs();
            assert!(near(nearly_flat, flat) <= 1e-9, "rho {rho}");
            assert!(near(nearly_ball, ball) <= 1e-5, "rho {rho}");
        }
        assert_eq!(flat.corner_radius(), 0.0);
        assert_eq!(ball.corner_radius(), 3.0);
    }

    #[test]
    fn shapes_that_are_none_have_no_profile() {
        for c in [
            Cutter::Bull { d: 6.0, r: 0.0 },
            Cutter::Bull { d: 6.0, r: -1.0 },
            Cutter::Bull { d: 6.0, r: 3.5 },
            Cutter::Bull {
                d: 6.0,
                r: f64::NAN,
            },
            Cutter::Bull {
                d: f64::NAN,
                r: 1.0,
            },
            Cutter::Ball { d: f64::NAN },
            Cutter::Ball { d: -6.0 },
            Cutter::Ball { d: f64::INFINITY },
        ] {
            for rho in [0.0, 1.0, 2.9, 3.0] {
                assert_eq!(c.profile(rho), None, "{c:?} at {rho}");
            }
        }
    }

    #[test]
    fn measured_diameter_keeps_the_shape() {
        let mut t = tool();
        t.cutter = Cutter::Ball { d: 6.0 };
        t.measured_d = Some(5.9);
        assert_eq!(t.effective_cutter(), Cutter::Ball { d: 5.9 });
        assert_eq!(t.profile(2.95), Some(2.95));
        assert_eq!(t.profile(3.0), None);
        // A bull-nose keeps its corner radius; the flat bottom narrows.
        t.cutter = Cutter::Bull { d: 6.0, r: 1.0 };
        assert_eq!(t.effective_cutter(), Cutter::Bull { d: 5.9, r: 1.0 });
        assert_eq!(t.profile(1.95), Some(0.0));
        assert!(t.profile(1.96).unwrap() > 0.0);
        assert_eq!(t.profile(2.95), Some(1.0));
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn kinds_have_names() {
        assert_eq!(Cutter::Flat { d: 1.0 }.kind_name(), "flat end mill");
        assert_eq!(Cutter::Ball { d: 1.0 }.kind_name(), "ball end mill");
        assert_eq!(
            Cutter::Bull { d: 1.0, r: 0.1 }.kind_name(),
            "bull-nose end mill"
        );
    }

    #[test]
    fn cutters_read_and_write_their_json() {
        for (c, text) in [
            (Cutter::Flat { d: 6.0 }, r#"{"kind":"flat","d":6.0}"#),
            (Cutter::Ball { d: 6.0 }, r#"{"kind":"ball","d":6.0}"#),
            (
                Cutter::Bull { d: 6.0, r: 1.0 },
                r#"{"kind":"bull","d":6.0,"r":1.0}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&c).unwrap(), text);
            assert_eq!(serde_json::from_str::<Cutter>(text).unwrap(), c);
        }
        for bad in [
            r#"{"kind":"bull","d":6}"#,
            r#"{"kind":"ball","d":6,"r":1}"#,
            r#"{"kind":"bull","d":6,"corner_r":1}"#,
            r#"{"kind":"torus","d":6}"#,
        ] {
            assert!(serde_json::from_str::<Cutter>(bad).is_err(), "{bad}");
        }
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
        assert_eq!(field(|t| t.cutter = Cutter::Ball { d: -6.0 }), "cutter.d");
        assert_eq!(
            field(|t| t.cutter = Cutter::Bull { d: 0.0, r: 1.0 }),
            "cutter.d"
        );
        for r in [0.0, -0.5, f64::NAN, f64::INFINITY, 3.0, 4.0] {
            let mut t = tool();
            t.cutter = Cutter::Bull { d: 6.0, r };
            assert_eq!(t.validate().unwrap_err().field, "cutter.r", "r {r}");
        }
        let message = |r: f64| {
            let mut t = tool();
            t.cutter = Cutter::Bull { d: 6.0, r };
            t.validate().unwrap_err().to_string()
        };
        assert_eq!(
            message(0.0),
            "tool T1: cutter.r: must be a finite number above 0, is 0; a cutter without a corner \
             radius is a flat end mill (kind `flat`)"
        );
        assert_eq!(
            message(3.0),
            "tool T1: cutter.r: 3 is not below half the diameter, 3; a corner radius of half the \
             diameter is a ball end mill (kind `ball`)"
        );
        // A measured diameter must leave the bull-nose a flat bottom.
        let mut t = tool();
        t.cutter = Cutter::Bull { d: 6.0, r: 2.5 };
        assert_eq!(t.validate(), Ok(()));
        t.measured_d = Some(5.0);
        let e = t.validate().unwrap_err();
        assert_eq!(e.field, "measured_d");
        assert_eq!(
            e.message,
            "5 leaves no flat bottom for the corner radius 2.5; it must be above 2 × cutter.r = 5"
        );
        t.measured_d = Some(5.01);
        assert_eq!(t.validate(), Ok(()));
        // Any measured diameter suits a ball.
        t.cutter = Cutter::Ball { d: 6.0 };
        t.measured_d = Some(0.5);
        assert_eq!(t.validate(), Ok(()));
        let e = {
            let mut t = tool();
            t.flutes = 0;
            t.validate().unwrap_err().to_string()
        };
        assert_eq!(e, "tool T1: flutes: must be at least 1");
    }
}
