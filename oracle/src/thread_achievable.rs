//! The achievable surface of a thread (docs/oracle.md §2c item 5, M5.52): the part of a
//! thread's groove a thread mill's tooth can reach, so that the corners it cannot reach are not
//! called leftover.
//!
//! * **The plane.** In a thread's axial half-plane, with `s` the axial phase (period `P`) and
//!   `r` the distance from the axis, the groove is the air side of the wall `r = W(s)`: below it
//!   for an internal thread, above it for an external one. With `σ = +1` inside and `−1`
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
//!   tooth's crest does not fill the root's corners. With several thread mills, `R̃` is the
//!   largest of theirs.
//! * **Leftover.** Stock in the groove above `R̃` is the achievable surface's, not leftover: its
//!   distance is 0. Below it the leftover is measured to the curve `r̃ = R̃(s)` in the
//!   half-plane, times `cos λ₁` as the axial distance is (never overstated), which is at most the
//!   axial distance to the wall. The measure stays 1-Lipschitz along Z.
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
}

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
        // Never above the wall (the sampling cannot lift it there).
        for (r, w) in reach.iter_mut().zip(&wall) {
            *r = r.min(*w);
        }
        Some(Achievable {
            sign,
            pitch: p,
            step,
            reach,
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
        // curve repeats): search the segments there.
        let mut best = gap;
        let half = (self.reach.len() / 2) as i64 + 1;
        let span = ((gap / self.step).ceil() as i64 + 1).min(half);
        let base = (s / self.step).floor() as i64;
        for j in -span..=span {
            let s0 = (base + j) as f64 * self.step;
            let s1 = s0 + self.step;
            let (a, b) = ((s0, self.reach_at(s0)), (s1, self.reach_at(s1)));
            best = best.min(seg_dist((s, rt), a, b));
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
