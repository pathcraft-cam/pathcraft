//! The thread mill's sweep, one convex piece at a time (docs/oracle.md §2c, M5.42). For a
//! convex solid of revolution carried along a circular helix or a line with its axis parallel
//! to Z, it computes the exact interval of heights the solid removes from one vertical column
//! (a Z ray of the thread region's tri-dexel; `crate::ray_sweep` takes the X and Y rays). It
//! also gives the depth of a point in the meridian section of a tool built from such pieces,
//! the thread as data and the thread mill's pieces. The analytic tests in
//! `oracle/tests/thread_sweep.rs` and `oracle/tests/thread_data.rs` check it.
//!
//! * **A piece** is a convex solid of revolution about the tool axis. Its meridian half-section
//!   is given by two chains over `ρ ∈ [0, R]`, the distance from the axis:
//!   - `bot`, its lower surface above the tip, convex and nondecreasing;
//!   - `top`, its upper surface, concave and nonincreasing;
//!   - optionally a rounded crest, an arc that ends both chains at the piece's radius.
//!
//!   A thread mill is a union of such pieces: each tooth, the neck run down to the tip, and the
//!   shank.
//! * **The helix.** The tool axis moves on `c + e·(cos α, sin α)` with `α = α₀ + s·φ`. Here
//!   `s = ±1` and `φ ∈ [0, Φ]` is the angle travelled. The tip rises `k` per radian, so
//!   `z(φ) = z₀ + k·φ`; a plain arc has `k = 0`. Take a column at distance `d` from `c` in
//!   direction `β`, and write `ψ = α − β`. The column's distance from the tool axis is then
//!   `ρ(ψ) = √(A − B cos ψ)`, with `A = e² + d²` and `B = 2ed`.
//! * **Windows.** The piece reaches the column where `ρ ≤ R`.
//!   - Over a connected stretch of `φ`, the intervals `[z + bot(ρ), z + top(ρ)]` vary
//!     continuously, so their union is one interval: from the least lower end to the greatest
//!     upper end.
//!   - A helix of several turns has a window per turn, and each window removes one interval, as
//!     on the machine.
//! * **Exact extremes.** Between consecutive candidate angles, `ρ` stays inside one linear
//!   segment of each chain. So `f(φ) = z(φ) + a + b·ρ(φ)` is smooth there, and its extremes lie
//!   at the stretch's ends or where `f′ = k + s·b·ρ′ = 0`.
//!   - With `ρ′ = B sin ψ / (2ρ)`, squaring `2kρ = −s·b·B sin ψ` gives a quadratic in
//!     `cos ψ`: `b²B² cos²ψ − 4k²B cos ψ + 4k²A − b²B² = 0`. A spurious root from the squaring
//!     only adds a candidate.
//!   - The candidates are: the ends of the move; every angle where `ρ` equals a chain
//!     breakpoint or `R` (`cos ψ = (A − ρᵢ²)/B`); these stationary angles; and `ψ = 0, π`, where
//!     `ρ` is not smooth (`ρ = 0`) or turns.
//!   - On straight segments there are no chords and no search, so the extremes are exact up
//!     to floating-point rounding.
//! * **A rounded crest** ([`Crest`]) is an arc whose slope turns vertical at the tip, so no
//!   stationary formula or Lipschitz constant in `ρ` serves. On a stretch between candidates
//!   both `z` and the arc's height are monotone in `φ`. The search in `monotone_min` bounds a
//!   sub-interval by its ends and bisects. It certifies the extreme to [`ARC_EPS`] and returns
//!   it on the safe side: the lower end no higher than the truth, the upper end no lower.
//! * **Depth.** The tool is a solid of revolution, so a point's distance to its boundary is the
//!   2-D distance, in the meridian plane through the point, to the boundary of the tool's full
//!   section (symmetric about the axis).
//!   - [`piece_depth`] is that distance for one convex piece: the smallest distance to its edge
//!     lines.
//!   - [`section_depth`] is the distance for any simple polygon, the tool's whole section
//!     included. The largest piece depth can understate it near an inside corner;
//!     docs/oracle.md §2c gives the rule.
//!
//! Source: the circular helix and the distance between two points on a circle (elementary
//! geometry); the lower and upper envelopes of a convex polygon (M. de Berg et al.,
//! "Computational Geometry", 3rd ed., 2008, §1.1); the extreme of a smooth function on an
//! interval lies at its ends or stationary points (calculus); the union of a continuous family
//! of intervals over a connected parameter set is an interval; point-in-polygon by the crossing
//! number (J. O'Rourke, "Computational Geometry in C", 2nd ed., 1998, §7.4); branch and bound
//! with interval bounds from monotonicity (R. E. Moore, "Interval Analysis", 1966, ch. 6).

use pathcraft_geom::m;
use std::f64::consts::PI;
use std::f64::consts::TAU;

/// One convex piece in its meridian half-section: `bot` and `top` as `(ρ, h)` points with `ρ`
/// rising from 0 to the piece's radius `R`, both ending at `R`. `bot` is convex and
/// nondecreasing, `top` concave and nonincreasing, and `bot ≤ top` everywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub bot: Vec<(f64, f64)>,
    pub top: Vec<(f64, f64)>,
    /// A rounded crest: the last segment of both chains is then the arc of this circle instead
    /// of a line.
    pub crest: Option<Crest>,
}

/// A rounded crest: the circle of radius `r` about `(rho_c, h_c)`, from `rho0` out to its
/// outermost point `rho_c + r`, the piece's radius. `bot` follows its lower half there,
/// `top` its upper half. `rho_c ≤ rho0`, so both halves are monotone in `ρ`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crest {
    pub rho_c: f64,
    pub h_c: f64,
    pub r: f64,
    pub rho0: f64,
}

/// The certified accuracy of the search on a crest arc (mm), as the golden section's
/// elsewhere (oracle.md §2 step 3).
pub const ARC_EPS: f64 = 1.0e-7;

/// Bisections per stretch before the search stops with the bound it has (still certified).
const ARC_MAX_STEPS: usize = 100_000;

/// A circular helix of the tool axis, parallel to Z (module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Helix {
    /// Centre of the helix in XY.
    pub cx: f64,
    pub cy: f64,
    /// Radius of the helix (the tool axis's distance from the centre), at least 0.
    pub e: f64,
    /// Angle of the tool axis at the start (radians).
    pub alpha0: f64,
    /// Signed angle travelled (radians): positive counter-clockwise.
    pub sweep: f64,
    /// Tip height at the start.
    pub z0: f64,
    /// Tip rise per radian travelled (`p / 2π` for a lead `p` per turn; 0 for a plain arc).
    pub k: f64,
}

/// Turns beyond this are refused: the candidate list grows with the turns.
pub const MAX_TURNS: f64 = 1.0e5;

/// How far (mm) a thread's `crest_d` may lie outside `[D₁, D]` and still be read as that end:
/// the reference and the oracle compute `D₁` each in their own words, so they may differ by
/// rounding.
pub const CREST_SLACK: f64 = 1.0e-9;

fn slopes(chain: &[(f64, f64)]) -> Vec<f64> {
    chain
        .windows(2)
        .filter_map(|w| match w {
            [a, b] if b.0 > a.0 => Some((b.1 - a.1) / (b.0 - a.0)),
            _ => None,
        })
        .collect()
}

impl Piece {
    /// The piece's radius `R`, the last `ρ` of its chains.
    pub fn radius(&self) -> f64 {
        let b = self.bot.last().map_or(0.0, |p| p.0);
        let t = self.top.last().map_or(0.0, |p| p.0);
        b.min(t)
    }

    /// Checks the chains:
    /// - each has at least two finite points;
    /// - `ρ` rises from 0 to the same `R > 0` in both;
    /// - `bot` is nondecreasing and convex, `top` nonincreasing and concave;
    /// - `bot ≤ top` at every breakpoint.
    pub fn check(&self) -> Result<(), String> {
        for (name, chain) in [("bot", &self.bot), ("top", &self.top)] {
            if chain.len() < 2 {
                return Err(format!("{name} needs at least two points"));
            }
            if chain.iter().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
                return Err(format!("{name} has a non-finite point"));
            }
            if chain.first().map(|p| p.0) != Some(0.0) {
                return Err(format!("{name} must start at ρ = 0"));
            }
            if chain.windows(2).any(|w| matches!(w, [a, b] if b.0 <= a.0)) {
                return Err(format!("{name} must rise in ρ"));
            }
        }
        let r = self.radius();
        if r.is_nan()
            || r <= 0.0
            || self.bot.last().map(|p| p.0) != Some(r)
            || self.top.last().map(|p| p.0) != Some(r)
        {
            return Err("bot and top must end at the same radius above 0".to_string());
        }
        let sb = slopes(&self.bot);
        if sb.iter().any(|&s| s < 0.0) || sb.windows(2).any(|w| matches!(w, [a, b] if b < a)) {
            return Err("bot must be nondecreasing and convex".to_string());
        }
        let st = slopes(&self.top);
        if st.iter().any(|&s| s > 0.0) || st.windows(2).any(|w| matches!(w, [a, b] if b > a)) {
            return Err("top must be nonincreasing and concave".to_string());
        }
        for &(rho, _) in self.bot.iter().chain(self.top.iter()) {
            if self.bot_at(rho) > self.top_at(rho) {
                return Err(format!("bot above top at ρ = {rho}"));
            }
        }
        if let Some(c) = self.crest {
            let fin = [c.rho_c, c.h_c, c.r, c.rho0];
            if fin.iter().any(|v| !v.is_finite()) || c.r <= 0.0 || c.rho_c > c.rho0 {
                return Err("a crest needs a finite radius above 0 and rho_c ≤ rho0".to_string());
            }
            if (c.rho_c + c.r - r).abs() > 1e-9 {
                return Err("the crest's outermost point must be the piece's radius".to_string());
            }
            let has = |chain: &[(f64, f64)], h: f64| {
                chain
                    .iter()
                    .any(|p| (p.0 - c.rho0).abs() <= 1e-9 && (p.1 - h).abs() <= 1e-9)
            };
            let dh = (c.r * c.r - (c.rho0 - c.rho_c) * (c.rho0 - c.rho_c))
                .max(0.0)
                .sqrt();
            if !has(&self.bot, c.h_c - dh) || !has(&self.top, c.h_c + dh) {
                return Err("the crest arc must start at a breakpoint of each chain".to_string());
            }
        }
        Ok(())
    }

    /// The crest arc's half height at `rho` (on the arc's stretch), if `rho` lies there.
    fn arc_dh(&self, rho: f64) -> Option<(f64, f64)> {
        let c = self.crest?;
        if rho <= c.rho0 {
            return None;
        }
        let x = rho - c.rho_c;
        Some((c.h_c, (c.r * c.r - x * x).max(0.0).sqrt()))
    }

    /// The lower surface's height above the tip at `rho`.
    pub fn bot_at(&self, rho: f64) -> f64 {
        match self.arc_dh(rho) {
            Some((hc, dh)) => hc - dh,
            None => eval(&self.bot, rho),
        }
    }

    /// The upper surface's height above the tip at `rho`.
    pub fn top_at(&self, rho: f64) -> f64 {
        match self.arc_dh(rho) {
            Some((hc, dh)) => hc + dh,
            None => eval(&self.top, rho),
        }
    }
}

/// A certified lower bound of `min f` over `[a, b]`, where `f = z + g` with `z` linear (slope
/// `k`) and `g` monotone on `[a, b]`. On a sub-interval `[u, v]`, `f ≥ min(z(u), z(v)) +
/// min(g(u), g(v))`, and that bound is off by at most `|k|·(v − u)`: when `z` and `g` run the
/// same way the minimum sits at an end, and otherwise the end where `g` is least is at most
/// the rise of `z` away. Bisecting the intervals that could still hold a smaller value gives the
/// minimum within `ARC_EPS`, however steep `g` gets (a crest arc is vertical at its tip). The
/// value returned is at most the true minimum.
fn monotone_min(f: &dyn Fn(f64) -> f64, z: &dyn Fn(f64) -> f64, a: f64, b: f64) -> f64 {
    let lb = |u: f64, fu: f64, v: f64, fv: f64| {
        let (zu, zv) = (z(u), z(v));
        zu.min(zv) + (fu - zu).min(fv - zv)
    };
    let (fa, fb) = (f(a), f(b));
    let mut best = fa.min(fb);
    let mut stack = vec![(a, fa, b, fb)];
    let mut steps = 0;
    let mut floor = f64::INFINITY;
    while let Some((u, fu, v, fv)) = stack.pop() {
        let bound = lb(u, fu, v, fv);
        if bound >= best - ARC_EPS {
            continue;
        }
        steps += 1;
        if steps > ARC_MAX_STEPS {
            floor = floor.min(bound);
            continue;
        }
        let m = 0.5 * (u + v);
        let fm = f(m);
        best = best.min(fm);
        stack.push((u, fu, m, fm));
        stack.push((m, fm, v, fv));
    }
    (best - ARC_EPS).min(floor)
}

/// The chain's height at `rho`, linear between breakpoints and clamped to its ends.
pub fn eval(chain: &[(f64, f64)], rho: f64) -> f64 {
    let mut prev: Option<(f64, f64)> = None;
    for &(r, h) in chain {
        if rho <= r {
            return match prev {
                Some((r0, h0)) if r > r0 => h0 + (h - h0) * (rho - r0) / (r - r0),
                _ => h,
            };
        }
        prev = Some((r, h));
    }
    prev.map_or(0.0, |p| p.1)
}

/// Pushes the angles `φ ∈ [0, Φ]` at which `ψ = (α₀ − β) + s·φ` equals `psi` modulo 2π.
fn angles_for(psi: f64, a0b: f64, s: f64, phi_end: f64, out: &mut Vec<f64>) {
    let base = psi - a0b;
    let (lo, hi) = if s > 0.0 {
        (0.0, phi_end)
    } else {
        (-phi_end, 0.0)
    };
    let n1 = ((hi - base) / TAU).floor();
    let mut n = ((lo - base) / TAU).ceil();
    while n <= n1 {
        out.push((s * (base + TAU * n)).clamp(0.0, phi_end));
        n += 1.0;
    }
}

/// Appends `iv` to `out`, merging it into the last interval when they overlap.
fn push_merged(out: &mut Vec<(f64, f64)>, iv: (f64, f64)) {
    match out.last_mut() {
        Some(last) if iv.0 <= last.1 && last.0 <= iv.1 => {
            last.0 = last.0.min(iv.0);
            last.1 = last.1.max(iv.1);
        }
        _ => out.push(iv),
    }
}

/// The intervals of Z that `piece`, carried along `h`, removes from the column at `(qx, qy)`.
/// There is one per window, sorted, with overlapping ones merged. The result is empty when the
/// piece never reaches the column. Errors on non-finite input or a helix of too many turns.
pub fn helix_intervals(
    piece: &Piece,
    h: &Helix,
    qx: f64,
    qy: f64,
) -> Result<Vec<(f64, f64)>, String> {
    let fin = [h.cx, h.cy, h.e, h.alpha0, h.sweep, h.z0, h.k, qx, qy];
    if fin.iter().any(|v| !v.is_finite()) || h.e < 0.0 {
        return Err("helix and column must be finite, the radius at least 0".to_string());
    }
    let phi_end = h.sweep.abs();
    if phi_end / TAU > MAX_TURNS {
        return Err(format!("a helix of more than {MAX_TURNS} turns"));
    }
    let s = if h.sweep < 0.0 { -1.0 } else { 1.0 };
    let (dx, dy) = (qx - h.cx, qy - h.cy);
    let d = (dx * dx + dy * dy).sqrt();
    let a0b = h.alpha0 - m::atan2(dy, dx);
    let a = h.e * h.e + d * d;
    let b = 2.0 * h.e * d;
    let big_r = piece.radius();
    let rho_at = |phi: f64| (a - b * m::cos(a0b + s * phi)).max(0.0).sqrt();

    let mut cand = vec![0.0, phi_end];
    if b > 0.0 {
        let mut cos_targets: Vec<f64> = piece
            .bot
            .iter()
            .chain(piece.top.iter())
            .map(|&(r, _)| (a - r * r) / b)
            .collect();
        let line_part = |chain: &[(f64, f64)]| -> Vec<(f64, f64)> {
            match piece.crest {
                Some(c) => chain.iter().copied().filter(|p| p.0 <= c.rho0).collect(),
                None => chain.to_vec(),
            }
        };
        let (bl, tl) = (line_part(&piece.bot), line_part(&piece.top));
        for sl in slopes(&bl).into_iter().chain(slopes(&tl)) {
            // b²B² c² − 4k²B c + 4k²A − b²B² = 0.
            let qa = sl * sl * b * b;
            let qb = -4.0 * h.k * h.k * b;
            let qc = 4.0 * h.k * h.k * a - sl * sl * b * b;
            if qa > 0.0 {
                let disc = qb * qb - 4.0 * qa * qc;
                if disc >= 0.0 {
                    let sq = disc.sqrt();
                    cos_targets.push((-qb + sq) / (2.0 * qa));
                    cos_targets.push((-qb - sq) / (2.0 * qa));
                }
            } else if qb != 0.0 {
                cos_targets.push(-qc / qb);
            }
        }
        let mut psis = vec![0.0, PI];
        for c in cos_targets {
            if (-1.0..=1.0).contains(&c) {
                let psi = m::acos(c);
                psis.push(psi);
                psis.push(-psi);
            }
        }
        for psi in psis {
            angles_for(psi, a0b, s, phi_end, &mut cand);
        }
    }
    cand.sort_by(f64::total_cmp);
    cand.dedup();

    let z_at = |phi: f64| h.z0 + h.k * phi;
    let lo_at = |phi: f64| z_at(phi) + piece.bot_at(rho_at(phi).min(big_r));
    let hi_at = |phi: f64| z_at(phi) + piece.top_at(rho_at(phi).min(big_r));
    let neg_hi = |phi: f64| -hi_at(phi);
    let neg_z = |phi: f64| -z_at(phi);
    let on_arc = |p: f64, q: f64| {
        piece
            .crest
            .is_some_and(|c| rho_at(p).max(rho_at(q)).min(big_r) > c.rho0)
    };
    // The cut of one stretch between candidates: its ends, or on a crest arc the certified
    // search (ρ and so both surfaces are monotone on a stretch).
    let stretch = |p: f64, q: f64| -> (f64, f64) {
        if on_arc(p, q) {
            (
                monotone_min(&lo_at, &z_at, p, q),
                -monotone_min(&neg_hi, &neg_z, p, q),
            )
        } else {
            (lo_at(p).min(lo_at(q)), hi_at(p).max(hi_at(q)))
        }
    };
    let inside = |phi: f64| rho_at(phi) <= big_r;

    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut cur: Option<(f64, f64)> = None;
    let mut prev: Option<f64> = None;
    for &phi in &cand {
        if let Some(p) = prev {
            if inside(0.5 * (p + phi)) {
                let iv = stretch(p, phi);
                cur = Some(match cur {
                    Some(c) => (c.0.min(iv.0), c.1.max(iv.1)),
                    None => iv,
                });
            } else if let Some(c) = cur.take() {
                out.push(c);
            }
        }
        // A window that only touches the column at a candidate.
        if cur.is_none() && inside(phi) {
            out.push((lo_at(phi), hi_at(phi)));
        }
        prev = Some(phi);
    }
    if let Some(c) = cur {
        out.push(c);
    }
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for iv in out {
        push_merged(&mut merged, iv);
    }
    Ok(merged)
}

/// The intervals of Z that `piece`, carried along the line from `a` to `b` (tip positions,
/// tool axis +Z), removes from the column at `(qx, qy)`: one interval, or none when the piece
/// never reaches the column.
///
/// With `t ∈ [0, 1]`, `ρ(t)² = A t² + B t + C` is the column's squared distance from the tool
/// axis and `z(t)` is linear. The candidates are:
/// - the move's ends and the closest approach;
/// - where `ρ` equals a chain breakpoint or the piece's radius (roots of a quadratic);
/// - on a straight segment of slope `b`, the stationary points of `z(t) + b·ρ(t)`. With
///   `ρ′ = (A t + B/2)/ρ`, they solve `ż² ρ² = b² (A t + B/2)²`, again a quadratic.
///
/// Between candidates the surfaces are smooth, so the extremes lie at candidates. On a crest arc
/// the monotone search applies, since `ρ` is monotone between the closest approach and either
/// end.
pub fn line_intervals(
    piece: &Piece,
    a: [f64; 3],
    b: [f64; 3],
    qx: f64,
    qy: f64,
) -> Result<Vec<(f64, f64)>, String> {
    if a.iter()
        .chain(b.iter())
        .chain([qx, qy].iter())
        .any(|v| !v.is_finite())
    {
        return Err("a line move and its column must be finite".to_string());
    }
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let (wx, wy) = (a[0] - qx, a[1] - qy);
    let qa = ux * ux + uy * uy;
    let qb = 2.0 * (ux * wx + uy * wy);
    let qc = wx * wx + wy * wy;
    let dz = b[2] - a[2];
    let rho_at = |t: f64| (qa * t * t + qb * t + qc).max(0.0).sqrt();
    let z_at = |t: f64| a[2] + dz * t;
    let big_r = piece.radius();
    let mut cand = vec![0.0, 1.0];
    let push_roots = |c2: f64, c1: f64, c0: f64, out: &mut Vec<f64>| {
        if c2.abs() > 0.0 {
            let disc = c1 * c1 - 4.0 * c2 * c0;
            if disc >= 0.0 {
                let sq = disc.sqrt();
                out.push((-c1 + sq) / (2.0 * c2));
                out.push((-c1 - sq) / (2.0 * c2));
            }
        } else if c1.abs() > 0.0 {
            out.push(-c0 / c1);
        }
    };
    if qa > 0.0 {
        cand.push(-qb / (2.0 * qa));
        for &(r, _) in piece.bot.iter().chain(piece.top.iter()) {
            push_roots(qa, qb, qc - r * r, &mut cand);
        }
        if let Some(c) = piece.crest {
            push_roots(qa, qb, qc - c.rho0 * c.rho0, &mut cand);
        }
        let line_part = |chain: &[(f64, f64)]| -> Vec<(f64, f64)> {
            match piece.crest {
                Some(c) => chain.iter().copied().filter(|p| p.0 <= c.rho0).collect(),
                None => chain.to_vec(),
            }
        };
        for sl in slopes(&line_part(&piece.bot))
            .into_iter()
            .chain(slopes(&line_part(&piece.top)))
        {
            // ż²(A t² + B t + C) = b²(A t + B/2)².
            let (d2, b2) = (dz * dz, sl * sl);
            push_roots(
                d2 * qa - b2 * qa * qa,
                d2 * qb - b2 * qa * qb,
                d2 * qc - b2 * 0.25 * qb * qb,
                &mut cand,
            );
        }
    }
    cand.retain(|t| t.is_finite());
    for t in &mut cand {
        *t = t.clamp(0.0, 1.0);
    }
    cand.sort_by(f64::total_cmp);
    cand.dedup();
    let lo_at = |t: f64| z_at(t) + piece.bot_at(rho_at(t).min(big_r));
    let hi_at = |t: f64| z_at(t) + piece.top_at(rho_at(t).min(big_r));
    let neg_hi = |t: f64| -hi_at(t);
    let neg_z = |t: f64| -z_at(t);
    let inside = |t: f64| rho_at(t) <= big_r;
    let on_arc = |p: f64, q: f64| {
        piece
            .crest
            .is_some_and(|c| rho_at(p).max(rho_at(q)).min(big_r) > c.rho0)
    };
    let mut cur: Option<(f64, f64)> = None;
    let mut prev: Option<f64> = None;
    for &t in &cand {
        if let Some(p) = prev
            && inside(0.5 * (p + t))
        {
            let iv = if on_arc(p, t) {
                (
                    monotone_min(&lo_at, &z_at, p, t),
                    -monotone_min(&neg_hi, &neg_z, p, t),
                )
            } else {
                (lo_at(p).min(lo_at(t)), hi_at(p).max(hi_at(t)))
            };
            cur = Some(match cur {
                Some(c) => (c.0.min(iv.0), c.1.max(iv.1)),
                None => iv,
            });
        }
        if cur.is_none() && inside(t) {
            cur = Some((lo_at(t), hi_at(t)));
        }
        prev = Some(t);
    }
    Ok(cur.into_iter().collect())
}

impl Piece {
    /// The piece grown radially by `d ≥ 0`: at every height its radius is `d` larger (the
    /// chains shifted out by `d`, flat inside `d`). It holds every placement of the piece
    /// within `d` of its axis, which is how a spiral's radius drift is swept on the safe side.
    pub fn grown_radial(&self, d: f64) -> Piece {
        let shift = |chain: &[(f64, f64)]| -> Vec<(f64, f64)> {
            let mut out = Vec::with_capacity(chain.len() + 1);
            if let Some(&(_, h0)) = chain.first() {
                out.push((0.0, h0));
            }
            for &(r, h) in chain {
                if r + d > 0.0 {
                    out.push((r + d, h));
                }
            }
            out.dedup();
            out
        };
        Piece {
            bot: shift(&self.bot),
            top: shift(&self.top),
            crest: self.crest.map(|c| Crest {
                rho_c: c.rho_c + d,
                rho0: c.rho0 + d,
                ..c
            }),
        }
    }
}

/// The full meridian section of a piece (both sides of the axis) as a convex polygon,
/// counter-clockwise: `(r, h)` with `r` signed.
pub fn piece_polygon(piece: &Piece) -> Vec<(f64, f64)> {
    let mut poly: Vec<(f64, f64)> = Vec::new();
    for &(r, z) in piece.bot.iter().rev() {
        poly.push((-r, z));
    }
    for &(r, z) in piece.bot.iter().skip(1) {
        poly.push((r, z));
    }
    for &(r, z) in piece.top.iter().rev() {
        poly.push((r, z));
    }
    for &(r, z) in piece.top.iter().skip(1) {
        poly.push((-r, z));
    }
    poly.dedup();
    if poly.len() > 1 && poly.first() == poly.last() {
        poly.pop();
    }
    poly
}

/// The polygon's edges as pairs of consecutive vertices, the last closing to the first.
fn edges(poly: &[(f64, f64)]) -> impl Iterator<Item = ((f64, f64), (f64, f64))> + '_ {
    poly.iter()
        .copied()
        .zip(poly.iter().copied().cycle().skip(1))
}

/// How deep `(r, z)` lies inside the piece: its smallest distance to the lines of the
/// section's edges, 0 outside. A crest arc is taken as its chord here, which lies inside the
/// arc, so the depth is never overstated.
pub fn piece_depth(piece: &Piece, r: f64, z: f64) -> f64 {
    let poly = piece_polygon(piece);
    let mut best = f64::INFINITY;
    for ((x0, y0), (x1, y1)) in edges(&poly) {
        let (ex, ey) = (x1 - x0, y1 - y0);
        let len = (ex * ex + ey * ey).sqrt();
        if len > 0.0 {
            // Counter-clockwise: the inside is on the left, the inward normal (−ey, ex)/len.
            best = best.min(((r - x0) * -ey + (z - y0) * ex) / len);
        }
    }
    if best.is_finite() { best.max(0.0) } else { 0.0 }
}

/// Distance from `(px, py)` to the segment from `a` to `b`.
fn seg_dist(px: f64, py: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let l2 = ex * ex + ey * ey;
    let t = if l2 > 0.0 {
        (((px - a.0) * ex + (py - a.1) * ey) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    {
        let (fx, fy) = (px - (a.0 + t * ex), py - (a.1 + t * ey));
        (fx * fx + fy * fy).sqrt()
    }
}

/// Whether `(px, py)` lies inside the simple polygon `poly` (crossing number).
pub fn inside_polygon(poly: &[(f64, f64)], px: f64, py: f64) -> bool {
    let mut odd = false;
    for ((x0, y0), (x1, y1)) in edges(poly) {
        if (y0 > py) != (y1 > py) && px < x0 + (py - y0) * (x1 - x0) / (y1 - y0) {
            odd = !odd;
        }
    }
    odd
}

/// How deep `(r, z)` lies inside the simple polygon `poly` (any section, convex or not): its
/// distance to the polygon's boundary, 0 outside.
pub fn section_depth(poly: &[(f64, f64)], r: f64, z: f64) -> f64 {
    if !inside_polygon(poly, r, z) {
        return 0.0;
    }
    edges(poly)
        .map(|(a, b)| seg_dist(r, z, a, b))
        .fold(f64::INFINITY, f64::min)
}

// ---------------------------------------------------------------------------------------------
// The thread as data (oracle.md §2c item 4, D89) and its ISO 68-1 basic profile.

/// The hand of a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hand {
    /// Advances along the axis while turning counter-clockwise seen from the axis's tip.
    Right,
    Left,
}

/// Which side of the thread's wall the material lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadKind {
    /// A tapped hole: the material lies outside the wall (the wall's radius and beyond).
    Internal,
    /// A stud or bolt: the material lies inside the wall.
    External,
}

/// One thread of the part, as the reference supplies it (oracle.md §2c item 4). The profile is
/// the ISO 68-1 basic profile from the major diameter and the pitch, never a table, cut off at
/// the crest diameter `crest_d` (D116): an external thread's crest at most `D`, an internal
/// one's at least `D₁`. Two walls follow from it, both on the basic profile's flanks:
///
/// * **the target** ([`Self::target_radius`]), with the basic profile's roots: what a program
///   must cut, the leftover measure's surface;
/// * **the wall** ([`Self::wall_radius`]), with its roots at `root_d` (D116 (c)), the flanks run
///   on past the basic root: the part's surface for the gouge rule, so a root cut deeper than
///   basic, down to `root_d`, is no gouge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadSpec {
    /// A point on the thread's axis, in the workpiece frame.
    pub axis_point: [f64; 3],
    /// The axis's direction. v1 supports +Z only; any other is `unsupported_axis_mode`.
    pub axis_dir: [f64; 3],
    /// Major (nominal) diameter `D` (mm).
    pub major_d: f64,
    /// Pitch `P` (mm).
    pub pitch: f64,
    /// The crest's diameter (mm), where the reference ends it (D116): the drawn diameter, but
    /// at most `D` for an external thread and at least `D₁` for an internal one. It must lie in
    /// `[D₁, D]` (each end widened by [`CREST_SLACK`]); `D` and `D₁` give the basic profile.
    pub crest_d: f64,
    /// The deepest root's diameter (mm), the limit the reference states (D116 (c)): at least
    /// `D` for an internal thread, at most `D₁` for an external one; `D` or `D₁` keeps the basic
    /// root. It must lie between the basic root and the fundamental triangle's tip, where the
    /// flanks meet (`D + H/4` inside, `D₁ − H/2` outside), each end widened by
    /// [`CREST_SLACK`].
    pub root_d: f64,
    pub hand: Hand,
    pub kind: ThreadKind,
    /// The thread runs from `z_lo` to `z_hi` along the axis (mm, workpiece frame).
    pub z_lo: f64,
    pub z_hi: f64,
    /// The height at which, on the half-plane `θ = 0` (+X from the axis), the middle of the
    /// minor-diameter flat lies. It fixes the thread's phase.
    pub phase_z: f64,
}

/// Why a thread cannot be judged.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadError {
    /// Malformed data: `invalid_input`.
    Invalid(String),
    /// An axis other than +Z: `unsupported_axis_mode` (AGENTS.md rule 7).
    Axis(String),
}

/// The root diameter of the basic profile: `D` for an internal thread, `D₁` for an external
/// one (no root deeper than basic).
pub fn basic_root_d(major_d: f64, pitch: f64, kind: ThreadKind) -> f64 {
    match kind {
        ThreadKind::Internal => major_d,
        ThreadKind::External => major_d - 1.25 * (0.75f64.sqrt() * pitch),
    }
}

/// The crest diameter of the basic profile, uncut: `D` for an external thread, `D₁ = D − 2 ·
/// 5/8 · H` for an internal one (as [`ThreadSpec::minor_d`] computes it).
pub fn basic_crest_d(major_d: f64, pitch: f64, kind: ThreadKind) -> f64 {
    match kind {
        ThreadKind::Internal => major_d - 1.25 * (0.75f64.sqrt() * pitch),
        ThreadKind::External => major_d,
    }
}

impl ThreadSpec {
    /// Checks the data: finite numbers, a positive diameter and pitch, a pitch below the
    /// diameter, a non-empty Z range, and an axis along +Z.
    pub fn check(&self) -> Result<(), ThreadError> {
        let nums = [
            self.axis_point[0],
            self.axis_point[1],
            self.axis_point[2],
            self.axis_dir[0],
            self.axis_dir[1],
            self.axis_dir[2],
            self.major_d,
            self.pitch,
            self.crest_d,
            self.root_d,
            self.z_lo,
            self.z_hi,
            self.phase_z,
        ];
        if nums.iter().any(|v| !v.is_finite()) {
            return Err(ThreadError::Invalid(
                "a thread's numbers must be finite".into(),
            ));
        }
        if self.major_d <= 0.0 || self.pitch <= 0.0 || self.pitch >= self.major_d {
            return Err(ThreadError::Invalid(format!(
                "a thread needs 0 < pitch < major diameter, has pitch {} and diameter {}",
                self.pitch, self.major_d
            )));
        }
        let (d1, d) = (self.minor_d(), self.major_d);
        if self.crest_d < d1 - CREST_SLACK || self.crest_d > d + CREST_SLACK {
            return Err(ThreadError::Invalid(format!(
                "a thread's crest diameter {} lies outside its basic profile, {d1} to {d}",
                self.crest_d
            )));
        }
        let (lo, hi) = match self.kind {
            ThreadKind::Internal => (d, d + 0.25 * self.h_fund()),
            ThreadKind::External => (d1 - 0.5 * self.h_fund(), d1),
        };
        if self.root_d < lo - CREST_SLACK || self.root_d > hi + CREST_SLACK {
            return Err(ThreadError::Invalid(format!(
                "a thread's root diameter {} lies outside {lo} to {hi}, from its basic root to \
                 where its flanks meet",
                self.root_d
            )));
        }
        if self.z_hi <= self.z_lo {
            return Err(ThreadError::Invalid(format!(
                "a thread's Z range must not be empty: {} to {}",
                self.z_lo, self.z_hi
            )));
        }
        // Bounded work: the wall along a column has one interval a turn (oracle::dexel).
        let turns = (self.z_hi - self.z_lo) / self.pitch;
        if turns > MAX_TURNS {
            return Err(ThreadError::Invalid(format!(
                "a thread of {turns} turns (pitch {} over {} mm) is more than {MAX_TURNS}",
                self.pitch,
                self.z_hi - self.z_lo
            )));
        }
        let [dx, dy, dz] = self.axis_dir;
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if len <= 0.0 || (dx / len).abs() > 1e-12 || (dy / len).abs() > 1e-12 || dz <= 0.0 {
            return Err(ThreadError::Axis(format!(
                "a thread axis of ({dx}, {dy}, {dz}): v1 judges threads along +Z only"
            )));
        }
        Ok(())
    }

    /// The fundamental triangle's height `H = √3/2 · P`.
    pub fn h_fund(&self) -> f64 {
        0.75f64.sqrt() * self.pitch
    }

    /// The minor diameter of the basic profile, `D₁ = D − 2 · 5/8 · H`.
    pub fn minor_d(&self) -> f64 {
        self.major_d - 1.25 * self.h_fund()
    }

    /// The radii the wall spans, `(low, high)`: the basic profile's `D₁/2` and `D/2`, the crest
    /// side cut off at `crest_d/2` (the high end for an external thread, the low end for an
    /// internal one; D116), the root side at `root_d/2` (D116 (c)). Both are clamped to their
    /// ranges ([`Self::check`]), so rounding within [`CREST_SLACK`] never widens the profile.
    pub fn wall_radii(&self) -> (f64, f64) {
        self.radii(self.root_d)
    }

    /// The radii the target spans: [`Self::wall_radii`] with the basic profile's root.
    pub fn target_radii(&self) -> (f64, f64) {
        self.radii(basic_root_d(self.major_d, self.pitch, self.kind))
    }

    /// The radii the thread decides ([`Self::decides`]): from `D₁/2` to `D/2`, widened to the
    /// root's radius past the basic root.
    pub fn ring_radii(&self) -> (f64, f64) {
        let (r1, r2) = (0.5 * self.minor_d(), 0.5 * self.major_d);
        match self.kind {
            ThreadKind::Internal => (r1, self.wall_radii().1.max(r2)),
            ThreadKind::External => (self.wall_radii().0.min(r1), r2),
        }
    }

    /// The crest and root radii, `(low, high)`, for a root of diameter `root_d`.
    fn radii(&self, root_d: f64) -> (f64, f64) {
        let (r1, r2) = (0.5 * self.minor_d(), 0.5 * self.major_d);
        let h = self.h_fund();
        let rc = (0.5 * self.crest_d).clamp(r1, r2);
        match self.kind {
            ThreadKind::Internal => (rc, (0.5 * root_d).clamp(r2, r2 + 0.125 * h)),
            ThreadKind::External => ((0.5 * root_d).clamp(r1 - 0.25 * h, r1), rc),
        }
    }

    /// The axial half-width `|s′|` at which the flank, run on past the basic profile, reaches
    /// radius `r`: `P/8` at `D₁/2` and `7P/16` at `D/2` (exactly), linear between and beyond.
    pub fn flank_at(&self, r: f64) -> f64 {
        let p = self.pitch;
        let (r1, r2) = (0.5 * self.minor_d(), 0.5 * self.major_d);
        if r == r1 {
            p / 8.0
        } else if r == r2 {
            7.0 * p / 16.0
        } else {
            self.flank_line(r)
        }
    }

    /// The flank's line: `P/8 + (r − r₁)·(5P/16)/(r₂ − r₁)`, for any `r`.
    pub fn flank_line(&self, r: f64) -> f64 {
        let p = self.pitch;
        let (r1, r2) = (0.5 * self.minor_d(), 0.5 * self.major_d);
        p / 8.0 + (r - r1) * (5.0 * p / 16.0) / (r2 - r1)
    }

    /// The wall radius at axial phase `s` (any real; period `P`): the gouge rule's surface,
    /// [`Self::profile_radius`] within [`Self::wall_radii`].
    pub fn wall_radius(&self, s: f64) -> f64 {
        let (lo, hi) = self.wall_radii();
        self.profile_radius(s, lo, hi)
    }

    /// The target radius at axial phase `s`: [`Self::profile_radius`] within
    /// [`Self::target_radii`].
    pub fn target_radius(&self, s: f64) -> f64 {
        let (lo, hi) = self.target_radii();
        self.profile_radius(s, lo, hi)
    }

    /// The profile at axial phase `s`, clamped to `[lo, hi]`. With `s′ = s` folded into
    /// `[−P/2, P/2)`, the basic profile is the minor-diameter flat `D₁/2` for `|s′| ≤ P/8`, the
    /// major-diameter flat `D/2` for `|s′| ≥ 7P/16`, and the 30° flank between them (radial
    /// `5/8 H` over axial `5P/16`); past either flat the flank runs on at the same slope, toward
    /// the fundamental triangle's tips (a deeper root, D116 (c)).
    pub fn profile_radius(&self, s: f64, lo: f64, hi: f64) -> f64 {
        let p = self.pitch;
        let sp = (s + 0.5 * p).rem_euclid(p) - 0.5 * p;
        let a = sp.abs();
        let (r1, r2) = (0.5 * self.minor_d(), 0.5 * self.major_d);
        let slope = (r2 - r1) / (5.0 * p / 16.0);
        let basic = if a < p / 8.0 {
            r1 - (p / 8.0 - a) * slope
        } else if a == p / 8.0 {
            r1
        } else if a > 7.0 * p / 16.0 {
            r2 + (a - 7.0 * p / 16.0) * slope
        } else if a == 7.0 * p / 16.0 {
            r2
        } else {
            r1 + (r2 - r1) * (a - p / 8.0) / (5.0 * p / 16.0)
        };
        basic.clamp(lo, hi)
    }

    /// The axial phase of the point at angle `theta` (radians, from +X) and height `z`:
    /// `s = z − phase_z ∓ P·θ/2π`, minus for a right-hand thread.
    pub fn phase(&self, theta: f64, z: f64) -> f64 {
        let turn = self.pitch * theta / TAU;
        match self.hand {
            Hand::Right => z - self.phase_z - turn,
            Hand::Left => z - self.phase_z + turn,
        }
    }

    /// Cylindrical coordinates `(r, θ, z)` of a point about the axis.
    pub fn cylindrical(&self, p: [f64; 3]) -> (f64, f64, f64) {
        let (dx, dy) = (p[0] - self.axis_point[0], p[1] - self.axis_point[1]);
        ((dx * dx + dy * dy).sqrt(), m::atan2(dy, dx), p[2])
    }

    /// Whether the thread decides the point: within its Z range and its ring
    /// ([`Self::ring_radii`]). Elsewhere the mesh decides.
    pub fn decides(&self, p: [f64; 3]) -> bool {
        let (r, _, z) = self.cylindrical(p);
        let (lo, hi) = self.ring_radii();
        (self.z_lo..=self.z_hi).contains(&z) && (lo..=hi).contains(&r)
    }

    /// Whether the point is part material by the wall (the gouge rule's), for a point the
    /// thread decides ([`Self::decides`]).
    pub fn is_material(&self, p: [f64; 3]) -> bool {
        let (r, th, z) = self.cylindrical(p);
        let w = self.wall_radius(self.phase(th, z));
        match self.kind {
            ThreadKind::Internal => r >= w,
            ThreadKind::External => r <= w,
        }
    }

    /// Whether the point lies on the material side of the target (the basic root), for a point
    /// the thread decides. Between the target and the wall lies the root a program may cut
    /// deeper, or leave.
    pub fn is_target_material(&self, p: [f64; 3]) -> bool {
        let (r, th, z) = self.cylindrical(p);
        let w = self.target_radius(self.phase(th, z));
        match self.kind {
            ThreadKind::Internal => r >= w,
            ThreadKind::External => r <= w,
        }
    }

    /// The point's distance to the wall in its axial half-plane: the distance from `(r, s)` to
    /// the profile `r = W(s)` (the half-plane is a plane, and the wall's trace in it is that
    /// curve, shifted by the phase). This is at least the true distance `δ`, and the true
    /// distance is at least `δ_ax · cos λ` with the lead angle `λ` (oracle.md §2c item 4).
    pub fn axial_distance(&self, p: [f64; 3]) -> f64 {
        let (lo, hi) = self.wall_radii();
        self.profile_distance(p, lo, hi)
    }

    /// [`Self::axial_distance`] to the target ([`Self::target_radii`]).
    pub fn target_axial_distance(&self, p: [f64; 3]) -> f64 {
        let (lo, hi) = self.target_radii();
        self.profile_distance(p, lo, hi)
    }

    /// The distance in the point's axial half-plane to the profile clamped to `[lo, hi]`.
    fn profile_distance(&self, p: [f64; 3], lo: f64, hi: f64) -> f64 {
        let (r, th, z) = self.cylindrical(p);
        let s = self.phase(th, z);
        let pp = self.pitch;
        let base = (s / pp).floor() * pp;
        // One period of the profile as a polyline in (r, s), centred on a minor flat, and its
        // neighbours; the crest cut off at its diameter, the root at its own (D116).
        let (a_lo, a_hi) = (self.flank_at(lo), self.flank_at(hi));
        let period = [
            (hi, -0.5 * pp),
            (hi, -a_hi),
            (lo, -a_lo),
            (lo, a_lo),
            (hi, a_hi),
            (hi, 0.5 * pp),
        ];
        let mut best = f64::INFINITY;
        for k in -1..=2 {
            let off = base + k as f64 * pp;
            for w in period.windows(2) {
                if let [a, b] = w {
                    let d = seg_dist(r, s, (a.0, a.1 + off), (b.0, b.1 + off));
                    best = best.min(d);
                }
            }
        }
        best
    }

    /// The lead angle `λ = atan(P / (π · D₂))` at the pitch diameter `D₂ = D − 3/4 · H`.
    pub fn lead_angle(&self) -> f64 {
        let d2 = self.major_d - 0.75 * self.h_fund();
        m::atan(self.pitch / (PI * d2))
    }

    /// The steepest lead angle on the wall, `atan(P / (π · D₁))` at the minor diameter: the
    /// wall's normal leaves the axial plane by at most the lead angle at its radius, so the true
    /// distance is at least `δ_ax · cos` of this (oracle.md §2c item 4).
    pub fn max_lead_angle(&self) -> f64 {
        m::atan(self.pitch / (PI * self.minor_d()))
    }
}

// ---------------------------------------------------------------------------------------------
// The thread mill as convex pieces, derived by the oracle from the tool's raw data (oracle.md
// §2c item 1; "Common-mode risk with `tool`": never `tool::ThreadForm`).

/// A thread mill read as data: crest diameter `d`, included form angle (degrees), a flat crest
/// of axial width `crest_flat` or a crest rounded with radius `crest_r`, `teeth` teeth `pitch`
/// apart, a neck of diameter `neck_d` and length `neck_len`, and the shank diameter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MillData {
    pub d: f64,
    pub form_angle: f64,
    pub crest_flat: Option<f64>,
    pub crest_r: Option<f64>,
    pub teeth: u32,
    pub pitch: Option<f64>,
    pub neck_d: f64,
    pub neck_len: f64,
    pub shank_d: f64,
}

/// The thread mill as the oracle models it: its cutting teeth, its neck and its shank, each a
/// convex piece, plus the heights where the teeth end (`teeth_top`) and the neck ends.
#[derive(Debug, Clone, PartialEq)]
pub struct MillShape {
    pub teeth: Vec<Piece>,
    pub neck: Piece,
    /// The shank: radius `shank_d / 2` from `neck_top` up, without end (the holder is not
    /// modelled, oracle.md §2c item 1).
    pub shank_radius: f64,
    pub teeth_top: f64,
    pub neck_top: f64,
    /// The crest radius `R`, the teeth's largest.
    pub crest_radius: f64,
}

/// Most teeth a thread mill may have here; more is `invalid_input`.
pub const MAX_TEETH: u32 = 1000;

impl MillData {
    /// The oracle's own reading of the tool, with its own checks (else `invalid_input`):
    /// - `0 < neck_d < d`, a form angle above 0 and below 180°;
    /// - exactly one of `crest_flat` (at least 0) and `crest_r` (above 0, shallower than the
    ///   tooth);
    /// - `teeth` from 1 to [`MAX_TEETH`], with a pitch for more than one tooth, wider than a
    ///   crest;
    /// - a neck length of at least 0 and a shank diameter above 0.
    ///
    /// The geometry, with `ρ` the distance from the axis and `h` the height above the tip:
    /// - `R = d/2`, `rₙ = neck_d/2`, `t = tan(α/2)`. Tooth `k` is symmetric about `h = cₖ`.
    /// - Its flank lies at the axial distance `s = e + (R − ρ)·t` from that plane, for `ρ`
    ///   from `rₙ` to where the crest begins.
    /// - A flat crest of axial width `w` has `e = w/2`, at `ρ = R`.
    /// - A crest rounded with radius `ρ꜀` is the circle about `(R − ρ꜀, cₖ)` that touches
    ///   `ρ = R` and both flanks. Its distance to the flank line is `ρ꜀`, so
    ///   `e = ρ꜀ (√(1 + t²) − t)`. It meets the flank at the foot of that perpendicular:
    ///   `ρ = R − ρ꜀ + ρ꜀ t / √(1 + t²)`, `s = ρ꜀ / √(1 + t²)`.
    /// - The tooth reaches the neck at `s_max = e + (R − rₙ) t`. The lowest tooth starts at the
    ///   tip, so `c₀ = s_max`, and `cₖ = c₀ + k·p`. The teeth end at `c_last + s_max`, and the
    ///   neck at that plus `neck_len`.
    pub fn shape(&self) -> Result<MillShape, String> {
        let nums = [
            self.d,
            self.form_angle,
            self.neck_d,
            self.neck_len,
            self.shank_d,
        ];
        if nums.iter().any(|v| !v.is_finite()) {
            return Err("a thread mill's numbers must be finite".into());
        }
        let big_r = 0.5 * self.d;
        let rn = 0.5 * self.neck_d;
        if !(rn > 0.0 && rn < big_r) {
            return Err(format!(
                "a thread mill needs 0 < neck_d < d, has neck_d {} and d {}",
                self.neck_d, self.d
            ));
        }
        if !(self.form_angle > 0.0 && self.form_angle < 180.0) {
            return Err(format!(
                "a thread mill's form angle must lie above 0 and below 180°, is {}",
                self.form_angle
            ));
        }
        if !(self.neck_len >= 0.0 && self.shank_d > 0.0) {
            return Err("a thread mill needs neck_len ≥ 0 and shank_d > 0".into());
        }
        let t = m::tan(m::deg_to_rad(0.5 * self.form_angle));
        let root = (1.0 + t * t).sqrt();
        let depth = big_r - rn;
        // e, and the crest's start (ρ, s) on the flank.
        let (e, crest) = match (self.crest_flat, self.crest_r) {
            (Some(w), None) if w.is_finite() && w >= 0.0 => (0.5 * w, None),
            (None, Some(rc)) if rc.is_finite() && rc > 0.0 => {
                let rho0 = big_r - rc + rc * t / root;
                if rho0 <= rn {
                    return Err(format!(
                        "a crest radius of {rc} reaches past the neck: the tooth is not that deep"
                    ));
                }
                (rc * (root - t), Some((rc, rho0, rc / root)))
            }
            _ => {
                return Err(
                    "a thread mill needs exactly one of crest_flat (≥ 0) and crest_r (> 0)".into(),
                );
            }
        };
        let s_max = e + depth * t;
        if !(1..=MAX_TEETH).contains(&self.teeth) {
            return Err(format!(
                "a thread mill needs 1 to {MAX_TEETH} teeth, has {}",
                self.teeth
            ));
        }
        let pitch = match (self.teeth, self.pitch) {
            (1, _) => 0.0,
            (_, Some(p)) if p.is_finite() && p > 2.0 * e => p,
            (_, p) => {
                return Err(format!(
                    "a multi-form thread mill needs a pitch wider than a crest ({}), has {p:?}",
                    2.0 * e
                ));
            }
        };
        let mut teeth = Vec::new();
        for k in 0..self.teeth {
            let c = s_max + f64::from(k) * pitch;
            let (bot, top, crest_arc) = match crest {
                None => (
                    vec![(0.0, c - s_max), (rn, c - s_max), (big_r, c - e)],
                    vec![(0.0, c + s_max), (rn, c + s_max), (big_r, c + e)],
                    None,
                ),
                Some((rc, rho0, s0)) => (
                    vec![
                        (0.0, c - s_max),
                        (rn, c - s_max),
                        (rho0, c - s0),
                        (big_r, c),
                    ],
                    vec![
                        (0.0, c + s_max),
                        (rn, c + s_max),
                        (rho0, c + s0),
                        (big_r, c),
                    ],
                    Some(Crest {
                        rho_c: big_r - rc,
                        h_c: c,
                        r: rc,
                        rho0,
                    }),
                ),
            };
            let mut bot = bot;
            let mut top = top;
            // A sharp crest ends both chains at (R, c): drop the repeated point.
            bot.dedup();
            top.dedup();
            let piece = Piece {
                bot,
                top,
                crest: crest_arc,
            };
            piece.check()?;
            teeth.push(piece);
        }
        let teeth_top = s_max + f64::from(self.teeth - 1) * pitch + s_max;
        let neck_top = teeth_top + self.neck_len;
        let neck = Piece {
            bot: vec![(0.0, 0.0), (rn, 0.0)],
            top: vec![(0.0, neck_top), (rn, neck_top)],
            crest: None,
        };
        neck.check()?;
        Ok(MillShape {
            teeth,
            neck,
            shank_radius: 0.5 * self.shank_d,
            teeth_top,
            neck_top,
            crest_radius: big_r,
        })
    }
}

impl MillShape {
    /// The tool's lower envelope at `rho`: the lowest point of the tool there, over the pieces
    /// (the teeth and the neck), `None` beyond the crest radius. What a heightmap, which keeps
    /// only the top of the material, may take from the tool.
    pub fn lower(&self, rho: f64) -> Option<f64> {
        self.teeth
            .iter()
            .chain(std::iter::once(&self.neck))
            .filter(|p| rho <= p.radius())
            .map(|p| p.bot_at(rho))
            .reduce(f64::min)
    }

    /// The radius of the tool's section at height `h` above the tip, from the pieces: the
    /// largest piece radius there (non-monotonic in `h`).
    pub fn section_radius(&self, h: f64) -> Option<f64> {
        if !(0.0..=self.neck_top).contains(&h) {
            return None;
        }
        let mut best: f64 = 0.0;
        for p in self.teeth.iter().chain(std::iter::once(&self.neck)) {
            // A piece's radius at height h: the largest ρ with bot ≤ h ≤ top (both monotone).
            let (lo, hi) = (p.bot_at(0.0), p.top_at(0.0));
            if h < lo || h > hi {
                continue;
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
            best = best.max(a);
        }
        Some(best)
    }
}
