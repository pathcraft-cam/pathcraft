//! The achievable surface of a thread (docs/oracle.md §2c item 5, M5.52): the part of a
//! thread's groove a thread mill's tooth can reach, so that the corners it cannot reach are not
//! called leftover.
//!
//! * **The plane.** In a thread's axial half-plane, with `s` the axial phase (period `P`) and
//!   `r` the distance from the axis, the groove is the air side of the wall `r = W(s)`: below it
//!   for an internal thread, above it for an external one. The wall's root may lie deeper than
//!   the target's, the basic one (D116 (c), [`ThreadSpec::wall_radius`]): the tooth fits the
//!   wall's groove, and what it reaches is then cut down to the target. With `σ = +1` inside and `−1`
//!   outside, `r̃ = σ·r` puts both the same way: the air is `r̃ < W̃(s) = σ·W(s)`.
//! * **The tooth.** The tooth's section about its centre plane is `τ(d)`, its radius at the
//!   axial distance `d` from that plane, for `|d| ≤ s_max` (the tooth's half-height). Placed with
//!   its axis at `r̃ = e` and its centre at `s = c`, it holds the points `r̃ ≤ e + τ(s − c)`
//!   (inside, the tool's axis is nearer the thread's axis than the wall; outside, farther, and
//!   `r̃ = −r` turns that the same way). The neck and shank do not cut, so only the tooth
//!   counts.
//! * **The opening.** The farthest the tooth fits at centre `c` is
//!   `e(c) = min_{|s − c| ≤ s_max} W̃(s) − τ(s − c)` (the erosion), and what it reaches is
//!   `R̃(s) = max_{|s − c| ≤ s_max} e(c) + τ(s − c)` (the dilation of the erosion: the
//!   morphological opening of the groove by the tooth). Everything at or below `R̃(s)` the tooth
//!   reaches (it can always stand back), nothing above it. `R̃ ≤ W̃`; they differ where the
//!   tooth's crest does not fill the root's corners, or the target. With several thread mills, `R̃` is the
//!   largest of theirs.
//! * **Leftover.** Stock in the groove above `R̃` is the achievable surface's, not leftover: its
//!   distance is 0. Below it the leftover is measured to the curve `r̃ = R̃(s)` in the
//!   half-plane, times `cos λ₁` as the axial distance is (never overstated), which is at most the
//!   axial distance to the target. The measure stays 1-Lipschitz along Z.
//! * **Sampling.** `e` and `R̃` are computed on a grid of `s` of step `P/N` over one period,
//!   `N` = [`SAMPLES`], the tooth at the same step. A sampled minimum overstates `e` and a
//!   sampled maximum understates `R̃`, each by at most the profiles' slope (`√3` on a 60° flank)
//!   times half a step: 0.0004·P for `N` = 2000, far below `tol.leftover`.
//!
//! Source: morphological opening as erosion then dilation by a structuring function
//! (J. Serra, "Image Analysis and Mathematical Morphology", 1982, ch. II; the umbra form for
//! functions, S. R. Sternberg, "Grayscale morphology", CVGIP 35, 1986); the ISO 68-1 basic
//! profile as [`ThreadSpec`] gives it.

use crate::thread::Piece;
use crate::thread::ThreadKind;
use crate::thread::ThreadSpec;

/// Samples of one period.
pub const SAMPLES: usize = 2000;

/// The reachable profile of one thread: `R̃` on the grid of one period.
#[derive(Debug, Clone, PartialEq)]
pub struct Achievable {
    sign: f64,
    pitch: f64,
    step: f64,
    reach: Vec<f64>,
    /// The least and largest `R̃` over each run of [`BLOCK`] samples and the one after it
    /// (the samples a segment of the run touches), for [`Achievable::leftover`]'s pruning.
    blocks: Vec<(f64, f64)>,
}

/// Samples per block of [`Achievable`]'s bounds; the blocks tile one period.
const BLOCK: usize = 16;
const _: () = assert!(SAMPLES.is_multiple_of(BLOCK));

/// The margin by which a block's bound must pass the best distance before it is skipped.
///
/// Why a skipped segment is never nearer than `best`. A segment `k` runs from
/// `(k·step, R̃(k·step))` to the next sample, `R̃` read by [`Achievable::reach_at`]. In exact
/// arithmetic each end's `R̃` lies between two neighbouring samples, and the segment's radii
/// between its ends: so within the block's range `[rlo, rhi]`, which covers its samples and
/// the one after. Its phases lie within `[k₀·step, (k₁+1)·step]`. The point's distance to it
/// is therefore at least `√(ds² + dr²)`, `ds` and `dr` its gaps to those ranges. In f64:
/// - the phase `x = (k·step mod P)/step` is off by a few ulp of `x ≤ SAMPLES`, under `1e-12`,
///   so an end can be read between samples `k − 1` and `k` instead of at `k`. That is off by
///   that fraction of one sample step in `R̃` (under `1e-12` mm), and the interpolation
///   `a + f(b − a)` adds a few ulp of the radius;
/// - `ds`, `dr`, the root and `seg_dist` each add a few ulp of values under 100 mm, about
///   `1e-14` mm.
///
/// All of these together stay far under `1e-9` mm. So a block skipped because
/// `√(ds² + dr²) − PRUNE_SLACK ≥ best` holds only segments whose computed distance is at least
/// `best`, and the minimum is unchanged, bit for bit
/// (`the_pruned_leftover_is_the_distance_over_every_segment`).
const PRUNE_SLACK: f64 = 1e-9;

/// The radius of a convex piece at height `h`: the largest `ρ` with `bot(ρ) ≤ h ≤ top(ρ)`, by
/// bisection (both chains are monotone), or `None` outside the piece's heights.
fn piece_radius(p: &Piece, h: f64) -> Option<f64> {
    let (lo, hi) = (p.bot_at(0.0), p.top_at(0.0));
    if !(lo..=hi).contains(&h) {
        return None;
    }
    let (mut a, mut b) = (0.0, p.radius());
    for _ in 0..60 {
        let mid = 0.5 * (a + b);
        if p.bot_at(mid) <= h && h <= p.top_at(mid) {
            a = mid;
        } else {
            b = mid;
        }
    }
    Some(a)
}

impl Achievable {
    /// The reachable profile of `t` for the teeth `teeth` (one piece per tool: a multi-form
    /// tool's teeth are alike and a pitch apart, so one of them reaches what all do), or `None`
    /// without a tooth.
    pub fn new(t: &ThreadSpec, teeth: &[&Piece]) -> Option<Achievable> {
        let sign = match t.kind {
            ThreadKind::Internal => 1.0,
            ThreadKind::External => -1.0,
        };
        let p = t.pitch;
        let n = SAMPLES;
        let step = p / n as f64;
        let wall: Vec<f64> = (0..n)
            .map(|i| sign * t.wall_radius(i as f64 * step))
            .collect();
        let at = |v: &[f64], i: i64| -> f64 {
            let len = v.len() as i64;
            v.get(i.rem_euclid(len.max(1)) as usize)
                .copied()
                .unwrap_or(f64::NAN)
        };
        let mut reach = vec![f64::NEG_INFINITY; n];
        let mut any = false;
        for tooth in teeth {
            let (lo, hi) = (tooth.bot_at(0.0), tooth.top_at(0.0));
            let (c, half) = (0.5 * (lo + hi), 0.5 * (hi - lo));
            if !(half.is_finite() && half > 0.0) {
                continue;
            }
            let k = (half / step).floor() as i64;
            if k > 4 * n as i64 {
                continue;
            }
            // τ at offsets −k..=k steps.
            let tau: Vec<f64> = (-k..=k)
                .map(|j| piece_radius(tooth, c + j as f64 * step).unwrap_or(f64::NEG_INFINITY))
                .collect();
            let tau_at = |j: i64| {
                tau.get((j + k) as usize)
                    .copied()
                    .unwrap_or(f64::NEG_INFINITY)
            };
            let fit: Vec<f64> = (0..n as i64)
                .map(|ci| {
                    (-k..=k)
                        .filter(|&j| tau_at(j).is_finite())
                        .map(|j| at(&wall, ci + j) - tau_at(j))
                        .fold(f64::INFINITY, f64::min)
                })
                .collect();
            for (si, r) in reach.iter_mut().enumerate() {
                let si = si as i64;
                let best = (-k..=k)
                    .filter(|&j| tau_at(j).is_finite())
                    .map(|j| at(&fit, si - j) + tau_at(j))
                    .fold(f64::NEG_INFINITY, f64::max);
                *r = r.max(best);
            }
            any = true;
        }
        if !any || reach.iter().any(|v| !v.is_finite()) {
            return None;
        }
        // Never above the target (the sampling cannot lift it past the wall, and a root the
        // tooth reaches deeper than basic is no leftover to measure from, D116 (c)).
        for (i, r) in reach.iter_mut().enumerate() {
            *r = r.min(sign * t.target_radius(i as f64 * step));
        }
        let blocks = (0..n.div_ceil(BLOCK))
            .map(|b| {
                (b * BLOCK..=((b + 1) * BLOCK).min(n))
                    .map(|i| reach.get(i % n).copied().unwrap_or(f64::NAN))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                        (lo.min(v), hi.max(v))
                    })
            })
            .collect();
        Some(Achievable {
            sign,
            pitch: p,
            step,
            reach,
            blocks,
        })
    }

    /// `R̃` at phase `s`, between the samples linearly.
    fn reach_at(&self, s: f64) -> f64 {
        let n = self.reach.len();
        let x = s.rem_euclid(self.pitch) / self.step;
        let i = (x.floor() as usize).min(n.saturating_sub(1));
        let f = x - i as f64;
        let a = self.reach.get(i).copied().unwrap_or(0.0);
        let b = self.reach.get((i + 1) % n.max(1)).copied().unwrap_or(a);
        a + f * (b - a)
    }

    /// The leftover distance of a point of the groove at radius `r` and phase `s` (module docs):
    /// 0 above `R̃`, else its distance to the curve `r̃ = R̃(s)` in the half-plane (not yet times
    /// `cos λ₁`).
    pub fn leftover(&self, r: f64, s: f64) -> f64 {
        let rt = self.sign * r;
        let gap = self.reach_at(s) - rt;
        if gap <= 0.0 {
            return 0.0;
        }
        // The nearest point of the curve lies within `gap` in s, and within half a period (the
        // curve repeats): search the segments there, `base + j` for `j` in `−span..=span`.
        // Blocks of segments are taken nearest first in s, and a block is skipped where its
        // samples' range and its distance in s put every point of it at least `best` away: the
        // minimum is the same as over every segment.
        let mut best = gap;
        let half = (self.reach.len() / 2) as i64 + 1;
        let span = ((gap / self.step).ceil() as i64 + 1).min(half);
        let base = (s / self.step).floor() as i64;
        let (lo, hi) = (base - span, base + span);
        let bl = BLOCK as i64;
        let nb = self.blocks.len() as i64;
        let home = base.div_euclid(bl);
        let seg = |k: i64, best: &mut f64| {
            let s0 = k as f64 * self.step;
            let s1 = s0 + self.step;
            let (a, b) = ((s0, self.reach_at(s0)), (s1, self.reach_at(s1)));
            *best = best.min(seg_dist((s, rt), a, b));
        };
        let mut d = 0_i64;
        loop {
            let mut any = false;
            for b in if d == 0 {
                vec![home]
            } else {
                vec![home - d, home + d]
            } {
                let (k0, k1) = ((b * bl).max(lo), (b * bl + bl - 1).min(hi));
                if k0 > k1 {
                    continue;
                }
                any = true;
                // The block's distance in s from the point, and its samples' range.
                let ds = if s < k0 as f64 * self.step {
                    k0 as f64 * self.step - s
                } else if s > (k1 + 1) as f64 * self.step {
                    s - (k1 + 1) as f64 * self.step
                } else {
                    0.0
                };
                let (rlo, rhi) = self
                    .blocks
                    .get(b.rem_euclid(nb.max(1)) as usize)
                    .copied()
                    .unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
                let dr = (rlo - rt).max(rt - rhi).max(0.0);
                if (ds * ds + dr * dr).sqrt() - PRUNE_SLACK >= best {
                    continue;
                }
                for k in k0..=k1 {
                    seg(k, &mut best);
                }
            }
            // The point lies in block `home`, so every block `d + 1` or more away lies at least
            // `d·BLOCK` steps from it in s.
            if !any || ((d * bl) as f64) * self.step - PRUNE_SLACK >= best {
                break;
            }
            d += 1;
        }
        best
    }
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let l2 = ex * ex + ey * ey;
    let t = if l2 > 0.0 {
        (((p.0 - a.0) * ex + (p.1 - a.1) * ey) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (p.0 - (a.0 + t * ex), p.1 - (a.1 + t * ey));
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests;
