//! The levels of a waterline with a stepover along the surface (M2m.9): closer where the
//! finished surface is shallow, so that the surface between two levels is at most the stepover
//! long.
//!
//! Source: elementary geometry of an inclined plane. On a facet of slope θ against the plane
//! (the angle of its normal from +Z), two contours `Δz` apart lie `Δz / sin θ` apart along the
//! surface, on its line of steepest descent; across facets of several slopes that distance is
//! the integral of `dz / sin θ(z)`, the arc length of the steepest path. With the stepover `s`
//! the surface between two levels is at most `s` long where `∫ dz / (s · sin θ) ≤ 1` over the
//! gap. Where facets of several slopes share a height, the shallowest sets it (its surface is
//! the longest), and the step down caps the spacing everywhere (with nothing finished at a
//! height, the levels lie as without a stepover). So the levels are spread evenly in the
//! measure `u(z) = ∫ dz / σ(z)`, `σ = min(step, s · sin θ)`, from `top` down to `bottom`: `n`
//! levels, `n = ⌈u(bottom)⌉`, each gap `u(bottom) / n ≤ 1`. Without finished facets this is
//! exactly the even spread `top − (top − bottom) · k / n` of the levels without a stepover.
//!
//! A horizontal facet spans no height and adds nothing (its floor is the flat levels' work); a
//! facet nearly horizontal spans a small height and demands about its length along the slope
//! over the stepover levels, so the count stays bounded by the surface's size.

use super::FLAT_SPAN;
use super::MAX_LEVELS;
use super::SAME_LEVEL;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::Vec3;
use std::collections::BTreeMap;

/// The heights of the levels from just below `top` down to `bottom` (the last), top-down, at
/// most `step` apart and, over each facet of `facets` (the finished surface), with at most
/// `stepover` of its surface between two levels (module note). `at` is the stepover's pointer
/// for the error of too many levels.
pub fn levels(
    facets: impl Iterator<Item = [Vec3; 3]>,
    top: f64,
    bottom: f64,
    step: f64,
    stepover: f64,
    at: &str,
) -> Result<Vec<f64>, StrategyError> {
    // Each facet's height span within top..bottom, with its spacing s · sin θ.
    let mut spans: Vec<(f64, f64, f64)> = Vec::new();
    for c in facets {
        let n = (c[1] - c[0]).cross(c[2] - c[0]);
        let len = n.length();
        let sin = (n.x * n.x + n.y * n.y).sqrt() / len;
        let low = c.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
        let high = c.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
        let (lo, hi) = (low.max(bottom), high.min(top));
        let sigma = stepover * sin;
        // No area, no height in range, or horizontal (within FLAT_SPAN, as the flat levels'
        // floors: a floor tilted by rounding would ask for its whole length over the stepover
        // in levels at one height): nothing to space.
        if !(len > 0.0 && sigma.is_finite() && sigma > 0.0 && high - low > FLAT_SPAN && hi > lo) {
            continue;
        }
        spans.push((hi, lo, sigma));
    }
    // The spacing on each stretch between the spans' ends, top-down: a sweep that adds a span's
    // spacing at its top and removes it at its bottom.
    let mut events: Vec<(f64, bool, f64)> = Vec::with_capacity(spans.len().saturating_mul(2));
    for &(hi, lo, sigma) in &spans {
        events.push((hi, true, sigma));
        events.push((lo, false, sigma));
    }
    events.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Spacings above 0 order as their bits do.
    let mut active: BTreeMap<u64, usize> = BTreeMap::new();
    // Stretches (upper, lower, spacing), top-down, covering top..bottom.
    let mut stretches: Vec<(f64, f64, f64)> = Vec::new();
    let mut z = top;
    let mut i = 0;
    loop {
        let next = events.get(i).map_or(bottom, |e| e.0).max(bottom);
        if next < z {
            let sigma = active
                .first_key_value()
                .map_or(step, |(k, _)| f64::from_bits(*k).min(step));
            stretches.push((z, next, sigma));
            z = next;
        }
        let Some(&(_, adds, sigma)) = events.get(i) else {
            break;
        };
        let key = sigma.to_bits();
        if adds {
            *active.entry(key).or_insert(0) += 1;
        } else if let Some(count) = active.get_mut(&key) {
            *count -= 1;
            if *count == 0 {
                active.remove(&key);
            }
        }
        i += 1;
    }
    let total: f64 = stretches.iter().map(|&(a, b, s)| (a - b) / s).sum();
    let n = (total - 1e-9).ceil().max(1.0);
    if !(n.is_finite() && n <= MAX_LEVELS as f64) {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            at,
            format!(
                "more than {MAX_LEVELS} levels: the stepover along the surface is too fine for \
                 the finished faces"
            ),
        ));
    }
    let n = n as usize;
    let mut out = Vec::with_capacity(n);
    // Walk the stretches once: `done` is u at the current stretch's top.
    let mut done = 0.0;
    let mut k = 1;
    for &(a, b, s) in &stretches {
        let width = (a - b) / s;
        while k < n {
            let u = total * (k as f64 / n as f64);
            if u > done + width {
                break;
            }
            out.push((a - (u - done) * s).max(b));
            k += 1;
        }
        done += width;
    }
    // Rounding can leave the last ones short of the walk's end: they lie on the bottom, as the
    // last level does.
    out.resize(n, bottom);
    if let Some(last) = out.last_mut() {
        *last = bottom;
    }
    // Levels closer than SAME_LEVEL are one (a nearly flat facet's many at one height); the
    // lower is kept, so the bottom stays the last.
    let mut merged: Vec<f64> = Vec::with_capacity(out.len());
    for z in out {
        match merged.last_mut() {
            Some(prev) if *prev - z <= SAME_LEVEL => *prev = z,
            _ => merged.push(z),
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A facet from height `lo` to `hi` rising along +X over `run` mm.
    fn ramp(lo: f64, hi: f64, run: f64) -> [Vec3; 3] {
        [v(0.0, 0.0, hi), v(run, 0.0, lo), v(run, 1.0, lo)]
    }

    #[test]
    fn without_facets_the_levels_are_spread_evenly() {
        let got = levels(std::iter::empty(), 10.0, 0.0, 3.0, 0.5, "/s").unwrap();
        let want = [7.5, 5.0, 2.5, 0.0];
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-12, "{got:?}");
        }
    }

    /// The ruler's slope (16°, from z 3 down to 1): levels s · sin 16° apart over it, the
    /// step down above it, the last on the bottom.
    #[test]
    fn a_shallow_slope_gets_its_levels_by_the_stepover() {
        let run = 2.0 / pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(16.0));
        let s = 0.5;
        let got = levels([ramp(1.0, 3.0, run)].into_iter(), 3.0, 1.0, 1.5, s, "/s").unwrap();
        // The slope's surface is 2 / sin 16° = 7.26 mm long: 15 levels of 0.484 mm.
        assert_eq!(got.len(), 15);
        assert_eq!(*got.last().unwrap(), 1.0);
        let mut prev = 3.0;
        for z in &got {
            let along = (prev - z) / pathcraft_geom::m::sin_cos_deg(16.0).0;
            assert!(along <= s + 1e-9 && along > 0.0, "{prev} → {z}: {along}");
            prev = *z;
        }
    }

    /// Below a shallow facet the step down rules again; the gap that straddles the facet's
    /// lower end has at most a stepover of its surface.
    #[test]
    fn the_spacing_follows_the_facets_heights() {
        let run = 1.0 / pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(10.0));
        let got = levels(
            [ramp(9.0, 10.0, run)].into_iter(),
            10.0,
            0.0,
            2.0,
            0.4,
            "/s",
        )
        .unwrap();
        let sin = pathcraft_geom::m::sin_cos_deg(10.0).0;
        let mut prev: f64 = 10.0;
        for z in &got {
            let over = (prev.min(10.0) - z.max(9.0)).max(0.0) / (0.4 * sin);
            let under = (prev.min(9.0) - z).max(0.0) / 2.0;
            assert!(over + under <= 1.0 + 1e-9, "{prev} → {z}");
            prev = *z;
        }
        // The facet's 5.76 mm of surface at 0.4 mm: 14 levels over it, the 15th below it.
        assert_eq!(got.iter().filter(|z| **z >= 9.0).count(), 14, "{got:?}");
        assert!(got.iter().filter(|z| **z < 8.0).count() <= 5, "{got:?}");
        assert_eq!(*got.last().unwrap(), 0.0);
    }

    /// The shallowest of facets sharing a height sets the spacing; horizontal and degenerate
    /// facets and those outside top..bottom add nothing.
    #[test]
    fn the_shallowest_facet_rules_and_flat_ones_are_left_out() {
        let steep = ramp(0.0, 4.0, 1.0);
        let shallow = ramp(0.0, 4.0, 8.0);
        let flat = [v(0.0, 0.0, 2.0), v(1.0, 0.0, 2.0), v(0.0, 1.0, 2.0)];
        let none = [v(0.0, 0.0, 1.0); 3];
        let above = ramp(5.0, 9.0, 1.0);
        let both = levels(
            [steep, shallow, flat, none, above].into_iter(),
            4.0,
            0.0,
            4.0,
            1.0,
            "/s",
        )
        .unwrap();
        let alone = levels([shallow].into_iter(), 4.0, 0.0, 4.0, 1.0, "/s").unwrap();
        assert_eq!(both, alone);
        // √(64 + 16) = 8.94 mm of surface: 9 levels.
        assert_eq!(alone.len(), 9);
    }

    #[test]
    fn too_many_levels_are_an_error() {
        let e = levels(
            [ramp(0.0, 1000.0, 1.0)].into_iter(),
            1000.0,
            0.0,
            1.0,
            1e-6,
            "/s",
        )
        .unwrap_err();
        assert_eq!(e.code, code::TOO_LARGE);
        assert_eq!(e.pointer, "/s");
    }
}
