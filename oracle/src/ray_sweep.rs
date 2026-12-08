//! The sweep of a thread mill's convex piece along a helix or a line, on a horizontal ray of the
//! tri-dexel stock (oracle.md §2c item 2, M5.42; the Z rays take [`crate::thread::helix_intervals`]
//! and [`crate::thread::line_intervals`]).
//!
//! Source: the triple ray representation of M. O. Benouamer and D. Michelucci (1997, §3.1, §3.3
//! Remark 1; read for M5.47) for what a ray holds; the sweep on it is ours. At each parameter
//! `φ` of the path the piece's section at the ray's height is a disc of radius `σ(h)`, `h` the
//! ray's height above the tip, about the tool's axis; it cuts the ray `y = y₀` in the chord
//! `x(φ) ± √(σ² − (y₀ − y(φ))²)` when it reaches it. On a stretch of `φ` where the disc reaches
//! the ray throughout, the chords form a continuous family of intervals, so their union is one
//! interval; the swept set on the ray is the union of these. A convex piece's `σ` is concave in
//! `h` and is found by bisection on its monotone chains.
//!
//! The union is found by branch and bound over `φ`, certified as interval analysis is (the
//! authors' §7 bound a curve inside a pixel the same way): on a stretch, bounds of `cos` and
//! `sin` over its angles and of `σ` over its heights bound every chord from outside, and the
//! chord at a point is exact. A stretch whose outer bound lies inside the exact chords found so
//! far adds nothing and is dropped (only exact chords may prune, so nothing swept is dropped on
//! a bound); one whose outer bound exceeds the chord at its midpoint by at most `COARSE` is a
//! leaf; the others are halved. A leaf's own swept set is one interval that holds its midpoint's
//! chord and lies inside its bound, so on each side of that chord the leaf's sweep, by the Z
//! columns' exact test on the leaf's piece of the path alone (a point is swept when its column's
//! swept heights hold the ray's height), changes from outside to swept once, and bisection finds
//! the end to `EPS`. The result is the swept set, each end within `EPS` and never short; no gap
//! is closed, and `COARSE` changes the speed, not the result. A ray that needs more than
//! `MAX_STRETCHES` stretches is an error, never a guess.

use crate::thread::Helix;
use crate::thread::Piece;
use crate::thread::eval;
use pathcraft_geom::m;
use std::f64::consts::PI;
use std::f64::consts::TAU;

/// Accuracy of the swept set's ends (mm), as the heightmap's sweep (oracle.md §3).
pub const EPS: f64 = 1.0e-7;
/// How far a stretch's outer bound may exceed its midpoint's chord before the stretch is a leaf
/// whose ends are found exactly (mm). It sets the speed only: pruning uses exact chords alone,
/// and every leaf's ends are found on the lattice `k · EPS/2` by the exact test, so the result
/// is the same for any value (test `the_result_does_not_depend_on_the_coarse_stage`), with one
/// exception: a stretch split down to 1e-14 of the path whose midpoint misses the ray (a
/// tangency) adds its outer bound, a float that may differ with the splitting, by at most the
/// chord of such a sliver. 0.05 mm is the fastest measured (24 µs a ray in release, against
/// 250 µs at 1e-4).
pub const COARSE: f64 = 5.0e-2;
/// Stretches examined per ray and path before the sweep gives up with an error.
pub const MAX_STRETCHES: usize = 200_000;
/// Points of the path evaluated before the branch and bound starts.
const SEED: usize = 16;

/// A path of the tool's tip with the axis +Z, as a function of `φ ∈ [0, end]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TipPath {
    Helix(Helix),
    Line([f64; 3], [f64; 3]),
}

impl TipPath {
    fn end(&self) -> f64 {
        match self {
            TipPath::Helix(h) => h.sweep.abs(),
            TipPath::Line(..) => 1.0,
        }
    }

    /// The tip at `φ`.
    fn at(&self, phi: f64) -> [f64; 3] {
        match self {
            TipPath::Helix(h) => {
                let s = if h.sweep < 0.0 { -1.0 } else { 1.0 };
                let psi = h.alpha0 + s * phi;
                [
                    h.cx + h.e * m::cos(psi),
                    h.cy + h.e * m::sin(psi),
                    h.z0 + h.k * phi,
                ]
            }
            TipPath::Line(a, b) => [
                a[0] + phi * (b[0] - a[0]),
                a[1] + phi * (b[1] - a[1]),
                a[2] + phi * (b[2] - a[2]),
            ],
        }
    }

    /// Bounds `[lo, hi]` of the tip's x, y and z over `φ ∈ [a, b]`.
    fn bounds(&self, a: f64, b: f64) -> [[f64; 2]; 3] {
        match self {
            TipPath::Helix(h) => {
                let s = if h.sweep < 0.0 { -1.0 } else { 1.0 };
                let (pa, pb) = (h.alpha0 + s * a, h.alpha0 + s * b);
                let (lo, hi) = (pa.min(pb), pa.max(pb));
                let c = cos_bounds(lo, hi);
                let sn = cos_bounds(lo - 0.5 * PI, hi - 0.5 * PI);
                let (za, zb) = (h.z0 + h.k * a, h.z0 + h.k * b);
                [
                    [h.cx + h.e * c[0], h.cx + h.e * c[1]],
                    [h.cy + h.e * sn[0], h.cy + h.e * sn[1]],
                    [za.min(zb), za.max(zb)],
                ]
            }
            TipPath::Line(..) => {
                let (p, q) = (self.at(a), self.at(b));
                [
                    [p[0].min(q[0]), p[0].max(q[0])],
                    [p[1].min(q[1]), p[1].max(q[1])],
                    [p[2].min(q[2]), p[2].max(q[2])],
                ]
            }
        }
    }

    /// The piece of the path over `φ ∈ [a, b]`, as a path of its own.
    pub fn part(&self, a: f64, b: f64) -> TipPath {
        match *self {
            TipPath::Helix(h) => {
                let s = if h.sweep < 0.0 { -1.0 } else { 1.0 };
                TipPath::Helix(Helix {
                    alpha0: h.alpha0 + s * a,
                    sweep: s * (b - a),
                    z0: h.z0 + h.k * a,
                    ..h
                })
            }
            TipPath::Line(..) => TipPath::Line(self.at(a), self.at(b)),
        }
    }

    /// The path with X and Y exchanged (a Y ray is an X ray of the mirrored path).
    pub fn swapped(&self) -> TipPath {
        match *self {
            TipPath::Helix(h) => TipPath::Helix(Helix {
                cx: h.cy,
                cy: h.cx,
                alpha0: 0.5 * PI - h.alpha0,
                sweep: -h.sweep,
                ..h
            }),
            TipPath::Line(a, b) => TipPath::Line([a[1], a[0], a[2]], [b[1], b[0], b[2]]),
        }
    }
}

/// Bounds of `cos` over `[lo, hi]` (radians).
fn cos_bounds(lo: f64, hi: f64) -> [f64; 2] {
    if (hi - lo).is_nan() || hi - lo >= TAU {
        return [-1.0, 1.0];
    }
    let (ca, cb) = (m::cos(lo), m::cos(hi));
    let mut out = [ca.min(cb), ca.max(cb)];
    // A multiple of 2π inside gives the maximum 1, an odd multiple of π the minimum −1.
    let k = (lo / TAU).ceil();
    if k * TAU <= hi {
        out[1] = 1.0;
    }
    let k = ((lo - PI) / TAU).ceil();
    if k * TAU + PI <= hi {
        out[0] = -1.0;
    }
    out
}

/// The piece's section radius at height `h` above the tip, `None` where the piece has no
/// section there: the largest `ρ` with `bot(ρ) ≤ h ≤ top(ρ)`, in closed form on the chains'
/// segments and the crest arc. Concave in `h` on its support.
pub fn section(piece: &Piece, h: f64) -> Option<f64> {
    if h.is_nan() || piece.bot_at(0.0) > h || piece.top_at(0.0) < h {
        return None;
    }
    Some(reach(piece, h, true).min(reach(piece, h, false)))
}

/// The largest `ρ` with `bot(ρ) ≤ h` (`lower`) or `top(ρ) ≥ h`, given that `ρ = 0` qualifies.
fn reach(piece: &Piece, h: f64, lower: bool) -> f64 {
    let chain = if lower { &piece.bot } else { &piece.top };
    let r = piece.radius();
    let ok = |v: f64| if lower { v <= h } else { v >= h };
    let at = |rho: f64| {
        if lower {
            piece.bot_at(rho)
        } else {
            piece.top_at(rho)
        }
    };
    if ok(at(r)) {
        return r;
    }
    for w in chain.windows(2) {
        let [(ra, va), (rb, vb)] = match w {
            [p, q] => [*p, *q],
            _ => continue,
        };
        if let Some(c) = piece.crest
            && ra >= c.rho0
        {
            // The crest arc: |h − h_c| = √(r² − (ρ − ρ_c)²), ρ ≥ ρ_c.
            let dh = (h - c.h_c).abs();
            return (c.rho_c + (c.r * c.r - dh * dh).max(0.0).sqrt()).clamp(ra, rb);
        }
        if ok(vb) {
            continue;
        }
        // The chain passes `h` on this segment (it holds at `ra`).
        if (vb - va).abs() <= 0.0 {
            return ra;
        }
        return (ra + (h - va) * (rb - ra) / (vb - va)).clamp(ra, rb);
    }
    r
}

/// The section radius by bisection on the chains' monotone conditions: the reference
/// [`section`] is held to in the tests.
pub fn section_reference(piece: &Piece, h: f64) -> Option<f64> {
    let r = piece.radius();
    let below = |rho: f64| piece.bot_at(rho) <= h;
    let above = |rho: f64| piece.top_at(rho) >= h;
    if !(below(0.0) && above(0.0)) {
        return None;
    }
    if below(r) && above(r) {
        return Some(r);
    }
    let (mut lo, mut hi) = (0.0f64, r);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if below(mid) && above(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// Bounds of the section radius over heights `[ha, hb]`: the lower one `None` when part of the
/// range has no section.
fn section_bounds(piece: &Piece, ha: f64, hb: f64) -> (Option<f64>, Option<f64>) {
    let (sa, sb) = (section(piece, ha), section(piece, hb));
    let lo = match (sa, sb) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => None,
    };
    // Concave: the largest is at an end unless the range holds the heights of the full radius.
    let r = piece.radius();
    let (cl, ch) = (eval(&piece.bot, r), eval(&piece.top, r));
    let (cl, ch) = match piece.crest {
        Some(c) => (c.h_c, c.h_c),
        None => (cl, ch),
    };
    let full = ha <= ch && hb >= cl;
    let hi = if full {
        Some(r)
    } else {
        // Outside the support at both ends, but a part of it between: the support is an
        // interval, so then the range covers it and the full radius too.
        match (sa, sb) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a.max(section_peak(piece, ha, hb))),
            (None, None) => {
                let (lo_s, hi_s) = (piece.bot_at(0.0), piece.top_at(0.0));
                (ha <= hi_s && hb >= lo_s).then_some(r)
            }
        }
    };
    (lo, hi)
}

/// The largest section radius over `[ha, hb]` when only one end has a section: the section at
/// the support's end inside the range, which concavity makes the largest there.
fn section_peak(piece: &Piece, ha: f64, hb: f64) -> f64 {
    let (lo_s, hi_s) = (piece.bot_at(0.0), piece.top_at(0.0));
    let ends = [lo_s.max(ha).min(hb), hi_s.max(ha).min(hb)];
    ends.iter()
        .filter_map(|&h| section(piece, h))
        .fold(0.0, f64::max)
}

/// The chord at `φ` on the ray `y = y0, z = z0`, if the section reaches it.
fn chord(piece: &Piece, path: &TipPath, phi: f64, y0: f64, z0: f64) -> Option<(f64, f64)> {
    let p = path.at(phi);
    let s = section(piece, z0 - p[2])?;
    let d = y0 - p[1];
    if s < d.abs() {
        return None;
    }
    let w = (s * s - d * d).sqrt();
    Some((p[0] - w, p[0] + w))
}

/// The outer bound of every chord over `φ ∈ [a, b]`, `None` if none can reach the ray.
fn outer(piece: &Piece, path: &TipPath, a: f64, b: f64, y0: f64, z0: f64) -> Option<(f64, f64)> {
    let [bx, by, bz] = path.bounds(a, b);
    let (_, smax) = section_bounds(piece, z0 - bz[1], z0 - bz[0]);
    let smax = smax?;
    let dmin = if y0 < by[0] {
        by[0] - y0
    } else if y0 > by[1] {
        y0 - by[1]
    } else {
        0.0
    };
    if smax < dmin {
        return None;
    }
    let w = (smax * smax - dmin * dmin).sqrt();
    Some((bx[0] - w, bx[1] + w))
}

/// Adds `iv` to sorted disjoint intervals, merging.
fn add(u: &mut Vec<(f64, f64)>, iv: (f64, f64)) {
    u.push(iv);
    u.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(u.len());
    for &(a, b) in u.iter() {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    *u = out;
}

fn inside(u: &[(f64, f64)], iv: (f64, f64)) -> bool {
    u.iter().any(|&(a, b)| a <= iv.0 && iv.1 <= b)
}

/// The intervals of `x` that `piece`, carried along `path` with the axis +Z, sweeps on the ray
/// `y = y0, z = z0` (module docs): sorted and disjoint, each end within [`EPS`] of the truth and
/// never short of it.
pub fn x_ray_intervals(
    piece: &Piece,
    path: &TipPath,
    y0: f64,
    z0: f64,
) -> Result<Vec<(f64, f64)>, String> {
    x_ray_intervals_in(piece, path, y0, z0, &[(f64::NEG_INFINITY, f64::INFINITY)])
}

/// [`x_ray_intervals`] where it meets `clip` (sorted disjoint intervals, the ray's stock): the
/// swept set's parts that meet `clip` are found, with their ends; stretches whose bound misses
/// `clip` are dropped at once, which is what makes a ray of a small tile cheap.
pub fn x_ray_intervals_in(
    piece: &Piece,
    path: &TipPath,
    y0: f64,
    z0: f64,
    clip: &[(f64, f64)],
) -> Result<Vec<(f64, f64)>, String> {
    x_ray_intervals_coarse(piece, path, y0, z0, clip, COARSE)
}

/// [`x_ray_intervals_in`] with the leaves' size `coarse` in place of [`COARSE`]: the result is
/// the same for every `coarse` (module docs), which the tests hold it to bit for bit.
pub fn x_ray_intervals_coarse(
    piece: &Piece,
    path: &TipPath,
    y0: f64,
    z0: f64,
    clip: &[(f64, f64)],
    coarse: f64,
) -> Result<Vec<(f64, f64)>, String> {
    let meets = |o: (f64, f64)| clip.iter().any(|&(a, b)| o.0 <= b && a <= o.1);
    let end = path.end();
    let fin = |p: [f64; 3]| p.iter().all(|v| v.is_finite());
    if !(end.is_finite() && y0.is_finite() && z0.is_finite())
        || !fin(path.at(0.0))
        || !fin(path.at(end))
    {
        return Err("the path and the ray must be finite".to_string());
    }
    // The exact chords found so far: the only set a stretch may be pruned against, so no
    // swept piece is dropped on a bound.
    let mut exact: Vec<(f64, f64)> = Vec::new();
    // Leaves of the search: stretches whose bound came within `COARSE` of their midpoint's
    // chord (or that became too short), each resolved exactly below.
    let mut leaves: Vec<(f64, f64, (f64, f64))> = Vec::new();
    // Quick rejection of the whole path.
    if !outer(piece, path, 0.0, end, y0, z0).is_some_and(meets) {
        return Ok(exact);
    }
    let mut stack: Vec<(f64, f64)> = Vec::new();
    for i in 0..SEED {
        let (a, b) = (
            end * i as f64 / SEED as f64,
            end * (i + 1) as f64 / SEED as f64,
        );
        if let Some(c) = chord(piece, path, a, y0, z0) {
            add(&mut exact, c);
        }
        stack.push((a, b));
    }
    if let Some(c) = chord(piece, path, end, y0, z0) {
        add(&mut exact, c);
    }
    let mut seen = 0usize;
    while let Some((a, b)) = stack.pop() {
        seen += 1;
        if seen > MAX_STRETCHES {
            return Err(format!(
                "a horizontal ray needs more than {MAX_STRETCHES} stretches of a path"
            ));
        }
        let Some(o) = outer(piece, path, a, b, y0, z0) else {
            continue;
        };
        if !meets(o) || inside(&exact, o) {
            continue;
        }
        let mid = 0.5 * (a + b);
        let c = chord(piece, path, mid, y0, z0);
        if let Some(c) = c {
            add(&mut exact, c);
        }
        // A leaf's swept set must be one interval: its section reaches the ray all along the
        // stretch (the lower section bound at least the farthest the path's Y gets from the
        // ray), so its chords form one continuous family; else the chord can vanish inside the
        // stretch and come back, and the stretch is split.
        let reaches = {
            let [_, by, bz] = path.bounds(a, b);
            let dmax = (y0 - by[0]).abs().max((y0 - by[1]).abs());
            section_bounds(piece, z0 - bz[1], z0 - bz[0])
                .0
                .is_some_and(|smin| smin >= dmax)
        };
        let tight = reaches && c.is_some_and(|c| c.0 - o.0 <= coarse && o.1 - c.1 <= coarse);
        if tight || b - a <= 1e-14 * end.max(1.0) {
            leaves.push((a, b, o));
            continue;
        }
        stack.push((a, mid));
        stack.push((mid, b));
    }
    // Each leaf's own swept set is one interval (a continuous family of chords) that holds its
    // midpoint's chord and lies inside its bound, so on each side of that chord the leaf's
    // sweep, by the Z columns' exact test on the leaf's piece of the path alone, changes from
    // outside to swept once: bisection finds its ends.
    let mut out = exact.clone();
    // The leaves that stand out furthest first: those resolved cover most of the rest.
    let stand_out = |o: (f64, f64), u: &[(f64, f64)]| {
        let covered = |x: f64| u.iter().any(|&(p, q)| p <= x && x <= q);
        let l = if covered(o.0) { 0.0 } else { coarse };
        let r = if covered(o.1) { 0.0 } else { coarse };
        (o.1 - o.0) + l + r
    };
    leaves.sort_by(|p, q| stand_out(q.2, &exact).total_cmp(&stand_out(p.2, &exact)));
    for (a, b, o) in leaves {
        if inside(&out, o) {
            continue;
        }
        let Some(c) = chord(piece, path, 0.5 * (a + b), y0, z0) else {
            // A stretch too short to split whose midpoint misses the ray: its bound, which
            // holds its sweep, is taken whole (never short).
            add(&mut out, o);
            continue;
        };
        let sub = path.part(a, b);
        // Only a side that stands out of what is known needs its end.
        let lo = if inside(&out, (o.0, c.0)) {
            c.0
        } else {
            end_of(piece, &sub, o.0, c.0, y0, z0)?
        };
        let hi = if inside(&out, (c.1, o.1)) {
            c.1
        } else {
            end_of(piece, &sub, o.1, c.1, y0, z0)?
        };
        add(&mut out, (lo, hi));
    }
    Ok(out)
}

/// Whether the point at `x` on the ray lies in `path`'s sweep, by the exact Z-column sweep.
fn swept_at(piece: &Piece, path: &TipPath, x: f64, y0: f64, z0: f64) -> Result<bool, String> {
    let col = match path {
        TipPath::Helix(h) => crate::thread::helix_intervals(piece, h, x, y0)?,
        TipPath::Line(a, b) => crate::thread::line_intervals(piece, *a, *b, x, y0)?,
    };
    Ok(col.iter().any(|&(a, b)| a <= z0 && z0 <= b))
}

/// The end of a connected swept set between `bound` (on or beyond it) and `inside` (swept), by
/// bisection on the exact test over the lattice `k · EPS/2`: the last lattice point outside the
/// set, so the end does not depend on where the bracket started (never short by more than
/// nothing: it lies outside or on the set's end, within `EPS/2`).
fn end_of(
    piece: &Piece,
    path: &TipPath,
    bound: f64,
    inside: f64,
    y0: f64,
    z0: f64,
) -> Result<f64, String> {
    let step = 0.5 * EPS;
    // Lattice indices of the bracket: `out` on the bound's side, `inn` on the inside's.
    let toward = if inside >= bound { 1.0 } else { -1.0 };
    let k_out = if toward > 0.0 {
        (bound / step).floor()
    } else {
        (bound / step).ceil()
    };
    let k_inn = if toward > 0.0 {
        (inside / step).ceil()
    } else {
        (inside / step).floor()
    };
    if !(k_out.is_finite() && k_inn.is_finite()) || k_out.abs() > 9.0e15 || k_inn.abs() > 9.0e15 {
        return Err("a ray's sweep left the lattice's range".to_string());
    }
    let at = |k: f64| k * step;
    // The inside lattice point must be swept and on the inside's side of the bound; else the
    // chord is narrower than a lattice step and the bound is taken (never short).
    if (k_inn - k_out) * toward <= 0.0 || !swept_at(piece, path, at(k_inn), y0, z0)? {
        return Ok(at(k_out));
    }
    if swept_at(piece, path, at(k_out), y0, z0)? {
        return Ok(at(k_out));
    }
    let (mut out, mut inn) = (k_out, k_inn);
    while (inn - out).abs() > 1.0 {
        let mid = (0.5 * (out + inn)).floor();
        let mid = if (mid - out).abs() < 1.0 || (mid - inn).abs() < 1.0 {
            out + toward
        } else {
            mid
        };
        if swept_at(piece, path, at(mid), y0, z0)? {
            inn = mid;
        } else {
            out = mid;
        }
    }
    Ok(at(out))
}

/// The intervals of `y` that `piece`, carried along `path`, sweeps on the ray `x = x0, z = z0`.
pub fn y_ray_intervals(
    piece: &Piece,
    path: &TipPath,
    x0: f64,
    z0: f64,
) -> Result<Vec<(f64, f64)>, String> {
    x_ray_intervals(piece, &path.swapped(), x0, z0)
}
