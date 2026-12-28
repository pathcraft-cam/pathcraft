//! The oracle's own cutter shapes and profile function (architecture §2, "Common-mode risk with
//! `tool`"): `pathcraft-tool` supplies the data, this module re-derives the shape, so a bug in
//! `tool::Cutter::profile` cannot hide itself.
//!
//! Source: the lower-envelope convention of architecture §3 ("Tool"): the height of the cutter
//! surface above the tip as a function of the radial distance from the tool axis (elementary
//! geometry). A flat end mill is a cylinder: 0 for `r ≤ R`. A bull-nose cutter of radius `R` and
//! corner radius `ρ` is flat out to `R − ρ` and a quarter torus beyond: `ρ − √(ρ² − (r − (R −
//! ρ))²)`. A ball end mill is the bull-nose with `ρ = R`: `R − √(R² − r²)`. A cone cutter (V-bit,
//! chamfer mill, engraver; M5.2) of tip radius `a`, half angle `θ` and body radius `R` is flat out
//! to `a`, then its flank: `(r − a) / tan θ`, reaching `H = (R − a) / tan θ` at the body. Every
//! profile is convex and nondecreasing in `r` on `[0, R]`, which the sweep's convex minimisation
//! relies on (oracle.md §2 step 3).

use pathcraft_geom::m;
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
    /// Cone cutter (V-bit, chamfer mill, engraver): a flat tip of radius `tip`, a straight flank
    /// at the half angle whose tangent is `tan` out to `radius`, reached at the height
    /// `(radius − tip) / tan` above the tip, then a cylinder of `radius` up to `flute_length`;
    /// above it the shank. `0 ≤ tip < radius`, `tan` finite and above 0.
    Cone {
        radius: f64,
        tip: f64,
        tan: f64,
        flute_length: f64,
        shank_radius: f64,
    },
}

impl CutterShape {
    pub fn radius(&self) -> f64 {
        match *self {
            CutterShape::Flat { radius, .. }
            | CutterShape::Ball { radius, .. }
            | CutterShape::Bull { radius, .. }
            | CutterShape::Cone { radius, .. } => radius,
        }
    }

    /// The radius of the round part of an end mill's profile: 0 (flat), the corner radius
    /// (bull-nose) or the radius (ball); `None` for a cone cutter, whose flank is no rounding.
    pub fn corner(&self) -> Option<f64> {
        match *self {
            CutterShape::Flat { .. } => Some(0.0),
            CutterShape::Ball { radius, .. } => Some(radius),
            CutterShape::Bull { corner, .. } => Some(corner),
            CutterShape::Cone { .. } => None,
        }
    }

    /// The height above the tip of the lowest point of the cutter's cylindrical flank: the
    /// corner radius of an end mill (0 for a flat one), the cone height `H` of a cone cutter
    /// (no more than the flute length).
    pub fn flank_base(&self) -> f64 {
        match *self {
            CutterShape::Cone {
                radius,
                tip,
                tan,
                flute_length,
                ..
            } => ((radius - tip) / tan).min(flute_length),
            _ => self.corner().unwrap_or(0.0),
        }
    }

    /// A cone cutter's tip radius, tangent of its half angle and cone height `H`; `None` for an
    /// end mill.
    pub fn cone(&self) -> Option<Cone> {
        match *self {
            CutterShape::Cone {
                radius, tip, tan, ..
            } => Some(Cone {
                tip,
                tan,
                radius,
                height: (radius - tip) / tan,
            }),
            _ => None,
        }
    }

    /// The shape grown by `e` (mm) in every direction about the same axis, its tip `e` lower:
    /// radius, corner and shank radius `+ e`. It holds the original shape moved by any vector
    /// of length at most `e` (the Minkowski sum with a ball of radius `e`), so a chord swept
    /// with it stands for every point of its arc within `e` (oracle.md §2 step 3). The caller
    /// lowers the tip by `e`.
    ///
    /// The flute length, counted from the lowered tip, follows the wider of flutes and shank.
    /// The grown shank starts `e` below the original one, at the original flute length from the
    /// lowered tip; the grown flutes end `e` above theirs, at `+ 2e`. A shank wider than the
    /// flutes takes over where its own growth starts (flute length unchanged), and the flutes
    /// keep the band below at their grown radius, which holds theirs. A shank no wider takes over
    /// where the grown flutes end (`+ 2e`), and the flutes hold the shank's growth below.
    pub fn grown(&self, e: f64) -> CutterShape {
        let fl = |radius: f64, flute_length: f64, shank_radius: f64| {
            if shank_radius > radius {
                flute_length
            } else {
                flute_length + 2.0 * e
            }
        };
        match *self {
            CutterShape::Flat {
                radius,
                flute_length,
                shank_radius,
            } => CutterShape::Flat {
                radius: radius + e,
                flute_length: fl(radius, flute_length, shank_radius),
                shank_radius: shank_radius + e,
            },
            CutterShape::Ball {
                radius,
                flute_length,
                shank_radius,
            } => CutterShape::Ball {
                radius: radius + e,
                flute_length: fl(radius, flute_length, shank_radius),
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
                flute_length: fl(radius, flute_length, shank_radius),
                shank_radius: shank_radius + e,
            },
            // A cone grown by a ball is the cone with rounded edges; the cone of the same angle
            // whose flank, tip and side lie `e` outside the original ones (the section's mitred
            // offset) holds it, because the section is convex. From the tip lowered by `e`, its
            // flank meets the bottom at `tip + e (1 − sin θ) / cos θ`.
            CutterShape::Cone {
                radius,
                tip,
                tan,
                flute_length,
                shank_radius,
            } => {
                let cos = 1.0 / (1.0 + tan * tan).sqrt();
                let sin = tan * cos;
                CutterShape::Cone {
                    radius: radius + e,
                    tip: tip + e * (1.0 - sin) / cos,
                    tan,
                    flute_length: fl(radius, flute_length, shank_radius),
                    shank_radius: shank_radius + e,
                }
            }
        }
    }

    pub fn flute_length(&self) -> f64 {
        match *self {
            CutterShape::Flat { flute_length, .. }
            | CutterShape::Ball { flute_length, .. }
            | CutterShape::Bull { flute_length, .. }
            | CutterShape::Cone { flute_length, .. } => flute_length,
        }
    }

    pub fn shank_radius(&self) -> f64 {
        match *self {
            CutterShape::Flat { shank_radius, .. }
            | CutterShape::Ball { shank_radius, .. }
            | CutterShape::Bull { shank_radius, .. }
            | CutterShape::Cone { shank_radius, .. } => shank_radius,
        }
    }
}

/// A cone cutter's shape (module docs): tip radius, tangent of the half angle, body radius and
/// the height `H` above the tip where the flank meets the body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cone {
    pub tip: f64,
    pub tan: f64,
    pub radius: f64,
    pub height: f64,
}

/// Height of the cutter's lower envelope above the tip at radial distance `r`; `None` outside
/// the cutter (beyond the radius, negative or NaN).
pub fn height(c: &CutterShape, r: f64) -> Option<f64> {
    let radius = c.radius();
    if !(0.0..=radius).contains(&r) {
        return None;
    }
    if let Some(k) = c.cone() {
        // Flat out to the tip radius, then the flank; at the rim exactly H, never past it.
        return Some(if r <= k.tip {
            0.0
        } else {
            ((r - k.tip) / k.tan).min(k.height)
        });
    }
    let corner = c.corner().unwrap_or(0.0);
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
    /// The tool's shape for the checks that take one convex cutter. A thread mill's is a
    /// cylinder of its crest radius up to the neck's top, which holds the whole tool, for the
    /// rapid, fixture and envelope checks; its cut is [`ToolModel::thread`]'s (oracle.md §2c).
    pub shape: CutterShape,
    /// Whether the tool is a thread mill, whose pieces [`thread_mill_shape`] gives (oracle.md
    /// §2c item 1).
    pub thread: bool,
    /// Whether the tool is a drill (D151): a sharp cone in [`ToolModel::shape`] that may cut
    /// only along its axis (oracle.md §2, `drill_off_axis`).
    pub drill: bool,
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

impl ToolModel {
    /// Reads tool data with the oracle's own checks: the measured diameter replaces the nominal
    /// one, and the ramp limit defaults to 90° for centre-cutting tools and 0° otherwise
    /// (oracle.md §2). A cone cutter is read from its included angle, tip and body diameter;
    /// a measured diameter on one is refused, because its cut width comes from its angle and
    /// tip, and the verifier would not know which of them the measurement changed.
    pub fn from_tool(t: &Tool) -> Result<ToolModel, String> {
        let flute_length = positive("flute_length", t.flute_length)?;
        let shank_d = positive("shank_d", t.shank_d)?;
        let ramp = match t.max_ramp_angle {
            Some(a) if (0.0..=90.0).contains(&a) => a,
            Some(a) => return Err(format!("max_ramp_angle must be 0 to 90 degrees, is {a}")),
            None if t.center_cutting => 90.0,
            None => 0.0,
        };
        if let Some(data) = thread_mill_data(t) {
            if let Some(m) = t.measured_d {
                return Err(format!(
                    "a measured diameter ({m} mm) on a thread mill is not supported: its teeth are ground to their form"
                ));
            }
            let shape = data.shape()?;
            // For the checks that take one convex cutter (rapids, fixtures, envelope): a
            // cylinder of the crest radius up to the neck's top holds the whole tool. Its cut
            // is the thread region's (oracle.md §2c).
            return Ok(ToolModel {
                number: t.number,
                shape: CutterShape::Flat {
                    radius: shape.crest_radius,
                    flute_length: shape.neck_top.max(1e-9),
                    shank_radius: shank_d / 2.0,
                },
                thread: true,
                drill: false,
                max_ramp_deg: ramp,
            });
        }
        // A drill (D151) is a sharp cone of its point angle under a cylinder of its diameter
        // (oracle.md §2): a cone cutter with no tip flat, which may cut only along its axis.
        let cone = match t.cutter {
            Cutter::Vbit { d, angle, tip_d } | Cutter::Chamfer { d, angle, tip_d } => {
                Some((d, angle, tip_d, "tip_d"))
            }
            Cutter::Engraver { d, angle, tip_flat } => Some((d, angle, tip_flat, "tip_flat")),
            Cutter::Drill { d, point_angle } => Some((d, point_angle, 0.0, "tip")),
            Cutter::Flat { .. }
            | Cutter::Ball { .. }
            | Cutter::Bull { .. }
            | Cutter::ThreadMill { .. } => None,
        };
        if let Some((d, angle, tip, tip_name)) = cone {
            if let Some(m) = t.measured_d {
                return Err(format!(
                    "a measured diameter ({m} mm) on a {} is not supported: its cut width comes from its angle and tip",
                    t.cutter.kind_name()
                ));
            }
            let shape = cone_shape(d, angle, tip, tip_name, flute_length, shank_d / 2.0)?;
            return Ok(ToolModel {
                number: t.number,
                shape,
                thread: false,
                drill: matches!(t.cutter, Cutter::Drill { .. }),
                max_ramp_deg: ramp,
            });
        }
        let nominal = t.cutter.diameter();
        let d = positive("cutter diameter", t.measured_d.unwrap_or(nominal))?;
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
            Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::Drill { .. }
            | Cutter::ThreadMill { .. } => {
                return Err(format!("{} read as an end mill", t.cutter.kind_name()));
            }
        };
        Ok(ToolModel {
            number: t.number,
            shape,
            thread: false,
            drill: false,
            max_ramp_deg: ramp,
        })
    }
}

/// The oracle's own reading of a cone cutter: body diameter `d`, included `angle` (degrees),
/// tip flat diameter `tip` (named `tip_name` in messages). The angle must be above 0 and below
/// 180 degrees, the tip at least 0 and below `d`, and the cone height finite. A 90° cone takes
/// tan 45° as exactly 1, so its depth is exactly half its width.
pub fn cone_shape(
    d: f64,
    angle: f64,
    tip: f64,
    tip_name: &str,
    flute_length: f64,
    shank_radius: f64,
) -> Result<CutterShape, String> {
    let d = positive("cutter diameter", d)?;
    if !(angle.is_finite() && angle > 0.0 && angle < 180.0) {
        return Err(format!(
            "the included angle must be above 0 and below 180 degrees, is {angle}"
        ));
    }
    if !(tip.is_finite() && tip >= 0.0 && tip < d) {
        return Err(format!(
            "{tip_name} must be at least 0 and below the diameter {d} mm, is {tip}"
        ));
    }
    let tan = if angle == 90.0 {
        1.0
    } else {
        m::tan(m::deg_to_rad(angle / 2.0))
    };
    let (radius, tip) = (d / 2.0, tip / 2.0);
    let height = (radius - tip) / tan;
    if !(tan.is_finite() && tan > 0.0 && height.is_finite() && height < 1e6) {
        return Err(format!(
            "a cone of {angle} degrees and diameter {d} mm has no finite height"
        ));
    }
    Ok(CutterShape::Cone {
        radius,
        tip,
        tan,
        flute_length,
        shank_radius,
    })
}

/// A thread mill's data as the oracle reads it (oracle.md §2c item 1), `None` for any other
/// tool.
pub fn thread_mill_data(t: &Tool) -> Option<crate::thread::MillData> {
    match t.cutter {
        Cutter::ThreadMill {
            d,
            form_angle,
            crest_flat,
            crest_r,
            teeth,
            pitch,
            neck_d,
            neck_len,
        } => Some(crate::thread::MillData {
            d,
            form_angle,
            crest_flat,
            crest_r,
            teeth,
            pitch,
            neck_d,
            neck_len,
            shank_d: t.shank_d,
        }),
        Cutter::Flat { .. }
        | Cutter::Ball { .. }
        | Cutter::Bull { .. }
        | Cutter::Vbit { .. }
        | Cutter::Chamfer { .. }
        | Cutter::Engraver { .. }
        | Cutter::Drill { .. } => None,
    }
}
