//! A laser line projected onto a 3D part (M5.15, `laser_line.onto`): the drawing's curves
//! followed along the tool axis (+Z) over the part's surface, the beam's focus on that surface
//! under them, as far as the machine's Z axis follows it at the beam feed.
//!
//! Source: the surface under the curve is found by dropping a needle (a ball of [`NEEDLE`]
//! diameter) along the axis onto the part, the drop-cutter of `pathcraft_mesh` (B. K. Choi,
//! R. B. Jerard, "Sculptured Surface Machining", Kluwer 1998, the cutter-location surface of a
//! cutter that is all but a point). The part's edges under a chord are found by bisection, as
//! in [`crate::engrave::projected`]. The focus path is the least upper envelope of the surface
//! samples under a slope bound per move: the two-pass (forward, backward) distance transform
//! of P. Felzenszwalb, D. Huttenlocher, "Distance Transforms of Sampled Functions", Theory of
//! Computing 8 (2012), §2, with a path metric along the curve; its simplification is greedy
//! within a vertical tolerance (no published algorithm).
//!
//! **The focus on the surface.** The tool point is the beam's focus (architecture §3,
//! "Lasers"): a run's points lie on the part's surface under the curve, sampled every half the
//! spot (at most 0.5 mm, at least 0.005 mm) along each chord of the curve (arcs as chords within
//! [`CHORD`]), so features narrower than the spot, which the beam averages anyway, may fall
//! between samples. `focus_step` lowers the focus below the surface after each pass, as on a
//! flat line; the lowest focus stays above the stock's bottom.
//!
//! **The Z axis at the beam feed.** A beam feed is never lowered (with dynamic power a lower
//! programmed feed burns more, `pathcraft_linking`'s laser module), so the focus may climb or
//! fall along a move only as fast as the machine's Z axis (`z_feed`) moves while the head runs
//! at the beam feed along the move. With `s` the Z axis's share of the feed, that is the slope
//! `s / √(1 − s²)`; the focus path keeps [`SLOPE_SHARE`] of it between the samples. Where the
//! surface rises or falls faster, the focus is held above it: the least path at or above every
//! sample within that slope, so at the samples the focus is never below the surface (the head
//! stays its focus distance above the focus, so no closer to the part there). Each move the
//! path keeps is then held to the feed check's own bound ([`max_rise`]: the post's rounding of
//! the written coordinates, [`ROUND`], counted once per move, not per sample), raising a point
//! where a short move would break it, so the engine's feed check (`beam_over_limit`) holds on
//! every move. The places where either lifts the focus are the warning `focus_slope`, with the
//! first place, the count, the most lift, the steepest slope and the fastest cut feed at which
//! the axis would follow it.
//!
//! **The focus tolerance.** Points of a chord are dropped where the path through the rest stays
//! at or above the envelope at every sample, and within a quarter of `onto.focus_tolerance` of
//! it. The focus is then compared with the surface at every sample and half-way between
//! samples (a needle dropped there too): where it lies further than the tolerance from the
//! surface, above or below (a wall between two samples), the line would be burnt out of focus,
//! which the oracle blocks (D159): the operation is refused with the error `focus_error`, which
//! gives the first place, the count, the most, the cause and the ways out.
//!
//! **What is not burnt is said.** The beam burns only where the part lies under the curve:
//! where the curve leaves the part the run ends at the part's edge and the next starts where
//! the curve meets the part again, linked by rapids with the beam off (`link_laser`, at the
//! highest focus height on the way, D161) (`off_part`, with the first place and the length of
//! curve off the part). A gap in the part narrower than the sample spacing, found only half-way
//! between two samples, is burnt across, and said (`off_part` too). A closed curve whose loop
//! leaves the part is burnt as open runs; one that
//! stays on the part is one chain with the focus steps at its start, as on a flat line.
//!
//! **Bounds.** At most [`MAX_SAMPLES`] samples of all the curves (`too_large` before any is
//! taken beyond it), with the cancellation token checked every [`CHECK_EVERY`] samples.

use super::EPS;
use super::LaserContext;
use super::chain;
use crate::Bend;
use crate::Chain;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::dropcutter;
use crate::planar;
use crate::profile;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::LaserLine;
use pathcraft_job::LaserOnto;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropError;
use pathcraft_tool::Cutter;

/// Arcs of the drawing become chords within this (mm).
pub const CHORD: f64 = 0.001;
/// The diameter (mm) of the needle that finds the surface under a point of the curve.
pub const NEEDLE: f64 = 0.001;
/// How far (mm) the post may write a coordinate from its value: `pathcraft_linking::feed::ROUND`
/// (a linking test checks that they agree), which its feed check allows for.
pub const ROUND: f64 = 0.0013;
/// The share of the Z axis's feed a move may use, below 1 for the floating point of the bound.
const FEED_MARGIN: f64 = 0.999;
/// The share of the steepest slope the Z axis follows at the beam feed that the focus path
/// keeps between samples, so that most moves it keeps pass the feed check's rounding as they
/// are (module note).
pub const SLOPE_SHARE: f64 = 0.95;
/// Lifts of the focus above the surface up to this (mm) are not reported.
const LIFT_TOL: f64 = 0.001;
/// Bisection steps that find where the part's edge crosses a chord: the sample spacing (at
/// most 0.5 mm) halved 40 times, below 1e-12 mm.
const EDGE_STEPS: usize = 40;
/// Points of one curve's chords at most.
const MAX_CURVE_POINTS: usize = 1_000_000;
/// Samples of all the curves at most (about 50 MB held at once).
pub const MAX_SAMPLES: usize = 2_000_000;
/// The cancellation token is checked every this many samples.
const CHECK_EVERY: usize = 4096;
/// The most samples a dropped point may stand for when the path is simplified.
const MAX_MERGE: usize = 256;
/// The sample spacing's bounds (mm).
const MIN_SPACING: f64 = 0.005;
const MAX_SPACING: f64 = 0.5;

/// Places of a kind along the curves: the first, how many samples, the most (mm), and the
/// length of curve they stand for (mm, M2m.15: each sample its step along the chord).
#[derive(Debug, Clone, Copy, Default)]
struct Found {
    first: Option<Vec2>,
    count: usize,
    most: f64,
    along: f64,
}

impl Found {
    fn add(&mut self, p: Vec2, by: f64) {
        self.first.get_or_insert(p);
        self.count = self.count.saturating_add(1);
        self.most = self.most.max(by);
    }

    /// A sample at `p` standing for `step` mm of the curve.
    fn add_along(&mut self, p: Vec2, step: f64) {
        self.add(p, 0.0);
        self.along += step;
    }
}

/// A coordinate for messages, to 0.001 mm.
fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

/// A point of the curve on the part: where, the surface's height under it, and whether it is a
/// vertex of the curve's chords (the path turns there, so it is never dropped).
#[derive(Debug, Clone, Copy)]
struct Sample {
    p: Vec2,
    z: f64,
    corner: bool,
}

/// The Z axis's share of the beam feed, `FEED_MARGIN · z_feed / feed`; `None` when the axis is
/// as fast as the feed (no bound).
fn z_share(feed: f64, z_feed: f64) -> Option<f64> {
    let s = FEED_MARGIN * z_feed / feed;
    (s < 1.0).then_some(s)
}

/// The steepest slope (|dz| per mm across the axis) the focus path keeps between samples:
/// [`SLOPE_SHARE`] of `s / √(1 − s²)`, the slope at which the Z axis runs at its feed while the
/// head moves at the beam feed. Unbounded when the axis is as fast as the feed.
pub fn slope_limit(feed: f64, z_feed: f64) -> f64 {
    match z_share(feed, z_feed) {
        Some(s) => SLOPE_SHARE * s / (1.0 - s * s).sqrt(),
        None => f64::INFINITY,
    }
}

/// The most the focus may climb or fall (mm) along one move of length `l` (mm) across the axis
/// at the beam feed `feed` with the Z axis's `z_feed` (mm/min), as the feed check judges a
/// written move: with `s` the Z axis's share of the feed, the largest `d` with
/// `d + 2 ROUND ≤ s · (√(l² + d²) − 2 ROUND √3)`. Unbounded when the axis is as fast as the feed.
pub fn max_rise(l: f64, feed: f64, z_feed: f64) -> f64 {
    let Some(s) = z_share(feed, z_feed) else {
        return f64::INFINITY;
    };
    let b = s * 2.0 * ROUND * 3f64.sqrt() + 2.0 * ROUND;
    let q = 1.0 - s * s;
    ((-b + s * (b * b + q * l * l).sqrt()) / q).max(0.0)
}

/// The least heights at or above `z` whose neighbours differ by at most `c[i]` between `i` and
/// `i + 1` (module note): a forward and a backward pass.
fn envelope(z: &mut [f64], c: &[f64]) {
    for i in 1..z.len() {
        if let (Some(&prev), Some(&ci)) = (z.get(i - 1), c.get(i - 1))
            && let Some(zi) = z.get_mut(i)
        {
            *zi = zi.max(prev - ci);
        }
    }
    for i in (0..z.len().saturating_sub(1)).rev() {
        if let (Some(&next), Some(&ci)) = (z.get(i + 1), c.get(i))
            && let Some(zi) = z.get_mut(i)
        {
            *zi = zi.max(next - ci);
        }
    }
}

/// Plans burning the selected curves of the context's drawing (`planar`) on the surface of its
/// 3D part (`solid`, the part `onto` names, which the engine loads there), at `power`.
pub fn plan(
    l: &LaserLine,
    onto: &LaserOnto,
    power: f64,
    ctx: &LaserContext,
) -> Result<Plan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = super::laser_axis(ctx)?;
    let at_onto = format!("{op}/kind/laser_line/onto");
    let err = |code, at: String, msg: String| Err(StrategyError::new(code, at, msg));
    let tol = onto.focus_tolerance;
    if !(tol.is_finite() && tol > 0.0) {
        return err(
            code::INVALID_VALUE,
            format!("{at_onto}/focus_tolerance"),
            format!("must be above 0 mm, is {tol}"),
        );
    }
    let feed = ctx.feed;
    if !(feed.is_finite() && feed > 0.0) {
        return err(
            code::INVALID_VALUE,
            format!("{op}/feeds/cut"),
            format!("must be above 0 mm/min, is {feed}"),
        );
    }
    if let Some(fz) = ctx.z_feed
        && !(fz.is_finite() && fz > 0.0)
    {
        return err(
            code::INVALID_VALUE,
            "/machine".to_owned(),
            format!("the machine's Z axis feed must be above 0 mm/min, is {fz}"),
        );
    }
    let Some(part) = ctx.solid.as_deref() else {
        return err(
            code::INVALID_VALUE,
            format!("{at_onto}/part"),
            format!(
                "part `{}` is not loaded as a 3D part for this operation",
                onto.part
            ),
        );
    };
    let bvh = Bvh::new(part)
        .map_err(|e| StrategyError::new(e.code(), format!("{at_onto}/part"), e.to_string()))?;
    let geometry_at = format!("{op}/geometry");
    let drop_err = |e: DropError| match e {
        DropError::BadPoint { .. } => {
            StrategyError::new(code::INVALID_VALUE, geometry_at.clone(), e.to_string())
        }
        e => StrategyError::new(e.code(), format!("{at_onto}/part"), e.to_string()),
    };
    let needle = crate::dropcutter::drop_along_z(&bvh, &Cutter::Ball { d: NEEDLE }, axis)
        .map_err(drop_err)?;
    let mut drops = dropcutter::MAX_DROPS;
    let mut under = |p: Vec2| -> Result<Option<f64>, StrategyError> {
        drops = drops.checked_sub(1).ok_or_else(|| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/geometry"),
                format!(
                    "the curves need more than {} samples of the surface; select fewer or \
                     shorter curves",
                    dropcutter::MAX_DROPS
                ),
            )
        })?;
        Ok(needle
            .drop_at(Vec3::new(p.x, p.y, 0.0))
            .map_err(drop_err)?
            .map(|c| c.tip.z))
    };
    let spacing = (ctx.laser.spot_d / 2.0).clamp(MIN_SPACING, MAX_SPACING);
    let simplify = tol / 4.0;
    // The slope the focus path keeps between samples, and the feed check's bound on one move.
    let k = ctx.z_feed.map_or(f64::INFINITY, |fz| slope_limit(feed, fz));
    let rise = |len: f64| {
        ctx.z_feed
            .map_or(f64::INFINITY, |fz| max_rise(len, feed, fz))
    };

    let mut diagnostics = Vec::new();
    if ctx.z_feed.is_none() {
        diagnostics.push(Diagnostic {
            severity: Severity::Info,
            code: code::FOCUS_SLOPE,
            pointer: format!("{at_onto}/part"),
            message: "no Z feed of the machine is known (no machine, or no linear axis along \
                      the tool axis), so the focus follows the surface at any slope and no \
                      slope is held to the Z axis"
                .to_owned(),
            at: None,
        });
    }
    let mut off_curve = Found::default();
    let mut gaps = Found::default();
    let mut lifted = Found::default();
    let mut steepest = 0.0_f64;
    let mut defocused = Found::default();
    // Whether the focus is out of focus at `defocused.first` because the Z axis held it above
    // the surface there (a slope it cannot follow at the beam feed), not because the surface
    // steps between two samples.
    let mut first_by_slope = false;
    let mut samples_left = MAX_SAMPLES;
    let mut since_check = 0usize;
    let mut tick = |n: usize| -> Result<(), StrategyError> {
        since_check = since_check.saturating_add(n);
        if since_check >= CHECK_EVERY {
            since_check = 0;
            ctx.checkpoint()?;
        }
        Ok(())
    };
    // Runs on the part: their focus heights on the surface (pass 0) and whether a run is the
    // whole of a closed curve.
    let mut runs: Vec<(usize, Vec<Vec3>, bool)> = Vec::new();
    let mut low = f64::INFINITY;
    let mut high = (f64::NEG_INFINITY, Vec2::ZERO);
    for (group, (ci, c)) in planar::selected_curves(ctx, &ctx.select)?
        .into_iter()
        .enumerate()
    {
        ctx.checkpoint()?;
        let mut pts = c.linearize(CHORD, MAX_CURVE_POINTS).map_err(|e| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/geometry"),
                format!("contour {no}: {e}", no = crate::contour_number(ci)),
            )
        })?;
        let closed = c.is_closed();
        if closed && let Some(&first) = pts.first() {
            pts.push(first);
        }
        pts.dedup_by(|b, a| (*b - *a).length() < 1e-9);
        if pts.len() < 2 {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::UNREACHABLE,
                pointer: format!("{op}/geometry"),
                message: format!(
                    "contour {no} has no length; it is not burnt",
                    no = crate::contour_number(ci)
                ),
                at: None,
            });
            continue;
        }
        // The curve's samples on the part, split where it leaves the part.
        let mut curve_runs: Vec<Vec<Sample>> = Vec::new();
        let mut open: Vec<Sample> = Vec::new();
        let mut prev: Option<(Vec2, Option<f64>)> = None;
        let mut left = false;
        for w in pts.windows(2) {
            let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
                continue;
            };
            let n = ((b - a).length() / spacing).ceil().max(1.0);
            // The budget is checked before the chord is sampled.
            let too_many = || {
                StrategyError::new(
                    code::TOO_LARGE,
                    format!("{op}/geometry"),
                    format!(
                        "the curves need more than {MAX_SAMPLES} samples of the surface every \
                         {} mm; select fewer or shorter curves",
                        num(spacing)
                    ),
                )
            };
            if !(n.is_finite() && n < samples_left as f64) {
                return Err(too_many());
            }
            // The length of curve each sample stands for (M2m.15: `off_part` as a length).
            let step = (b - a).length() / n;
            let n = n as usize;
            samples_left = samples_left.checked_sub(n).ok_or_else(too_many)?;
            tick(n)?;
            for i in usize::from(prev.is_some())..=n {
                let p = if i == n {
                    b
                } else {
                    a + (b - a) * (i as f64 / n as f64)
                };
                let corner = i == 0 || i == n;
                let z = under(p)?;
                if let Some((q, zq)) = prev {
                    match (zq, z) {
                        (Some(_), None) | (None, Some(_)) => {
                            // The part's edge between q and p: the last point on the part.
                            let (mut inn, mut out) = if zq.is_some() { (q, p) } else { (p, q) };
                            let mut zin = zq.or(z).unwrap_or(0.0);
                            for _ in 0..EDGE_STEPS {
                                let mid = (inn + out) * 0.5;
                                match under(mid)? {
                                    Some(zm) => {
                                        inn = mid;
                                        zin = zm;
                                    }
                                    None => out = mid,
                                }
                            }
                            let edge = Sample {
                                p: inn,
                                z: zin,
                                corner: true,
                            };
                            if zq.is_some() {
                                if (inn - q).length() > 1e-9 {
                                    open.push(edge);
                                }
                                curve_runs.push(std::mem::take(&mut open));
                            } else if (p - inn).length() > 1e-9 {
                                open.push(edge);
                            }
                        }
                        _ => {}
                    }
                }
                match z {
                    Some(z) => open.push(Sample { p, z, corner }),
                    None => {
                        left = true;
                        off_curve.add_along(p, step);
                    }
                }
                prev = Some((p, z));
            }
        }
        if !open.is_empty() {
            curve_runs.push(open);
        }
        curve_runs.retain(|r| r.len() >= 2);
        let whole = closed && !left && curve_runs.len() == 1;
        // A closed curve that leaves the part: its last run goes on into its first.
        if closed && left && curve_runs.len() >= 2 {
            let starts = curve_runs
                .first()
                .and_then(|r| r.first())
                .zip(pts.first())
                .is_some_and(|(s, p)| (s.p - *p).length() < 1e-9);
            let ends = curve_runs
                .last()
                .and_then(|r| r.last())
                .zip(pts.last())
                .is_some_and(|(s, p)| (s.p - *p).length() < 1e-9);
            if starts && ends {
                let first = curve_runs.remove(0);
                if let Some(last) = curve_runs.last_mut() {
                    last.extend(first.into_iter().skip(1));
                }
            }
        }
        for run in curve_runs {
            let n = run.len();
            let surface: Vec<f64> = run.iter().map(|s| s.z).collect();
            let lens: Vec<f64> = run
                .windows(2)
                .map(|w| match w {
                    [a, b] => (b.p - a.p).length(),
                    _ => 0.0,
                })
                .collect();
            // The least path above the samples within the slope `k`.
            let bound: Vec<f64> = lens.iter().map(|&len| k * len).collect();
            let mut focus = surface.clone();
            envelope(&mut focus, &bound);
            for (i, s) in run.iter().enumerate() {
                let lift = focus.get(i).copied().unwrap_or(s.z) - s.z;
                if lift > LIFT_TOL {
                    lifted.add(s.p, lift);
                }
            }
            for (i, (&len, &c)) in lens.iter().zip(&bound).enumerate() {
                if let (Some(&za), Some(&zb)) = (surface.get(i), surface.get(i + 1))
                    && (zb - za).abs() > c
                    && len > 0.0
                {
                    steepest = steepest.max((zb - za).abs() / len);
                }
            }
            // The path's points: the samples, dropped where the chord through the rest stays at
            // or above the envelope and within the simplification tolerance of it.
            let mut keep = vec![0usize];
            let mut i = 0usize;
            while i + 1 < n {
                let mut j = i + 1;
                while j + 1 < n && j + 1 - i <= MAX_MERGE {
                    let cand = j + 1;
                    // The samples between i and cand lie on one chord of the curve.
                    if run.get(j).is_none_or(|s| s.corner) {
                        break;
                    }
                    let (Some(a), Some(b)) = (run.get(i), run.get(cand)) else {
                        break;
                    };
                    let (Some(&za), Some(&zb)) = (focus.get(i), focus.get(cand)) else {
                        break;
                    };
                    let len = (b.p - a.p).length();
                    if len <= 0.0 {
                        break;
                    }
                    let fits = (i + 1..cand).all(|m| {
                        let (Some(s), Some(&zm)) = (run.get(m), focus.get(m)) else {
                            return false;
                        };
                        let t = (s.p - a.p).length() / len;
                        let d = za + (zb - za) * t - zm;
                        // At or above the envelope, but for its floating point.
                        (-EPS..=simplify).contains(&d)
                    });
                    if !fits {
                        break;
                    }
                    j = cand;
                }
                keep.push(j);
                tick(j - i)?;
                i = j;
            }
            // Each kept move held to the feed check's bound: a short steep move raises its
            // lower end (an envelope over the kept points), never lowers one.
            let mut kz: Vec<f64> = keep
                .iter()
                .map(|&k| focus.get(k).copied().unwrap_or(0.0))
                .collect();
            let klens: Vec<f64> = keep
                .windows(2)
                .map(|w| match w {
                    [i0, i1] => match (run.get(*i0), run.get(*i1)) {
                        (Some(a), Some(b)) => (b.p - a.p).length(),
                        _ => 0.0,
                    },
                    _ => 0.0,
                })
                .collect();
            let before = kz.clone();
            let kbound: Vec<f64> = klens.iter().map(|&len| rise(len)).collect();
            envelope(&mut kz, &kbound);
            for ((&k, &z0), &z1) in keep.iter().zip(&before).zip(&kz) {
                if z1 - z0 > LIFT_TOL
                    && let Some(s) = run.get(k)
                {
                    lifted.add(s.p, z1 - s.z);
                }
            }
            // The focus between the kept points against the surface, at the samples and half
            // way between them.
            for (w, zw) in keep.windows(2).zip(kz.windows(2)) {
                let (&[i0, i1], &[za, zb]) = (w, zw) else {
                    continue;
                };
                let (Some(a), Some(b)) = (run.get(i0), run.get(i1)) else {
                    continue;
                };
                let len = (b.p - a.p).length();
                let path = |p: Vec2| {
                    if len <= 0.0 {
                        za
                    } else {
                        za + (zb - za) * ((p - a.p).length() / len).clamp(0.0, 1.0)
                    }
                };
                for m in i0..i1 {
                    let (Some(s), Some(t)) = (run.get(m), run.get(m + 1)) else {
                        continue;
                    };
                    let e = (path(s.p) - s.z).abs();
                    if e > tol {
                        if defocused.first.is_none() {
                            // At a sample the path is never below the surface: the Z axis held
                            // it above (the slope envelope, or a short move's rise).
                            first_by_slope = true;
                        }
                        defocused.add(s.p, e);
                    }
                    let mid = (s.p + t.p) * 0.5;
                    match under(mid)? {
                        Some(zm) => {
                            let e = (path(mid) - zm).abs();
                            if e > tol {
                                defocused.add(mid, e);
                            }
                        }
                        // A gap in the part narrower than the spacing: burnt across.
                        None => gaps.add(mid, 0.0),
                    }
                }
                tick(i1 - i0)?;
            }
            let points: Vec<Vec3> = keep
                .iter()
                .zip(&kz)
                .filter_map(|(&k, &z)| {
                    let s = run.get(k)?;
                    Some(Vec3::new(s.p.x, s.p.y, z))
                })
                .collect();
            for p in &points {
                low = low.min(p.z);
                if p.z > high.0 {
                    high = (p.z, p.xy());
                }
            }
            runs.push((group, points, whole));
        }
    }

    if runs.is_empty() {
        return err(
            code::NOTHING_TO_CUT,
            format!("{op}/geometry"),
            format!(
                "part `{}` lies under none of the selected curves",
                onto.part
            ),
        );
    }
    if high.0 >= ctx.safe_z {
        return err(
            code::INVALID_VALUE,
            format!("{at_onto}/part"),
            format!(
                "the focus over part `{}` under the curves reaches z = {} at ({}, {}), at or \
                 above the clearance height {}",
                onto.part,
                num(high.0),
                num(high.1.x),
                num(high.1.y),
                ctx.safe_z
            ),
        );
    }
    let below = f64::from(l.passes.saturating_sub(1)) * l.focus_step;
    if low - below < ctx.stock.min.z - EPS {
        return err(
            code::INVALID_VALUE,
            format!("{op}/kind/laser_line/focus_step"),
            format!(
                "the last of {} passes would focus at {}, below the stock's bottom {}",
                l.passes,
                num(low - below),
                ctx.stock.min.z
            ),
        );
    }

    let top = ctx.stock.max.z;
    let mut output = profile::MAX_POINTS;
    let mut chains: Vec<Chain> = Vec::new();
    for (group, points, whole) in runs {
        output = output
            .checked_sub(
                points
                    .len()
                    .saturating_add(1)
                    .saturating_mul(l.passes as usize),
            )
            .ok_or_else(|| {
                StrategyError::new(
                    code::TOO_LARGE,
                    format!("{op}/kind/laser_line/passes"),
                    format!(
                        "the passes hold more than {} points; select fewer curves or burn \
                         fewer passes",
                        profile::MAX_POINTS
                    ),
                )
            })?;
        let lowered = |k: u32| -> Vec<Vec3> {
            let d = f64::from(k) * l.focus_step;
            points
                .iter()
                .map(|p| Vec3::new(p.x, p.y, p.z - d))
                .collect()
        };
        if whole {
            // One chain: the loop, a focus step at its start with the beam off, the loop again.
            let mut all: Vec<Vec3> = Vec::new();
            let mut powers: Vec<f64> = Vec::new();
            for k in 0..l.passes {
                let pass = lowered(k);
                if !all.is_empty() {
                    powers.push(0.0);
                }
                powers.extend(std::iter::repeat_n(power, pass.len().saturating_sub(1)));
                all.extend(pass);
            }
            let bends = vec![Bend::Straight; powers.len()];
            chains.push(chain(all, bends, powers, group, top));
        } else {
            for k in 0..l.passes {
                let pass = lowered(k);
                let powers = vec![power; pass.len().saturating_sub(1)];
                let bends = vec![Bend::Straight; powers.len()];
                chains.push(chain(pass, bends, powers, group, top));
            }
        }
    }

    if let Some(p) = off_curve.first {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: dropcutter::OFF_PART,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the curves leave part `{}` along {} mm, the first at ({}, {}): the beam goes \
                 off at the part's edge and comes back where the curve meets the part again; \
                 beyond the edge nothing is burnt",
                onto.part,
                num(off_curve.along),
                num(p.x),
                num(p.y)
            ),
            at: None,
        });
    }
    if let Some(p) = gaps.first {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: dropcutter::OFF_PART,
            pointer: format!("{op}/geometry"),
            message: format!(
                "part `{}` has gaps narrower than the sample spacing {} mm under the curves at \
                 {} places, the first at ({}, {}): the beam burns across them, with nothing \
                 under the focus there",
                onto.part,
                num(spacing),
                gaps.count,
                num(p.x),
                num(p.y)
            ),
            at: None,
        });
    }
    if let (Some(p), Some(fz)) = (lifted.first, ctx.z_feed) {
        // The steepest slope that lifted the focus, and the fastest feed at which the path
        // would keep it: `SLOPE_SHARE · s / √(1 − s²) ≥ slope` for `s = FEED_MARGIN · fz / F`.
        let steep = if steepest > 0.0 {
            let t = steepest / SLOPE_SHARE;
            format!(
                ", up to {:.1}° steep; at most {} mm/min would follow it",
                m::atan(steepest) * 180.0 / m::PI,
                num(FEED_MARGIN * fz * (1.0 + t * t).sqrt() / t)
            )
        } else {
            ", on moves too short for the feed check's rounding".to_owned()
        };
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::FOCUS_SLOPE,
            pointer: format!("{op}/feeds/cut"),
            message: format!(
                "the surface under the curves rises or falls faster than the machine's Z axis \
                 ({} mm/min) follows at the beam feed {} mm/min at {} places, the first at \
                 ({}, {}){steep}: the focus is held up to {} mm above the surface there (a \
                 lower feed at the same power burns more)",
                num(fz),
                num(feed),
                lifted.count,
                num(p.x),
                num(p.y),
                num(lifted.most)
            ),
            at: None,
        });
    }
    // Beyond the tolerance the oracle blocks the program (D159): refused here, with why and
    // the ways out.
    if let Some(p) = defocused.first {
        // The cause at the first place out of focus: the Z axis there, or a step of the surface.
        let (pointer, cause) = match (first_by_slope, ctx.z_feed) {
            (true, Some(fz)) => (
                format!("{op}/feeds/cut"),
                format!(
                    "the surface rises or falls there faster than the machine's Z axis (max_feed \
                     {} mm/min) follows at the beam feed {} mm/min, so the focus is held above \
                     it; give the machine a faster Z axis, or lower the beam feed (and the power \
                     with it, for the same burn)",
                    num(fz),
                    num(feed)
                ),
            ),
            _ => (
                format!("{at_onto}/focus_tolerance"),
                "a step or ridge of the surface lies between two samples; raise the focus \
                 tolerance if the laser's depth of focus allows it, or leave that stretch out of \
                 the drawing"
                    .to_owned(),
            ),
        };
        let mut e = StrategyError::new(
            code::FOCUS_ERROR,
            pointer,
            format!(
                "operation {op}: the focus would lie more than the focus tolerance {} mm from the \
                 surface under the curves at {} places, the first at ({}, {}), up to {} mm: {cause}",
                num(tol),
                defocused.count,
                num(p.x),
                num(p.y),
                num(defocused.most)
            ),
        );
        // The first place, for a front end to show (M2l.12).
        e.details.push(crate::ErrorDetail {
            code: code::FOCUS_ERROR,
            message: format!(
                "the first place out of focus, up to {} mm from the surface",
                num(defocused.most)
            ),
            curves: Vec::new(),
            at: Some(p),
        });
        return Err(e);
    }
    Ok(Plan {
        toolpath: Toolpath {
            axis,
            chains,
            reorder: true,
            links: Vec::new(),
        },
        diagnostics,
    })
}

#[cfg(test)]
#[path = "projected_tests.rs"]
mod tests;
