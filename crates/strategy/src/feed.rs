//! Feed modulation: a feed per move from the tool's engagement, at equal maximum chip load.
//!
//! Source: S.-H. Bae, K. Ko, B. H. Kim, B. K. Choi, "Automatic feedrate adjustment for pocket
//! machining", Computer-Aided Design 35 (2003) 495–500: the feed of each move is set from the
//! radial engagement so that the maximum uncut chip thickness stays at its value for the
//! nominal cut. The chip thickness of a round tool is the classical approximation of milling
//! theory for a feed per tooth much smaller than the radius (the tooth path a circle moved by
//! the feed per tooth; G. Boothroyd, W. A. Knight, "Fundamentals of Machining and Machine
//! Tools", 3rd ed., CRC 2006, the chapter on milling).
//!
//! **Chip thickness.** A tooth of a flat end mill of radius r at the angle ψ from the direction
//! of travel (in the front half, |ψ| ≤ 90°) cuts the chip the tool advanced by since the tooth
//! before it, measured along the edge's normal: the feed per tooth f_z times the share of the
//! travel along that normal, h(ψ) = f_z·cos ψ. A tooth cuts only where the edge is engaged
//! (`engagement`), so the maximum chip of a tool position is f_z·c with
//! c = max cos ψ over its engaged arcs. For a straight cut at radial depth a ≤ r beside the
//! material the previous pass left, the engaged arc runs from the side, |ψ| = 90°, to
//! |ψ| = 90° − φ, where φ = arccos(1 − a/r) is the engagement; so c = cos(90° − φ) = sin φ.
//! Past φ = 90° (a > r, up to a slot at φ = 180°) the arc contains the direction of travel and
//! c = 1. That is the rule of Bae et al., h_max = f_z·sin φ for φ ≤ 90° and f_z beyond, and
//! [`chip_ratio`] gives it. Taking c from the arcs, as [`sample_chip_ratio`] does, gives the
//! same where the engagement starts at the side, as every cut beside earlier passes does, and
//! the exact maximum of the same formula elsewhere (an arc ahead of the tool that does not
//! reach its side: the corner of an earlier pass). The tool translates, so a curved path
//! changes the chip only through the engagement, which is measured along it.
//!
//! **Equal chip load.** At a fixed spindle speed the feed per tooth is proportional to the
//! feed, so the largest chip of a position is proportional to F·c. The operation's cut feed is
//! meant for its nominal engagement, a straight cut at its stepover s (a fraction of the
//! diameter, a = s·d = 2s·r): φ_nom = arccos(1 − 2s) ([`nominal_engagement`]), c_nom =
//! [`chip_ratio`]`(φ_nom)`. A move keeps F·c at most at that load where it engages most:
//! its scale is c_nom / c_move, with c_move the largest c of its samples, so the load is never
//! exceeded at a sample of the move. A move without engagement would run infinitely fast; the
//! scale is bounded to [[`MIN_SCALE`], [`MAX_SCALE`]] and each bound reports the moves it binds
//! (the caller turns them into diagnostics, golden rule 2): the low bound leaves the chip above
//! the nominal one, the high bound only runs slower than the rule would allow. A move without
//! samples (along the tool axis) keeps the scale 1. Linking caps the result within the
//! machine's limits.
//!
//! [`modulate`] measures a chain on the material it cuts, removing as it goes
//! (`engagement::along_removing`), and returns its scales and the material after it; it knows
//! nothing of the operation that made the chain.

use crate::Chain;
use crate::code;
use crate::engagement;
use crate::engagement::EngagementError;
use crate::engagement::Profile;
use crate::engagement::Sample;
use crate::engagement::Sampling;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::m;
use std::fmt;

/// The smallest factor on the cut feed: a move engaged more than its load allows still runs
/// at this share of the cut feed, and its chip is above the nominal one (reported).
pub const MIN_SCALE: f64 = 0.2;
/// The largest factor on the cut feed: a move engaged less (or not at all) runs at most this
/// many times the cut feed, before the machine's limits.
pub const MAX_SCALE: f64 = 3.0;

/// Why feed scales could not be computed.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedError {
    /// The stepover must be a finite fraction of the diameter above 0.
    BadStepover { stepover: f64 },
    /// The nominal engagement must be finite, above 0 and at most π.
    BadNominal { nominal: f64 },
    /// A sample belongs to no move of the chain, or its engagement is not a finite number.
    BadProfile { what: String },
    /// Measuring the engagement failed.
    Engagement(EngagementError),
}

impl FeedError {
    /// The error code a strategy reports it under.
    pub fn code(&self) -> &'static str {
        match self {
            FeedError::Engagement(e) => e.code(),
            FeedError::BadStepover { .. }
            | FeedError::BadNominal { .. }
            | FeedError::BadProfile { .. } => code::INVALID_VALUE,
        }
    }
}

impl fmt::Display for FeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeedError::BadStepover { stepover } => write!(
                f,
                "the stepover must be a finite fraction of the diameter above 0, is {stepover}"
            ),
            FeedError::BadNominal { nominal } => write!(
                f,
                "the nominal engagement must be finite, above 0 and at most π radians, is \
                 {nominal}"
            ),
            FeedError::BadProfile { what } => write!(f, "the engagement profile {what}"),
            FeedError::Engagement(e) => write!(f, "measuring the engagement: {e}"),
        }
    }
}

impl std::error::Error for FeedError {}

impl From<EngagementError> for FeedError {
    fn from(e: EngagementError) -> Self {
        FeedError::Engagement(e)
    }
}

/// The engagement (radians) of a straight cut at radial depth `stepover` times the diameter:
/// arccos(1 − 2·stepover), π (a slot) from a stepover of 1 on.
pub fn nominal_engagement(stepover: f64) -> Result<f64, FeedError> {
    if !(stepover.is_finite() && stepover > 0.0) {
        return Err(FeedError::BadStepover { stepover });
    }
    Ok(m::acos((1.0 - 2.0 * stepover).max(-1.0)))
}

/// The largest chip of an engagement φ (radians) that starts at the tool's side, as a share of
/// the feed per tooth: sin φ up to 90°, 1 beyond (Bae et al.); 0 for no engagement.
pub fn chip_ratio(phi: f64) -> f64 {
    if phi.is_nan() || phi <= 0.0 {
        0.0
    } else if phi >= m::PI / 2.0 {
        1.0
    } else {
        m::sin(phi)
    }
}

/// The largest chip of a sample, as a share of the feed per tooth: the largest cos ψ over its
/// engaged arcs, ψ the angle from its direction of travel; 0 without engagement. `None` when an
/// arc or the direction is not a finite number.
pub fn sample_chip_ratio(s: &Sample) -> Option<f64> {
    let d = s.direction;
    if !d.is_finite() {
        return None;
    }
    let base = m::atan2(d.y, d.x);
    let mut best: f64 = 0.0;
    for arc in &s.engagement.arcs {
        let (a, b) = (arc.from - base, arc.to - base);
        if !(a.is_finite() && b.is_finite()) {
            return None;
        }
        // Each arc lies within a quarter turn of the direction (the front half): cos falls
        // away from ψ = 0 on either side.
        let c = if a <= 0.0 && b >= 0.0 {
            1.0
        } else {
            m::cos(a.abs().min(b.abs()))
        };
        best = best.max(c.clamp(0.0, 1.0));
    }
    Some(best)
}

/// Moves a bound of the scale binds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bound {
    /// How many moves.
    pub moves: usize,
    /// The first of them (its index in the chain).
    pub first: Option<usize>,
}

impl Bound {
    fn add(&mut self, k: usize) {
        self.moves += 1;
        self.first.get_or_insert(k);
    }
}

/// The feed scale of each move of a chain, and where the bounds bind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scales {
    /// One factor on the cut feed per move, within [`MIN_SCALE`] and [`MAX_SCALE`].
    pub scales: Vec<f64>,
    /// The largest chip of each move as a share of the feed per tooth (`c_move`), 0 for a move
    /// without engagement or samples.
    pub chip: Vec<f64>,
    /// Moves raised to [`MIN_SCALE`]: their chip is above the nominal one.
    pub at_min: Bound,
    /// Moves lowered to [`MAX_SCALE`]: engaged little or not at all.
    pub at_max: Bound,
}

/// The scale of each of `moves` moves from the engagement `profile` along them, at equal
/// maximum chip load with the nominal engagement `nominal` (radians, see the module note).
pub fn move_scales(profile: &Profile, moves: usize, nominal: f64) -> Result<Scales, FeedError> {
    if !(nominal.is_finite() && nominal > 0.0 && nominal <= m::PI) {
        return Err(FeedError::BadNominal { nominal });
    }
    let c_nom = chip_ratio(nominal);
    let mut chip: Vec<Option<f64>> = vec![None; moves];
    for (i, s) in profile.samples.iter().enumerate() {
        let c = sample_chip_ratio(s).ok_or_else(|| FeedError::BadProfile {
            what: format!("has sample {i} with a direction or arc that is not finite"),
        })?;
        let slot = chip
            .get_mut(s.move_index)
            .ok_or_else(|| FeedError::BadProfile {
                what: format!(
                    "has sample {i} on move {} of a chain of {moves} moves",
                    s.move_index
                ),
            })?;
        *slot = Some(slot.map_or(c, |b| b.max(c)));
    }
    let mut out = Scales {
        scales: Vec::with_capacity(moves),
        chip: Vec::with_capacity(moves),
        ..Scales::default()
    };
    for (k, c) in chip.into_iter().enumerate() {
        let Some(c) = c else {
            // No samples: a move along the tool axis.
            out.scales.push(1.0);
            out.chip.push(0.0);
            continue;
        };
        let raw = if c > 0.0 { c_nom / c } else { f64::INFINITY };
        let scale = if raw < MIN_SCALE {
            out.at_min.add(k);
            MIN_SCALE
        } else if raw > MAX_SCALE {
            out.at_max.add(k);
            MAX_SCALE
        } else {
            raw
        };
        out.scales.push(scale);
        out.chip.push(c);
    }
    Ok(out)
}

/// The feed scales of `chain` (tool axis `axis`, a tool of `radius`) cutting `material`, which
/// each move removes from as it goes, at equal maximum chip load with the nominal engagement
/// `nominal` (radians); and the material after the chain.
pub fn modulate(
    chain: &Chain,
    axis: UnitVec3,
    material: &[Region],
    radius: f64,
    nominal: f64,
    sampling: Sampling,
) -> Result<(Scales, Vec<Region>), FeedError> {
    if !(nominal.is_finite() && nominal > 0.0 && nominal <= m::PI) {
        return Err(FeedError::BadNominal { nominal });
    }
    let moves = engagement::chain_moves(chain, axis)?;
    let (profile, after) = engagement::along_removing(material, &moves, radius, sampling)?;
    Ok((move_scales(&profile, moves.len(), nominal)?, after))
}

#[cfg(test)]
mod tests;
