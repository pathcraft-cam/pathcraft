//! Moves split where their chip load changes, so that each part gets a feed of its own.
//!
//! Source: S.-H. Bae, K. Ko, B. H. Kim, B. K. Choi, "Automatic feedrate adjustment for pocket
//! machining", Computer-Aided Design 35 (2003) 495–500, as `feed` implements it: a move's feed
//! comes from the largest chip of its engagement samples. The rule is theirs; cutting a move
//! where the feed it allows changes is no published algorithm, only the same rule applied to
//! shorter moves: a long move that meets more material over a short stretch (the start of a
//! pass after a link, the cutting half of a trochoid's circle) would otherwise run all of its
//! length at the feed of that stretch.
//!
//! A move is cut at one of its engagement samples, and the sample counts for both parts, so the
//! chip load of every part is that of `feed::move_scales` for the samples on it, its two ends
//! included. A part is at least [`MIN_PART`] tool radii long, and a new part starts only where
//! the feed scale the samples allow leaves a band of [`BAND`] around the part's own.

use super::path::Piece;
use crate::engagement::Profile;
use crate::engagement::Sample;
use crate::feed;
use pathcraft_geom::Segment;

/// The shortest part of a split move, in tool radii.
pub(super) const MIN_PART: f64 = 0.25;
/// A part's samples allow feed scales within this factor of each other.
pub(super) const BAND: f64 = 1.1;

/// The feed scale the chip load of sample `s` allows, within `feed`'s bounds; `None` for a
/// sample that is not finite.
fn allowed(s: &Sample, c_nom: f64) -> Option<f64> {
    let c = feed::sample_chip_ratio(s)?;
    let raw = if c > 0.0 { c_nom / c } else { f64::INFINITY };
    Some(raw.clamp(feed::MIN_SCALE, feed::MAX_SCALE))
}

/// `moves` with the engagement `profile`, cut where the chip load changes: the parts in order,
/// and the profile with every sample on its part (a sample at a cut on both). `nominal` is feed
/// modulation's nominal engagement, `radius` the tool's. A move without samples, or with a
/// sample that is not finite, stays whole.
pub(super) fn by_load(
    moves: &[Segment],
    profile: &Profile,
    nominal: f64,
    radius: f64,
) -> (Vec<Segment>, Profile) {
    let c_nom = feed::chip_ratio(nominal);
    let least = MIN_PART * radius;
    let mut parts = Vec::with_capacity(moves.len());
    let mut samples = Vec::with_capacity(profile.samples.len());
    let mut rest = profile.samples.as_slice();
    for (k, mv) in moves.iter().enumerate() {
        let n = rest.iter().take_while(|s| s.move_index == k).count();
        let (own, later) = rest.split_at(n.min(rest.len()));
        rest = later;
        let piece = Piece::new(*mv);
        let len = piece.map_or(0.0, |p| p.len);
        // The fractions the move is cut at.
        let mut cuts: Vec<(usize, f64)> = Vec::new();
        if let Some(first) = own.first().and_then(|s| allowed(s, c_nom)) {
            let (mut lo, mut hi, mut from) = (first, first, 0.0);
            let mut before: Option<(usize, f64, f64)> = None;
            for (i, s) in own.iter().enumerate() {
                let Some(a) = allowed(s, c_nom) else {
                    cuts.clear();
                    break;
                };
                let t = s.t.clamp(0.0, 1.0);
                if a.min(lo) * BAND < a.max(hi)
                    && let Some((j, tj, aj)) = before
                    && (tj - from) * len >= least
                    && (1.0 - tj) * len >= least
                {
                    cuts.push((j, tj));
                    from = tj;
                    lo = aj.min(a);
                    hi = aj.max(a);
                } else {
                    lo = lo.min(a);
                    hi = hi.max(a);
                }
                before = Some((i, t, a));
            }
        }
        let Some(piece) = piece.filter(|_| !cuts.is_empty()) else {
            let index = parts.len();
            parts.push(*mv);
            samples.extend(own.iter().cloned().map(|s| Sample {
                move_index: index,
                ..s
            }));
            continue;
        };
        let mut start = (0usize, 0.0);
        let ends = cuts
            .iter()
            .copied()
            .chain(std::iter::once((own.len().saturating_sub(1), 1.0)));
        for (j, t) in ends {
            let index = parts.len();
            parts.push(piece.sub(start.1, t));
            samples.extend(
                own.get(start.0..=j)
                    .unwrap_or_default()
                    .iter()
                    .cloned()
                    .map(|s| Sample {
                        move_index: index,
                        ..s
                    }),
            );
            start = (j, t);
        }
    }
    let max = profile.max;
    (
        parts,
        Profile {
            samples,
            max,
            max_at: None,
            skipped: Vec::new(),
        },
    )
}
