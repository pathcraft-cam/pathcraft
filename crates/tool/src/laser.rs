//! A laser head's data: the beam that takes a cutter's place on a laser machine.
//!
//! A laser is a kind of tool of its own, beside the cutting [`Tool`](crate::Tool): it has no
//! flutes, shank, T number or ramp limit, and a cutter has no beam, so neither carries the
//! other's fields. A job and the tool library list lasers next to their cutting tools
//! (architecture §3, "Tool").
//!
//! **Tool point.** A laser's tool point (the `p` of a pose, architecture §4) is the beam's
//! focus, and the tool axis points from the focus back along the beam to the head. A path "at
//! focus on a surface" therefore has its poses on the surface, whatever the tool axis is; work
//! out of focus moves the tool point along the axis, in the operation that asks for it.
//! `focus_distance` is how far the head's lowest point stays from the tool point: what stands
//! between the focus and the head is in the way of the head, not of a cutter's flutes.
//!
//! **Power.** Beam power is a number from 0 to 1 everywhere (tool, machine, strategy output,
//! IR): the fraction of the machine's full power, 0 being the beam off. A fraction is what a
//! controller commands (the duty cycle of the laser's PWM signal), so it needs no calibration
//! and no machine data until the post scales it to the controller's S value (the machine's
//! `laser.s_full`). Watts would need a measured power curve per module, and S values are one
//! controller's setting. `power_min` and `power_max` bound the power of a burning move: below
//! `power_min` a module marks unreliably or not at all, above `power_max` its owner does not run
//! it. Power 0, the beam off, is always in range.
//!
//! Source: no algorithm; the terms (spot size, focus, PWM duty cycle as power) are those of
//! diode and CO2 laser module data sheets.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::fmt;

/// A laser head (module docs). Lengths are mm; power is a fraction of the machine's full power.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Laser {
    pub name: String,
    /// Diameter of the beam's spot at its focus (mm): the width of the track it burns.
    pub spot_d: f64,
    /// Distance from the head's lowest point to the focus, along the beam (mm).
    pub focus_distance: f64,
    /// Lowest power of a burning move, as a fraction of full power (0 to 1). Default: 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub power_min: f64,
    /// Highest power of a burning move, as a fraction of full power (0 to 1). Default: 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub power_max: f64,
}

// Exact comparisons: a field is left out of a file only when it holds the default itself.
fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

fn is_one(x: &f64) -> bool {
    *x == 1.0
}

fn one() -> f64 {
    1.0
}

/// A problem in a laser's data or in a power given to it.
#[derive(Debug, Clone, PartialEq)]
pub struct LaserError {
    /// The data field at fault (`spot_d`, `power_max`, …), or `power` for a power out of range.
    pub field: String,
    pub message: String,
}

impl fmt::Display for LaserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for LaserError {}

/// Checks a power range `min..=max` of fractions of full power: both finite, within 0 to 1,
/// `min` not above `max`, and `max` above 0 (a range that allows no burning move is a mistake).
/// The laser and the machine's laser share it; the first problem is returned with its field.
pub fn check_power_range(min: f64, max: f64) -> Result<(), LaserError> {
    let err = |field: &str, message: String| {
        Err(LaserError {
            field: field.to_owned(),
            message,
        })
    };
    if !(min.is_finite() && (0.0..=1.0).contains(&min)) {
        return err(
            "power_min",
            format!("must be a fraction of full power from 0 to 1, is {min}"),
        );
    }
    if !(max.is_finite() && max > 0.0 && max <= 1.0) {
        return err(
            "power_max",
            format!("must be a fraction of full power above 0 and at most 1, is {max}"),
        );
    }
    if min > max {
        return err("power_min", format!("{min} is above power_max {max}"));
    }
    Ok(())
}

/// Whether `power` may be commanded in the range `min..=max`: the beam off (exactly 0) or a
/// burning power within the range. NaN and anything outside 0 to 1 are never in range.
pub fn power_in_range(power: f64, min: f64, max: f64) -> bool {
    power == 0.0 || (power > 0.0 && power >= min && power <= max && power <= 1.0)
}

impl Laser {
    /// Checks every field; the first problem is returned with its field name.
    pub fn validate(&self) -> Result<(), LaserError> {
        let positive = |field: &str, x: f64| {
            if x.is_finite() && x > 0.0 {
                Ok(())
            } else {
                Err(LaserError {
                    field: field.to_owned(),
                    message: format!("must be a finite number above 0, is {x}"),
                })
            }
        };
        positive("spot_d", self.spot_d)?;
        positive("focus_distance", self.focus_distance)?;
        check_power_range(self.power_min, self.power_max)
    }

    /// Checks a move's power against the laser's range: 0 (the beam off) or within
    /// `power_min..=power_max`. Nothing is clamped (AGENTS.md rule 2).
    pub fn check_power(&self, power: f64) -> Result<(), LaserError> {
        if power_in_range(power, self.power_min, self.power_max) {
            Ok(())
        } else {
            Err(LaserError {
                field: "power".to_owned(),
                message: format!(
                    "{power} is outside the range of laser `{}`: 0 (off) or {} to {} of full power",
                    self.name, self.power_min, self.power_max
                ),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laser() -> Laser {
        Laser {
            name: "5 W diode".to_owned(),
            spot_d: 0.2,
            focus_distance: 20.0,
            power_min: 0.05,
            power_max: 0.9,
        }
    }

    #[test]
    fn a_laser_round_trips_and_leaves_default_powers_out() {
        let l = laser();
        let text = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Laser>(&text).unwrap(), l);

        let plain: Laser =
            serde_json::from_str(r#"{"name": "CO2", "spot_d": 0.15, "focus_distance": 50.8}"#)
                .unwrap();
        assert_eq!((plain.power_min, plain.power_max), (0.0, 1.0));
        plain.validate().unwrap();
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"name":"CO2","spot_d":0.15,"focus_distance":50.8}"#
        );
        // Unknown fields are refused, a cutter's among them.
        assert!(
            serde_json::from_str::<Laser>(
                r#"{"name": "x", "spot_d": 0.1, "focus_distance": 20, "flutes": 2}"#
            )
            .is_err()
        );
    }

    #[test]
    fn validation_names_the_field() {
        laser().validate().unwrap();
        let bad = |edit: &dyn Fn(&mut Laser)| {
            let mut l = laser();
            edit(&mut l);
            l.validate().unwrap_err().field
        };
        for x in [0.0, -0.1, f64::NAN, f64::INFINITY] {
            assert_eq!(bad(&|l| l.spot_d = x), "spot_d", "{x}");
            assert_eq!(bad(&|l| l.focus_distance = x), "focus_distance", "{x}");
        }
        for x in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
            assert_eq!(bad(&|l| l.power_min = x), "power_min", "{x}");
            assert_eq!(bad(&|l| l.power_max = x), "power_max", "{x}");
        }
        assert_eq!(bad(&|l| l.power_max = 0.0), "power_max");
        // The range is ordered.
        let e = {
            let mut l = laser();
            l.power_min = 0.95;
            l.validate().unwrap_err()
        };
        assert_eq!(e.field, "power_min");
        assert!(e.to_string().contains("above power_max 0.9"), "{e}");
        // The ends may meet: a module run at one power.
        let mut l = laser();
        l.power_min = 0.9;
        l.validate().unwrap();
    }

    #[test]
    fn a_power_is_off_or_within_the_range() {
        let l = laser();
        for p in [0.0, 0.05, 0.5, 0.9] {
            l.check_power(p).unwrap();
        }
        for p in [
            0.049,
            0.901,
            1.0,
            1.5,
            -0.1,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let e = l.check_power(p).unwrap_err();
            assert_eq!(e.field, "power", "{p}");
            assert!(e.message.contains("5 W diode"), "{e}");
        }
        // A range can never admit more than full power.
        assert!(!power_in_range(1.5, 0.0, 2.0));
        assert!(power_in_range(1.0, 0.0, 1.0));
    }
}
