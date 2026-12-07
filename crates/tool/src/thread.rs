//! The thread mill's shape (cutter kind `thread_mill`): its teeth, its neck and the exact radius
//! of its section at every height above the tip.
//!
//! Source: ISO 68-1 (ISO general purpose screw threads, basic profile) and the public geometry
//! of thread-mill tools, in our own words. In an axial section an ISO metric thread is bounded
//! by straight flanks that stand at half the form angle (60° in all, so 30° each) from the plane
//! normal to the axis; the basic profile cuts the tips of the fundamental triangle off with flats
//! parallel to the axis, and a tool may round them instead. A thread mill carries that form as a
//! tooth: a ring around its axis whose axial section is the thread's groove, a crest at the
//! largest radius with a flank on either side running inward. A single-form tool has one tooth
//! and cuts the thread one turn at a time; a multi-form tool has a row of equal teeth a fixed
//! axial pitch apart. Above the teeth a neck, narrower than them, gives the teeth reach into a
//! bore; above the neck the shank (the tool's `shank_d`) runs to the holder.
//!
//! The model, with ρ the distance from the axis and h the height above the tip, both in mm:
//!
//! - R = d/2 is the crest radius, rₙ = neck_d/2 the neck's, 0 < rₙ < R; t = tan(α/2) for the
//!   form angle α, β = α/2.
//! - Tooth k (from 0 at the tip) is symmetric about the plane h = cₖ. At an axial distance
//!   s ≥ 0 from that plane its radius is, on the crest (s ≤ s꜀), R for a flat crest and
//!   R − ρ꜀ + √(ρ꜀² − s²) for a crest rounded with radius ρ꜀; on the flank beyond it,
//!   R − (s − e)/t. Here e is the flank's axial distance from the centre plane at radius R
//!   (w/2 for a flat of axial width w, ρ꜀ (√(1 + t²) − t) for the rounding, whose arc meets
//!   both flanks tangentially and touches ρ = R) and s꜀ is the crest's half-width (w/2, or
//!   ρ꜀ cos β = ρ꜀ / √(1 + t²) where the arc meets the flank, at ρ = R − ρ꜀ (1 − sin β)).
//! - The core is the neck's cylinder of radius rₙ from the tip up. The lowest tooth's lower
//!   flank meets it at the tip, h = 0, so c₀ = e + (R − rₙ) t, and cₖ = c₀ + k p for the pitch
//!   p. Between two teeth the flanks meet in a V at s = p/2 when that lies outside the core, and
//!   the core shows between them otherwise.
//! - The teeth end where the top tooth's upper flank meets the core, at H꜀ = cₙ₋₁ + c₀; the
//!   neck runs from there to Hₙ = H꜀ + neck_len.
//!
//! So the section's radius at h is max(rₙ, the nearest tooth's radius) up to H꜀ and rₙ above
//! it, up to Hₙ ([`ThreadForm::section_radius`]). It is **not monotonic** in h: it rises to R at
//! each crest and falls back to the root or the core between teeth and on the neck. The lower
//! envelope, the lowest point of the tool at each radius, is the lowest tooth's lower side, and
//! it is monotonic: z(ρ) = 0 up to rₙ, (ρ − rₙ) t on the flank and c₀ − √(ρ꜀² − (ρ − R + ρ꜀)²)
//! on a rounded crest ([`ThreadForm::lower`]). Every material above that envelope is not part
//! of the tool: the neck leaves a groove above the teeth that a model of "everything above the
//! envelope within the radius", right for the end mills and the cones, would call cut.

use pathcraft_geom::m;

/// A thread mill's shape worked out from its data (module docs): the crest and neck radii, the
/// tangent of the half form angle, the teeth's crest, positions and pitch, and the neck.
/// [`ThreadForm::new`] accepts only a shape that is one; every method is then total.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadForm {
    big_r: f64,
    neck_r: f64,
    t: f64,
    /// ρ꜀ of a rounded crest, 0 for a flat one.
    crest_r: f64,
    /// e: the flank's axial distance from a tooth's centre plane at radius R.
    e: f64,
    /// s꜀: the crest's axial half-width.
    crest_half: f64,
    teeth: u32,
    /// p; 0 for a single-form tool.
    pitch: f64,
    neck_len: f64,
}

/// What [`ThreadForm::new`] reads: the thread mill's data as `Cutter::ThreadMill` holds it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ThreadData {
    pub d: f64,
    pub form_angle: f64,
    pub crest_flat: Option<f64>,
    pub crest_r: Option<f64>,
    pub teeth: u32,
    pub pitch: Option<f64>,
    pub neck_d: f64,
    pub neck_len: f64,
}

/// A field of the cutter (without the `cutter.` prefix) and what is wrong with it.
pub(crate) type FormError = (&'static str, String);

impl ThreadForm {
    /// The shape of `data`, or the first field that makes it none, with the reason.
    pub(crate) fn new(data: ThreadData) -> Result<ThreadForm, FormError> {
        let ThreadData {
            d,
            form_angle,
            crest_flat,
            crest_r,
            teeth,
            pitch,
            neck_d,
            neck_len,
        } = data;
        if !(d.is_finite() && d > 0.0) {
            return Err(("d", format!("must be a finite number above 0, is {d}")));
        }
        if !(form_angle > 0.0 && form_angle < 180.0) {
            return Err((
                "form_angle",
                format!(
                    "must be the tooth's included angle in degrees, above 0 and below 180 (60 \
                     for ISO metric threads), is {form_angle}"
                ),
            ));
        }
        let t = m::tan(m::deg_to_rad(form_angle / 2.0));
        if !(t.is_finite() && t > 0.0) {
            return Err((
                "form_angle",
                format!("{form_angle} degrees gives the flanks no finite slope"),
            ));
        }
        if !(neck_d.is_finite() && neck_d > 0.0) {
            return Err((
                "neck_d",
                format!("must be a finite number above 0, is {neck_d}"),
            ));
        }
        if neck_d >= d {
            return Err((
                "neck_d",
                format!(
                    "{neck_d} is not below the teeth's crest diameter cutter.d = {d}: the neck \
                     must be narrower than the teeth"
                ),
            ));
        }
        if !(neck_len.is_finite() && neck_len >= 0.0) {
            return Err((
                "neck_len",
                format!("must be a finite number, at least 0, is {neck_len}"),
            ));
        }
        let big_r = d / 2.0;
        let neck_r = neck_d / 2.0;
        // √(1 + t²) = 1 / cos β.
        let sec = (1.0 + t * t).sqrt();
        let (rounding, e, crest_half) = match (crest_flat, crest_r) {
            (Some(w), None) => {
                if !(w.is_finite() && w >= 0.0) {
                    return Err((
                        "crest_flat",
                        format!("must be a finite number, at least 0 (a sharp crest), is {w}"),
                    ));
                }
                (0.0, w / 2.0, w / 2.0)
            }
            (None, Some(r)) => {
                if !(r.is_finite() && r > 0.0) {
                    return Err((
                        "crest_r",
                        format!(
                            "must be a finite number above 0, is {r}; a sharp crest is \
                             crest_flat 0"
                        ),
                    ));
                }
                // Where the arc meets the flank: R − ρ꜀ (1 − sin β), sin β = t / √(1 + t²).
                let depth = r * (1.0 - t / sec);
                if depth >= big_r - neck_r {
                    return Err((
                        "crest_r",
                        format!(
                            "{r} rounds the crest {depth} deep, not less than the tooth's depth \
                             (cutter.d − cutter.neck_d) / 2 = {}",
                            big_r - neck_r
                        ),
                    ));
                }
                (r, r * (sec - t), r / sec)
            }
            (Some(_), Some(_)) => {
                return Err((
                    "crest_r",
                    "a crest is flat or rounded: give crest_flat or crest_r, not both".to_owned(),
                ));
            }
            (None, None) => {
                return Err((
                    "crest_flat",
                    "the crest needs its flat's axial width (crest_flat, 0 for a sharp crest) or \
                     its radius (crest_r)"
                        .to_owned(),
                ));
            }
        };
        let pitch = match (teeth, pitch) {
            (0, _) => {
                return Err((
                    "teeth",
                    "must be at least 1: 1 for a single-form thread mill, more for a multi-form \
                     one"
                    .to_owned(),
                ));
            }
            (1, None) => 0.0,
            (1, Some(_)) => {
                return Err((
                    "pitch",
                    "a single-form thread mill (teeth 1) has no pitch between teeth: remove it"
                        .to_owned(),
                ));
            }
            (_, None) => {
                return Err((
                    "pitch",
                    format!(
                        "a multi-form thread mill ({teeth} teeth) needs the pitch of its teeth"
                    ),
                ));
            }
            (_, Some(p)) => {
                if !(p.is_finite() && p > 0.0) {
                    return Err(("pitch", format!("must be a finite number above 0, is {p}")));
                }
                if p <= 2.0 * crest_half {
                    return Err((
                        "pitch",
                        format!(
                            "{p} is not wider than a tooth's crest, {}: the teeth would run \
                             into one another",
                            2.0 * crest_half
                        ),
                    ));
                }
                p
            }
        };
        let form = ThreadForm {
            big_r,
            neck_r,
            t,
            crest_r: rounding,
            e,
            crest_half,
            teeth,
            pitch,
            neck_len,
        };
        if !form.neck_top().is_finite() {
            return Err((
                "teeth",
                format!(
                    "{teeth} teeth at a pitch of {pitch} reach no finite height; the shape is \
                     too large"
                ),
            ));
        }
        Ok(form)
    }

    /// R: the crest radius.
    pub fn crest_radius(&self) -> f64 {
        self.big_r
    }

    /// rₙ: the neck's (and the core's) radius.
    pub fn neck_radius(&self) -> f64 {
        self.neck_r
    }

    /// tan(α/2) for the form angle α: the flank's axial rise per mm inward.
    pub fn tan_half_angle(&self) -> f64 {
        self.t
    }

    /// The number of teeth, at least 1.
    pub fn teeth(&self) -> u32 {
        self.teeth
    }

    /// The axial distance between neighbouring teeth; 0 for a single-form tool.
    pub fn pitch(&self) -> f64 {
        self.pitch
    }

    /// cₖ: the height of tooth `k`'s centre plane above the tip (k from 0 at the tip; any k,
    /// also one past the last tooth).
    pub fn crest_height(&self, k: u32) -> f64 {
        self.e + (self.big_r - self.neck_r) * self.t + f64::from(k) * self.pitch
    }

    /// H꜀: where the top tooth's upper flank meets the core, the top of the teeth.
    pub fn teeth_height(&self) -> f64 {
        self.crest_height(self.teeth.saturating_sub(1)) + self.crest_height(0)
    }

    /// Hₙ: the top of the neck, where the shank begins.
    pub fn neck_top(&self) -> f64 {
        self.teeth_height() + self.neck_len
    }

    /// One tooth's radius at the axial distance `s` ≥ 0 from its centre plane: the crest, then
    /// the flank, which runs on below the core (the caller takes the core's radius over it).
    fn tooth_radius(&self, s: f64) -> f64 {
        if s <= self.crest_half {
            if self.crest_r > 0.0 {
                let r = self.crest_r;
                self.big_r - r + ((r - s) * (r + s)).max(0.0).sqrt()
            } else {
                self.big_r
            }
        } else {
            self.big_r - (s - self.e) / self.t
        }
    }

    /// The radius of the tool's section at height `h` above the tip, exactly: the nearest
    /// tooth's radius or the core's, whichever is larger, up to [`ThreadForm::teeth_height`],
    /// the neck's up to [`ThreadForm::neck_top`]. **Not monotonic** in `h` (module docs).
    /// `None` below the tip, above the neck (the shank is the tool's, not the cutter's) and for
    /// NaN.
    pub fn section_radius(&self, h: f64) -> Option<f64> {
        if !(0.0..=self.neck_top()).contains(&h) {
            return None;
        }
        if h > self.teeth_height() {
            return Some(self.neck_r);
        }
        let c0 = self.crest_height(0);
        let last = self.teeth.saturating_sub(1);
        // The teeth on either side of h (one and the same for a single-form tool); the nearer
        // is the wider, and taking both keeps a rounding at the midpoint harmless.
        let k = if self.pitch > 0.0 {
            ((h - c0) / self.pitch).floor().clamp(0.0, f64::from(last))
        } else {
            0.0
        };
        // k lies in 0..=last, a u32, so the conversion is exact.
        let below = k as u32;
        let above = below.saturating_add(1).min(last);
        let widest = [below, above]
            .into_iter()
            .map(|i| self.tooth_radius((h - self.crest_height(i)).abs()))
            .fold(self.neck_r, f64::max);
        Some(widest.min(self.big_r))
    }

    /// The height of the tool's lower envelope above the tip at the distance `rho` from the
    /// axis: 0 across the core, then the lowest tooth's lower flank (ρ − rₙ)·t and its rounded
    /// crest; monotonic. `None` outside 0 ≤ ρ ≤ R and for NaN.
    pub fn lower(&self, rho: f64) -> Option<f64> {
        if !(0.0..=self.big_r).contains(&rho) {
            return None;
        }
        if rho <= self.neck_r {
            return Some(0.0);
        }
        let r = self.crest_r;
        // On a flat crest's tooth the flank runs to R, where (R − rₙ) t = c₀ − w/2 is the
        // crest's lower edge.
        let flank_end = self.big_r - r * (1.0 - self.t / (1.0 + self.t * self.t).sqrt());
        let z = if r > 0.0 && rho > flank_end {
            let u = rho - (self.big_r - r);
            self.crest_height(0) - ((r - u) * (r + u)).max(0.0).sqrt()
        } else {
            (rho - self.neck_r) * self.t
        };
        z.is_finite().then_some(z)
    }
}
