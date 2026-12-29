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
//!
//! The cone kinds (V-bit, chamfer mill, engraver) are a truncated cone: a flat tip of radius
//! a = tip/2 (0 for a sharp point), a straight flank at the half angle θ = angle/2 from the axis,
//! and from the body radius R = d/2 up a cylinder. With t = tan θ the lower envelope is
//! z(ρ) = 0 for ρ ≤ a and z(ρ) = (ρ − a) / t up to R, where the flank meets the body at the
//! height H = (R − a) / t; the radius at height h is ρ(h) = min(a + h·t, R). An `angle` is
//! always the **included angle**, the full angle between opposite flanks (a 90° V-bit cuts a
//! groove whose walls stand 90° apart), as the bits are sold; t for 90° is exactly 1.
//!
//! A drill (`drill`, D151) is a cone of its included `point_angle` from a sharp tip (a = 0) up
//! to its diameter, then the cylinder: the cone kinds' formulas with a = 0.
//!
//! The thread mill (`thread_mill`) is a form tooth, or a row of them, on a neck narrower than
//! the teeth: the radius of its section is not monotonic in height. Its shape, with its own
//! `Source:` note (ISO 68-1), is the `thread` module's.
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
pub mod outline;
mod thread;

pub use laser::Laser;
pub use laser::LaserError;
pub use laser::check_power_range;
pub use laser::power_in_range;
use pathcraft_geom::m;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::fmt;
use thread::ThreadData;
pub use thread::ThreadForm;

/// The cutting shape: the end mills (flat, ball, bull-nose), the cone kinds (V-bit, chamfer
/// mill, engraver), the thread mill and the drill (D151).
/// Which operations accept which shape is each operation's decision (architecture §3, "Tool").
/// `d` is every kind's largest cutting diameter (an end mill's `measured_d` replaces it).
///
/// The cone kinds share one shape (module docs): a flat tip, a straight flank at half the
/// included `angle` from the axis, and a cylindrical body of diameter `d` above it. They are
/// kinds of their own because operations take them for different work: a V-bit carves and
/// engraves, a chamfer mill bevels edges with its flank, an engraver (a single-flute ground
/// tool) engraves fine lines with its tip flat.
///
/// The thread mill is no end mill and no cone: a form tooth (or a row of them) on a neck
/// narrower than the teeth ([`ThreadForm`]), whose section is wider at each crest than above
/// it. No operation cuts with it yet (the `thread` operation, roadmap M5.44).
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
    /// V-bit: a cone of included angle `angle` from a tip flat of diameter `tip_d` (0 for a
    /// sharp point) up to the body diameter `d` (mm), where its flank ends.
    Vbit {
        /// Body diameter (mm): where the flank meets the cylindrical body; above 0.
        d: f64,
        /// Included angle (degrees) between opposite flanks, above 0 and below 180: 60, 90.
        angle: f64,
        /// Diameter of the flat at the tip (mm), at least 0 (a sharp point) and below `d`.
        tip_d: f64,
    },
    /// Chamfer mill: a cone of included angle `angle` from a tip flat of diameter `tip_d` up to
    /// the body diameter `d` (mm); its flank cuts the bevel.
    Chamfer {
        /// Body diameter (mm): where the flank meets the cylindrical body; above 0.
        d: f64,
        /// Included angle (degrees) between opposite flanks, above 0 and below 180: a 90°
        /// chamfer mill cuts a 45° bevel.
        angle: f64,
        /// Diameter of the flat at the tip (mm), at least 0 (a pointed mill) and below `d`.
        tip_d: f64,
    },
    /// Engraver (a single-flute engraving cutter): a cone of included angle `angle` ground to a
    /// flat of width `tip_flat` at the tip, up to the body diameter `d` (mm). Turning, the flat
    /// sweeps a disc of diameter `tip_flat`: the narrowest line it cuts.
    Engraver {
        /// Body diameter (mm): where the flank meets the cylindrical body, usually the shank's;
        /// above 0.
        d: f64,
        /// Included angle (degrees) between opposite flanks, above 0 and below 180: 30, 60.
        angle: f64,
        /// Width of the flat at the tip (mm), at least 0 and below `d`.
        tip_flat: f64,
    },
    /// Thread mill: `teeth` form teeth of crest diameter `d` (mm), `pitch` apart, on a neck of
    /// diameter `neck_d` and length `neck_len` above them ([`ThreadForm`] has the shape). Each
    /// tooth's flanks stand at half the included `form_angle` from the plane normal to the axis;
    /// its crest is a flat (`crest_flat`) or rounded (`crest_r`), one of the two.
    ThreadMill {
        /// Crest diameter (mm): the teeth's largest cutting diameter; above 0.
        d: f64,
        /// Included angle (degrees) between a tooth's flanks, above 0 and below 180: 60 for
        /// ISO metric threads.
        form_angle: f64,
        /// Axial width (mm) of the flat at a tooth's crest, at least 0 (a sharp crest); give
        /// this or `crest_r`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crest_flat: Option<f64>,
        /// Radius (mm) of a rounded crest, above 0 and shallower than the tooth; give this or
        /// `crest_flat`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crest_r: Option<f64>,
        /// Number of teeth, at least 1: 1 for a single-form tool, more for a multi-form one.
        teeth: u32,
        /// Axial distance (mm) between neighbouring teeth, above 0 and wider than a crest; a
        /// multi-form tool's only (a single-form tool has none).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<f64>,
        /// Neck diameter (mm), above 0 and below `d`: the neck is narrower than the teeth.
        neck_d: f64,
        /// Length of the neck (mm) from the top of the teeth to the shank, at least 0.
        neck_len: f64,
    },
    /// Twist drill of diameter `d` (mm) with a pointed tip of included angle `point_angle`
    /// (D151): a cone from a sharp point up to the body diameter, then the cylinder. It cuts at
    /// its centre, and a hole's depth is its tip's, as a drill cycle reads Z. No operation takes
    /// it yet (roadmap M2l.23).
    Drill {
        /// Diameter (mm), above 0.
        d: f64,
        /// Included angle (degrees) of the point, above 0 and below 180: 118 or 135 for most
        /// twist drills. Required: no default (D151).
        point_angle: f64,
    },
}

/// A cone kind's shape in one place: half its tip diameter `a`, the tangent `t` of its half
/// angle and its body radius `big_r` (module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cone {
    a: f64,
    t: f64,
    big_r: f64,
}

impl Cone {
    /// The cone of included angle `angle` (degrees), tip diameter `tip` and body diameter `d`,
    /// or `None` for a shape that is none: an angle outside 0 < angle < 180, a tip outside
    /// 0 ≤ tip < d, a body diameter not finite and above 0, or an angle so narrow that the
    /// flank's height is not finite.
    fn new(angle: f64, tip: f64, d: f64) -> Option<Cone> {
        if !(angle > 0.0 && angle < 180.0 && d.is_finite() && d > 0.0 && tip >= 0.0 && tip < d) {
            return None;
        }
        // tan 45° exactly, so a 90° V-bit's depth is exactly half its width (libm's is an ulp
        // short).
        let t = if angle == 90.0 {
            1.0
        } else {
            m::tan(m::deg_to_rad(angle / 2.0))
        };
        let cone = Cone {
            a: tip / 2.0,
            t,
            big_r: d / 2.0,
        };
        (t > 0.0 && t.is_finite() && cone.height().is_finite()).then_some(cone)
    }

    /// H: the height above the tip where the flank meets the body.
    fn height(&self) -> f64 {
        (self.big_r - self.a) / self.t
    }
}

impl Cutter {
    /// Nominal cutting diameter: the end mills' diameter, the cone kinds' body diameter.
    pub fn diameter(&self) -> f64 {
        match *self {
            Cutter::Flat { d }
            | Cutter::Ball { d }
            | Cutter::Bull { d, .. }
            | Cutter::Vbit { d, .. }
            | Cutter::Chamfer { d, .. }
            | Cutter::Engraver { d, .. }
            | Cutter::ThreadMill { d, .. }
            | Cutter::Drill { d, .. } => d,
        }
    }

    /// The radius of the rounding where an end mill's bottom meets its side: 0 for a flat end
    /// mill, d/2 for a ball, `r` for a bull-nose. `None` for the cone kinds, whose flank is no
    /// rounding: a caller that models end mills must refuse them, never take a cone for a flat.
    /// `None` for the thread mill and the drill too.
    pub fn corner_radius(&self) -> Option<f64> {
        match *self {
            Cutter::Flat { .. } => Some(0.0),
            Cutter::Ball { d } => Some(d / 2.0),
            Cutter::Bull { r, .. } => Some(r),
            Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::ThreadMill { .. }
            | Cutter::Drill { .. } => None,
        }
    }

    /// The kind's tag in files: `flat`, `ball`, `bull`, `vbit`, `chamfer`, `engraver`,
    /// `thread_mill`, `drill`.
    pub fn kind(&self) -> &'static str {
        match self {
            Cutter::Flat { .. } => "flat",
            Cutter::Ball { .. } => "ball",
            Cutter::Bull { .. } => "bull",
            Cutter::Vbit { .. } => "vbit",
            Cutter::Chamfer { .. } => "chamfer",
            Cutter::Engraver { .. } => "engraver",
            Cutter::ThreadMill { .. } => "thread_mill",
            Cutter::Drill { .. } => "drill",
        }
    }

    /// The kind as users read it in messages ("ball end mill"); a plural adds an "s".
    pub fn kind_name(&self) -> &'static str {
        match self {
            Cutter::Flat { .. } => "flat end mill",
            Cutter::Ball { .. } => "ball end mill",
            Cutter::Bull { .. } => "bull-nose end mill",
            Cutter::Vbit { .. } => "V-bit",
            Cutter::Chamfer { .. } => "chamfer mill",
            Cutter::Engraver { .. } => "engraver",
            Cutter::ThreadMill { .. } => "thread mill",
            Cutter::Drill { .. } => "drill",
        }
    }

    /// The cone kinds' included angle (degrees), tip diameter and body diameter; `None` for an
    /// end mill, the thread mill and the drill (whose point is [`Cutter::drill_point`]).
    fn cone_data(&self) -> Option<(f64, f64, f64)> {
        match *self {
            Cutter::Flat { .. }
            | Cutter::Ball { .. }
            | Cutter::Bull { .. }
            | Cutter::ThreadMill { .. }
            | Cutter::Drill { .. } => None,
            Cutter::Vbit { d, angle, tip_d } | Cutter::Chamfer { d, angle, tip_d } => {
                Some((angle, tip_d, d))
            }
            Cutter::Engraver { d, angle, tip_flat } => Some((angle, tip_flat, d)),
        }
    }

    /// A drill's point: the cone of its `point_angle` from a sharp tip up to its diameter;
    /// `None` for every other kind and for a point that is no shape (an angle outside
    /// 0 < angle < 180, a diameter not finite and above 0).
    fn drill_point(&self) -> Option<Cone> {
        match *self {
            Cutter::Drill { d, point_angle } => Cone::new(point_angle, 0.0, d),
            _ => None,
        }
    }

    /// The included angle (degrees) of a cone kind; `None` for an end mill and the thread mill
    /// (whose tooth's angle is [`Cutter::thread_form`]'s, never a cone's).
    pub fn included_angle(&self) -> Option<f64> {
        self.cone_data().map(|(angle, _, _)| angle)
    }

    /// The diameter of a cone kind's tip flat (a V-bit's or chamfer mill's `tip_d`, an
    /// engraver's `tip_flat`); `None` for an end mill and the thread mill.
    pub fn tip_diameter(&self) -> Option<f64> {
        self.cone_data().map(|(_, tip, _)| tip)
    }

    /// The height above the tip where a cone kind's flank meets its body, H = (R − a) / tan θ
    /// (module docs): the deepest a cut is still as narrow as the cone. `None` for an end mill
    /// and for a cone that is none (see [`Cutter::profile`]).
    pub fn cone_height(&self) -> Option<f64> {
        let (angle, tip, d) = self.cone_data()?;
        Cone::new(angle, tip, d).map(|c| c.height())
    }

    /// The thread mill's data as [`ThreadForm::new`] reads it; `None` for every other kind.
    fn thread_data(&self) -> Option<ThreadData> {
        match *self {
            Cutter::ThreadMill {
                d,
                form_angle,
                crest_flat,
                crest_r,
                teeth,
                pitch,
                neck_d,
                neck_len,
            } => Some(ThreadData {
                d,
                form_angle,
                crest_flat,
                crest_r,
                teeth,
                pitch,
                neck_d,
                neck_len,
            }),
            _ => None,
        }
    }

    /// The thread mill's shape; `None` for every other kind and for a thread mill whose data
    /// is no shape (`Tool::validate` names the field).
    pub fn thread_form(&self) -> Option<ThreadForm> {
        ThreadForm::new(self.thread_data()?).ok()
    }

    /// Whether the radius of the cutter's section can fall as the height rises: the thread
    /// mill's, whose teeth are wider than its neck. A caller that takes the shape above the
    /// lower envelope ([`Cutter::profile`]) for the tool, or [`Cutter::radius_at`] for the
    /// section, must refuse such a cutter (`unsupported`, golden rule 2).
    pub fn is_undercut(&self) -> bool {
        match self {
            Cutter::Flat { .. }
            | Cutter::Ball { .. }
            | Cutter::Bull { .. }
            | Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::Drill { .. } => false,
            Cutter::ThreadMill { .. } => true,
        }
    }

    /// The same shape with cutting diameter `d` (used for a measured diameter). A ball stays a
    /// ball: its radius is half the diameter by definition. A bull-nose keeps its corner radius:
    /// a measured diameter is taken across the side, where wear and runout show, and says nothing
    /// about the separately ground corner, so the nominal `r` stays the best known value and the
    /// difference goes into the width of the flat bottom; scaling `r` would model a corner change
    /// nobody measured. `Tool::validate` rejects a measured diameter that leaves no flat bottom.
    /// A cone kind keeps its angle and tip and takes `d` as its body diameter; `Tool::validate`
    /// rejects a measured diameter on a cone kind, whose cut width comes from its angle and tip.
    /// A thread mill keeps its form and neck (`Tool::validate` rejects a measured diameter on
    /// it too).
    pub fn with_diameter(&self, d: f64) -> Cutter {
        match *self {
            Cutter::Flat { .. } => Cutter::Flat { d },
            Cutter::Ball { .. } => Cutter::Ball { d },
            Cutter::Bull { r, .. } => Cutter::Bull { d, r },
            Cutter::Vbit { angle, tip_d, .. } => Cutter::Vbit { d, angle, tip_d },
            Cutter::Chamfer { angle, tip_d, .. } => Cutter::Chamfer { d, angle, tip_d },
            Cutter::Engraver {
                angle, tip_flat, ..
            } => Cutter::Engraver { d, angle, tip_flat },
            Cutter::ThreadMill {
                form_angle,
                crest_flat,
                crest_r,
                teeth,
                pitch,
                neck_d,
                neck_len,
                ..
            } => Cutter::ThreadMill {
                d,
                form_angle,
                crest_flat,
                crest_r,
                teeth,
                pitch,
                neck_d,
                neck_len,
            },
            Cutter::Drill { point_angle, .. } => Cutter::Drill { d, point_angle },
        }
    }

    /// Height of the cutter's lower envelope above the tip at radial distance `rho` from the
    /// axis (the module's `Source:` note has the formulas). `None` outside the cutter (`rho`
    /// negative, beyond the radius or NaN) and for a shape that is none (a bull-nose corner
    /// radius outside 0 < r ≤ d/2; a cone kind's angle outside 0 < angle < 180, tip outside
    /// 0 ≤ tip < d or body diameter not finite; a thread mill's data that is no
    /// [`ThreadForm`]; a height that is not finite).
    ///
    /// The thread mill's lower envelope is its lowest tooth's lower side
    /// ([`ThreadForm::lower`]), monotonic in ρ like every kind's; but unlike the others, the tool
    /// is not everything above it within its radius: the neck above the teeth is narrower
    /// ([`Cutter::is_undercut`], [`Cutter::section_radius`]).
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
            Cutter::Vbit { .. } | Cutter::Chamfer { .. } | Cutter::Engraver { .. } => {
                let (angle, tip, d) = self.cone_data()?;
                let c = Cone::new(angle, tip, d)?;
                if rho <= c.a {
                    0.0
                } else {
                    // At the rim exactly H, never an ulp past it.
                    ((rho - c.a) / c.t).min(c.height())
                }
            }
            Cutter::ThreadMill { .. } => self.thread_form()?.lower(rho)?,
            // The point: a cone from a sharp tip (D151).
            Cutter::Drill { .. } => {
                let c = self.drill_point()?;
                (rho / c.t).min(c.height())
            }
        };
        z.is_finite().then_some(z)
    }

    /// The radius of the cutter's cross-section at height `h` above the tip: the widest point
    /// of the shape at or below `h`, the inverse of [`Cutter::profile`] where it rises. A flat
    /// end mill: R from the tip up; a ball: √(h (2R − h)) below R; a bull-nose:
    /// R − r + √(h (2r − h)) below r; a cone kind: min(a + h·tan θ, R). From there up it is the
    /// cylinder of radius R, without end: where the flutes end is the tool's
    /// ([`Tool::cutting_radius`]). `None` for `h` negative or NaN and for a shape that is none
    /// (as [`Cutter::profile`]).
    ///
    /// `None` for the thread mill, whose section narrows above each crest: the widest point at
    /// or below `h` is not the radius there, and a caller that took it for one would model the
    /// neck as cutting. Its exact radius is [`Cutter::section_radius`].
    pub fn radius_at(&self, h: f64) -> Option<f64> {
        if h.is_nan() || h < 0.0 {
            return None;
        }
        let big_r = self.diameter() / 2.0;
        if !(big_r.is_finite() && big_r > 0.0) {
            return None;
        }
        // √(h (2c − h)) for h below c, c from there: a circle of radius c about (0, c).
        let arc = |c: f64| {
            if h >= c {
                c
            } else {
                (h * (2.0 * c - h)).sqrt()
            }
        };
        let rho = match *self {
            Cutter::Flat { .. } => big_r,
            Cutter::Ball { .. } => arc(big_r),
            Cutter::Bull { r, .. } => {
                if !(r > 0.0 && r <= big_r) {
                    return None;
                }
                big_r - r + arc(r)
            }
            Cutter::Vbit { .. } | Cutter::Chamfer { .. } | Cutter::Engraver { .. } => {
                let (angle, tip, d) = self.cone_data()?;
                let c = Cone::new(angle, tip, d)?;
                if h >= c.height() {
                    big_r
                } else {
                    (c.a + h * c.t).min(big_r)
                }
            }
            Cutter::ThreadMill { .. } => return None,
            Cutter::Drill { .. } => {
                let c = self.drill_point()?;
                if h >= c.height() {
                    big_r
                } else {
                    (h * c.t).min(big_r)
                }
            }
        };
        (rho.is_finite() && rho <= big_r).then_some(rho)
    }

    /// The exact radius of the cutter's section at height `h` above the tip. For the end mills
    /// and the cone kinds, whose section only widens upwards, it is [`Cutter::radius_at`]: the
    /// cylinder of radius d/2 continues without end. For the thread mill it is
    /// [`ThreadForm::section_radius`], **not monotonic** in `h`: R at each crest, less between
    /// the teeth, the neck's radius above them, and `None` above the neck, where the tool's
    /// shank (`Tool::shank_d`) begins. `None` for `h` negative or NaN and for a shape that is
    /// none.
    pub fn section_radius(&self, h: f64) -> Option<f64> {
        match self {
            Cutter::ThreadMill { .. } => self.thread_form()?.section_radius(h),
            _ => self.radius_at(h),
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
    /// Cutting shape: the end mills `flat`, `ball` and `bull`, the cone kinds `vbit`, `chamfer`
    /// and `engraver`, `thread_mill` and `drill` (angles are included angles).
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

    /// The radius the tool cuts at height `h` above its tip: the effective cutter's
    /// [`Cutter::radius_at`] up to the flute length, `None` above it (the shank does not cut)
    /// and where that is `None`.
    pub fn cutting_radius(&self, h: f64) -> Option<f64> {
        if h.is_nan() || self.flute_length.is_nan() || h > self.flute_length {
            return None;
        }
        self.effective_cutter().radius_at(h)
    }

    /// The ramp limit in degrees: `max_ramp_angle`, or 90 for centre-cutting tools and 0
    /// otherwise (oracle.md §2).
    pub fn ramp_limit(&self) -> f64 {
        self.max_ramp_angle
            .unwrap_or(if self.center_cutting { 90.0 } else { 0.0 })
    }

    /// Checks a cone kind's body diameter `d`, included `angle` and tip diameter `tip` (field
    /// `tip_field`): the first problem with its field name.
    fn check_cone(&self, d: f64, angle: f64, tip_field: &str, tip: f64) -> Result<(), ToolError> {
        let err = |field: &str, message: String| {
            Err(ToolError {
                number: self.number,
                field: field.to_owned(),
                message,
            })
        };
        if !(d.is_finite() && d > 0.0) {
            return err(
                "cutter.d",
                format!("must be a finite number above 0, is {d}"),
            );
        }
        if !(angle > 0.0 && angle < 180.0) {
            return err(
                "cutter.angle",
                format!("must be the included angle in degrees, above 0 and below 180, is {angle}"),
            );
        }
        if !(tip >= 0.0 && tip < d) {
            return err(
                tip_field,
                format!(
                    "must be at least 0 (a sharp point) and below the body diameter cutter.d = \
                     {d}, is {tip}"
                ),
            );
        }
        if Cone::new(angle, tip, d).is_none() {
            return err(
                "cutter.angle",
                format!("{angle} degrees is too narrow: the flank would have no finite height"),
            );
        }
        Ok(())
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
            Cutter::Vbit { d, angle, tip_d } | Cutter::Chamfer { d, angle, tip_d } => {
                self.check_cone(d, angle, "cutter.tip_d", tip_d)?;
            }
            Cutter::Engraver { d, angle, tip_flat } => {
                self.check_cone(d, angle, "cutter.tip_flat", tip_flat)?;
            }
            Cutter::ThreadMill { .. } => {
                if let Some(data) = self.cutter.thread_data()
                    && let Err((field, message)) = ThreadForm::new(data)
                {
                    return err(&format!("cutter.{field}"), message);
                }
            }
            Cutter::Drill { d, point_angle } => {
                positive("cutter.d", d)?;
                if !(point_angle > 0.0 && point_angle < 180.0) {
                    return err(
                        "cutter.point_angle",
                        format!(
                            "must be the point's included angle in degrees, above 0 and below \
                             180, is {point_angle}"
                        ),
                    );
                }
                if self.cutter.drill_point().is_none() {
                    return err(
                        "cutter.point_angle",
                        format!(
                            "{point_angle} degrees is too narrow: the point would have no finite \
                             height"
                        ),
                    );
                }
                if !self.center_cutting {
                    return err(
                        "center_cutting",
                        "a drill cuts at its centre: center_cutting must be true".to_owned(),
                    );
                }
            }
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
            if self.cutter.included_angle().is_some() {
                return err(
                    "measured_d",
                    format!(
                        "a {}'s cut width comes from its angle and tip, not a measured \
                         diameter: enter the measured angle and tip and leave measured_d empty",
                        self.cutter.kind_name()
                    ),
                );
            }
            if matches!(self.cutter, Cutter::ThreadMill { .. }) {
                return err(
                    "measured_d",
                    "a thread mill's teeth are ground to their form: enter the measured crest \
                     diameter as cutter.d and leave measured_d empty"
                        .to_owned(),
                );
            }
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
        // The teeth cut, and the neck lies between them and the holder.
        if let Some(form) = self.cutter.thread_form() {
            let teeth = form.teeth_height();
            if self.flute_length < teeth {
                return err(
                    "flute_length",
                    format!(
                        "{} is shorter than the thread mill's teeth, {teeth} from the tip to \
                         where the top tooth meets the neck",
                        self.flute_length
                    ),
                );
            }
            if self.stickout < form.neck_top() {
                return err(
                    "stickout",
                    format!(
                        "{} is shorter than the thread mill's teeth and neck, {}",
                        self.stickout,
                        form.neck_top()
                    ),
                );
            }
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
mod cone_tests;
#[cfg(test)]
mod drill_tests;
#[cfg(test)]
mod thread_tests;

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
            assert_eq!(c.corner_radius(), Some(r));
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
        assert_eq!(flat.corner_radius(), Some(0.0));
        assert_eq!(ball.corner_radius(), Some(3.0));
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
        let cone = |kind: &str| {
            serde_json::from_str::<Cutter>(&format!(
                r#"{{"kind":"{kind}","d":6,"angle":90,"{}":0}}"#,
                if kind == "engraver" {
                    "tip_flat"
                } else {
                    "tip_d"
                }
            ))
            .unwrap()
        };
        for (kind, name) in [
            ("vbit", "V-bit"),
            ("chamfer", "chamfer mill"),
            ("engraver", "engraver"),
        ] {
            assert_eq!(cone(kind).kind(), kind);
            assert_eq!(cone(kind).kind_name(), name);
        }
        for (c, kind) in [
            (Cutter::Flat { d: 1.0 }, "flat"),
            (Cutter::Ball { d: 1.0 }, "ball"),
            (Cutter::Bull { d: 1.0, r: 0.1 }, "bull"),
        ] {
            assert_eq!(c.kind(), kind);
            // The tag is the file's own.
            assert_eq!(serde_json::to_value(c).unwrap()["kind"], kind);
        }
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
            (
                Cutter::Vbit {
                    d: 6.35,
                    angle: 90.0,
                    tip_d: 0.0,
                },
                r#"{"kind":"vbit","d":6.35,"angle":90.0,"tip_d":0.0}"#,
            ),
            (
                Cutter::Chamfer {
                    d: 12.0,
                    angle: 90.0,
                    tip_d: 2.0,
                },
                r#"{"kind":"chamfer","d":12.0,"angle":90.0,"tip_d":2.0}"#,
            ),
            (
                Cutter::Engraver {
                    d: 3.175,
                    angle: 30.0,
                    tip_flat: 0.2,
                },
                r#"{"kind":"engraver","d":3.175,"angle":30.0,"tip_flat":0.2}"#,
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
            // Every cone field is required, and each kind has its own tip field.
            r#"{"kind":"vbit","d":6,"angle":90}"#,
            r#"{"kind":"vbit","d":6,"tip_d":0}"#,
            r#"{"kind":"vbit","angle":90,"tip_d":0}"#,
            r#"{"kind":"vbit","d":6,"angle":90,"tip_flat":0}"#,
            r#"{"kind":"engraver","d":6,"angle":90,"tip_d":0}"#,
            r#"{"kind":"chamfer","d":6,"angle":90,"tip_d":0,"body_d":6}"#,
            r#"{"kind":"v_bit","d":6,"angle":90,"tip_d":0}"#,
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
