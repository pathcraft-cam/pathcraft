//! Where the tabs of one tool-centre loop go (architecture §3, "Tabs and tab placement"): the
//! loop's barriers, its seats, and each tab placed at the rule's place or moved into a seat.
//!
//! * A turn (an arc of the loop, or a corner between its pieces) of radius R below twice the
//!   tool radius r takes wall on its inside: `R·θ − max(R − r, 0)·θ` along itself, and on
//!   either side the stretch where the tool beyond the turn cuts that wall. The stretch is
//!   measured on the loop itself: from the turn outwards, every [`STEP`] mm, the point of the
//!   wall (the path moved r to the turn's inside) is cut while some tool position beyond the
//!   turn lies closer to it than r. Between straight legs this is `max(r − R, 0)·tan(θ/2)`, the
//!   architecture's closed form, within one step. When what a turn takes is more than a
//!   quarter of the tab width, the turn with its stretches is a *barrier*.
//! * A *seat* is a stretch of the loop between barriers; on a loop several regions share, a
//!   region's seats are its runs less the barriers and less the edges where the tool does not
//!   touch its outline, so a seat never spans two runs.
//! * Tab k is centred at (k + ½)·L/n along the loop (along the region's runs, of length Lᵢ, on
//!   a shared loop). A tab whose span there lies in a seat, not before the end of the tab
//!   placed before it, stays. Any other moves to the nearest place inside a seat (backwards on
//!   ties), not before the end of the tab before it, and not so far on that the tabs after it
//!   lose their room. When none is left, the tabs do not fit: refused, except on a loop of one
//!   region without any seat as long as a tab, which keeps every tab at the rule's place.
//!
//! Source: no published algorithm; architecture §3, "Tabs and tab placement" (D47), read with
//! elementary geometry (point-segment distance).

use super::ToolLoop;
use super::Turn;
use super::closed_ring;
use super::span_on;
use pathcraft_geom::Vec2;

/// The most distance evaluations the barriers of one operation's loops may take.
pub const MAX_WORK: u64 = 1 << 30;
/// The spacing (mm) at which a turn's stretches are sampled.
pub const STEP: f64 = 0.005;
/// Lengths along the loop this close (mm) are one place: a tab exactly as long as its seat fits.
const EPS: f64 = 1e-9;

/// Why tabs could not be placed on a loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The tabs do not fit; on a shared loop, the region they do not fit for.
    NoFit(Option<usize>),
    /// The barriers need more than [`MAX_WORK`] distance evaluations.
    TooLarge,
}

/// The tab spans of one loop for a tool of radius `r`: `count` tabs of `width` per region on
/// it, in loop order.
pub fn place_on_loop(
    l: &ToolLoop,
    r: f64,
    count: u32,
    width: f64,
    work: &mut u64,
) -> Result<Vec<Vec<Vec2>>, Refused> {
    let n = l.pts.len();
    let (ring, cum) = closed_ring(&l.pts);
    let total = cum.last().copied().unwrap_or(0.0);
    let shared = l.owners.is_some();
    let owners: Vec<usize> = l.owners.clone().unwrap_or_else(|| vec![0; n]);
    let touches: Vec<bool> = l.touches.clone().unwrap_or_else(|| vec![true; n]);
    if !(total > 0.0 && width.is_finite() && width > 0.0 && r.is_finite() && r > 0.0) {
        return Err(Refused::NoFit(None));
    }
    let barriers = barriers(&ring, &cum, total, &l.turns, r, width, work)?;
    let mut regions = owners.clone();
    regions.sort_unstable();
    regions.dedup();
    let mut out: Vec<(f64, Vec<Vec2>)> = Vec::new();
    for rg in regions {
        let refuse = Refused::NoFit(shared.then_some(rg));
        // The region's runs: (start along the loop, start along the runs, length). Along the
        // runs is measured from the start of the region's first run in loop order; a run
        // through the loop's start is one run, which then comes first (lengths along the loop
        // past its end run on from `total`).
        let mut runs: Vec<(f64, f64, f64)> = Vec::new();
        let owns = |k: usize| owners.get(k) == Some(&rg);
        let mut k0 = 0usize;
        if shared && owns(0) && owns(n.saturating_sub(1)) && !(0..n).all(owns) {
            k0 = n;
            while k0 > 0 && owns(k0 - 1) {
                k0 -= 1;
            }
        }
        // The places along the loop where no tab of the region may lie: the barriers (once
        // more past the loop's end) and the region's edges where the tool does not touch its
        // outline.
        let mut blocked = barriers.clone();
        blocked.extend(barriers.iter().map(|&(a, b)| (a + total, b + total)));
        let mut li = 0.0;
        let mut prev_owned = false;
        for j in 0..n {
            let k = (k0 + j) % n;
            let past = if k0 + j >= n { total } else { 0.0 };
            let (Some(&c0), Some(&c1)) = (cum.get(k), cum.get(k + 1)) else {
                continue;
            };
            let (c0, c1) = (c0 + past, c1 + past);
            let owned = owns(k);
            if owned {
                if !prev_owned || runs.is_empty() {
                    runs.push((c0, li, 0.0));
                }
                li += c1 - c0;
                if let Some((_, r0, len)) = runs.last_mut() {
                    *len = li - *r0;
                }
                if !touches.get(k).copied().unwrap_or(true) {
                    blocked.push((c0, c1));
                }
            }
            prev_owned = owned;
        }
        let m = count.max(1);
        if width.is_nan() || width >= li / m as f64 {
            return Err(refuse);
        }
        // The seats along the runs: (start, end, along the loop − along the runs).
        let mut seats: Vec<(f64, f64, f64)> = Vec::new();
        for &(s, r0, len) in &runs {
            for (a, b) in subtract((s, s + len), &blocked) {
                seats.push((r0 + (a - s), r0 + (b - s), s - r0));
            }
        }
        let centres: Vec<f64> = (0..m).map(|k| (k as f64 + 0.5) * li / m as f64).collect();
        let placed = if seats.iter().all(|&(a, b, _)| b - a + EPS < width) {
            if shared {
                return Err(refuse);
            }
            // One region and no seat as long as a tab: every tab at the rule's place, along the
            // loop itself (one run from its start).
            centres.iter().map(|&c| (c, 0.0)).collect()
        } else {
            fit(&centres, &seats, width).ok_or(refuse)?
        };
        for (c, shift) in placed {
            let (t0, t1) = (c - width / 2.0 + shift, c + width / 2.0 + shift);
            let sp = span_through(&ring, &cum, total, t0, t1);
            out.push((t0.rem_euclid(total), sp));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(out.into_iter().map(|(_, s)| s).collect())
}

/// The path along the loop from length `t0` to `t1` (`0 ≤ t0 < t1 < 2·total`), through the
/// loop's start where it passes the end.
fn span_through(ring: &[Vec2], cum: &[f64], total: f64, t0: f64, t1: f64) -> Vec<Vec2> {
    if t1 <= total {
        span_on(ring, cum, t0.max(0.0), t1)
    } else if t0 >= total {
        span_on(ring, cum, t0 - total, t1 - total)
    } else {
        let mut sp = span_on(ring, cum, t0, total);
        sp.extend(span_on(ring, cum, 0.0, t1 - total).into_iter().skip(1));
        sp
    }
}

/// The intervals of `whole` not covered by any of `cut`.
fn subtract(whole: (f64, f64), cut: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut cs: Vec<(f64, f64)> = cut
        .iter()
        .filter(|&&(a, b)| b > whole.0 && a < whole.1)
        .copied()
        .collect();
    cs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = whole.0;
    for (a, b) in cs {
        if a > at {
            out.push((at, a.min(whole.1)));
        }
        at = at.max(b);
        if at >= whole.1 {
            break;
        }
    }
    if at < whole.1 {
        out.push((at, whole.1));
    }
    out
}

/// The tabs centred at `centres` (along the runs), each in a seat (module docs): the centre
/// each lies at and its seat's shift to the loop. `None` when they do not fit.
fn fit(centres: &[f64], seats: &[(f64, f64, f64)], w: f64) -> Option<Vec<(f64, f64)>> {
    let mut seats = seats.to_vec();
    seats.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::with_capacity(centres.len());
    let mut lo = f64::NEG_INFINITY;
    for (k, &c) in centres.iter().enumerate() {
        let rest = centres.len() - k - 1;
        let stays = seats.iter().find(|&&(a, b, _)| {
            c - w / 2.0 >= a - EPS && c + w / 2.0 <= b + EPS && c - w / 2.0 >= lo - EPS
        });
        if let Some(&(_, _, shift)) = stays {
            out.push((c, shift));
            lo = c + w / 2.0;
            continue;
        }
        // The nearest centre inside a seat, not before `lo`, leaving room for the rest;
        // backwards on ties.
        let mut best: Option<(f64, f64, f64)> = None;
        for &(a, b, shift) in &seats {
            let (x0, x1) = (a.max(lo) + w / 2.0, b - w / 2.0);
            if x0 > x1 + EPS {
                continue;
            }
            // Within this seat, the room the rest needs only shrinks as the tab moves on: the
            // farthest place that leaves it, then the nearest to the rule's place before that.
            let mut hi = x1;
            if !room(&seats, hi + w / 2.0, rest, w) {
                // Search the latest centre in [x0, x1] that leaves room (room is monotone).
                if !room(&seats, x0 + w / 2.0, rest, w) {
                    continue;
                }
                let (mut good, mut bad) = (x0, x1);
                for _ in 0..60 {
                    let mid = (good + bad) / 2.0;
                    if room(&seats, mid + w / 2.0, rest, w) {
                        good = mid;
                    } else {
                        bad = mid;
                    }
                }
                hi = good;
            }
            let x = c.clamp(x0.min(hi), hi);
            let d = (x - c).abs();
            let better = match best {
                None => true,
                Some((bd, bx, _)) => d < bd - EPS || ((d - bd).abs() <= EPS && x < bx),
            };
            if better {
                best = Some((d, x, shift));
            }
        }
        let (_, x, shift) = best?;
        out.push((x, shift));
        lo = x + w / 2.0;
    }
    Some(out)
}

/// Whether `m` tabs of width `w` fit in the seats from `from` on (packed one after another).
fn room(seats: &[(f64, f64, f64)], from: f64, mut m: usize, w: f64) -> bool {
    let mut pos = from;
    for &(a, b, _) in seats {
        if m == 0 {
            break;
        }
        let mut p = a.max(pos);
        while m > 0 && p + w <= b + EPS {
            p += w;
            m -= 1;
        }
        pos = pos.max(p.min(b));
    }
    m == 0
}

/// The barriers of a loop, as intervals along it within `0..=total` (one that runs through the
/// loop's start comes as two).
fn barriers(
    ring: &[Vec2],
    cum: &[f64],
    total: f64,
    turns: &[Turn],
    r: f64,
    width: f64,
    work: &mut u64,
) -> Result<Vec<(f64, f64)>, Refused> {
    let mut out = Vec::new();
    for t in turns {
        if t.radius.is_nan() || t.radius >= 2.0 * r {
            continue;
        }
        let along = t.radius * t.theta - (t.radius - r).max(0.0) * t.theta;
        let before = stretch(ring, cum, total, t, r, true, work)?;
        let after = stretch(ring, cum, total, t, r, false, work)?;
        if along + before + after <= width / 4.0 {
            continue;
        }
        let (a, b) = (t.s0 - before, t.s1 + after);
        if b - a >= total {
            return Ok(vec![(0.0, total)]);
        }
        let a = a.rem_euclid(total);
        let b = a + (b - (t.s0 - before));
        if b <= total {
            out.push((a, b));
        } else {
            out.push((a, total));
            out.push((0.0, b - total));
        }
    }
    Ok(out)
}

/// How far along the loop from turn `t` (before it, or after it) the wall on the turn's inside
/// is cut by tool positions on the other side of the turn (module docs).
fn stretch(
    ring: &[Vec2],
    cum: &[f64],
    total: f64,
    t: &Turn,
    r: f64,
    before: bool,
    work: &mut u64,
) -> Result<f64, Refused> {
    let dmax = (4.0 * r).min(total / 2.0);
    let mut got = 0.0;
    let mut k = 1u64;
    loop {
        let d = k as f64 * STEP;
        if d > dmax {
            break;
        }
        let s = if before { t.s0 - d } else { t.s1 + d };
        let (p, dir) = point_at(ring, cum, total, s);
        let n = if t.left {
            Vec2::new(-dir.y, dir.x)
        } else {
            Vec2::new(dir.y, -dir.x)
        };
        let wall = p + n * r;
        // The tool positions on the other side of the turn that can reach the wall point.
        let (u0, u1) = if before {
            (t.s1, t.s1 + d + 2.0 * r)
        } else {
            (t.s0 - d - 2.0 * r, t.s0)
        };
        let cut = nearest(ring, cum, total, wall, u0, u1, work)? < r - 1e-6;
        if !cut {
            break;
        }
        got = d;
        k += 1;
    }
    Ok(got)
}

/// The point at length `s` along the closed loop (taken modulo its length) and the unit
/// direction of the edge it lies on.
fn point_at(ring: &[Vec2], cum: &[f64], total: f64, s: f64) -> (Vec2, Vec2) {
    let s = s.rem_euclid(total);
    let k = cum
        .partition_point(|&c| c <= s)
        .clamp(1, cum.len().max(2) - 1);
    match (cum.get(k - 1), cum.get(k), ring.get(k - 1), ring.get(k)) {
        (Some(&c0), Some(&c1), Some(&p0), Some(&p1)) => {
            let d = p1 - p0;
            let l = d.length();
            let dir = if l > 0.0 {
                d * (1.0 / l)
            } else {
                Vec2::new(1.0, 0.0)
            };
            let t = if c1 > c0 { (s - c0) / (c1 - c0) } else { 0.0 };
            (p0 + d * t, dir)
        }
        _ => (Vec2::ZERO, Vec2::new(1.0, 0.0)),
    }
}

/// The distance from `q` to the loop between lengths `u0` and `u1` along it (taken modulo its
/// length; `u1 − u0` below the length).
fn nearest(
    ring: &[Vec2],
    cum: &[f64],
    total: f64,
    q: Vec2,
    u0: f64,
    u1: f64,
    work: &mut u64,
) -> Result<f64, Refused> {
    let span = (u1 - u0).min(total);
    let start = u0.rem_euclid(total);
    let mut best = f64::INFINITY;
    // Up to two pieces: from `start`, and past the loop's end from its start.
    let pieces = if start + span <= total {
        [(start, start + span), (0.0, 0.0)]
    } else {
        [(start, total), (0.0, start + span - total)]
    };
    for (a, b) in pieces {
        if b <= a {
            continue;
        }
        let (pa, _) = point_at(ring, cum, total, a);
        let (pb, _) = point_at(ring, cum, total, b);
        let k0 = cum.partition_point(|&c| c <= a);
        let k1 = cum.partition_point(|&c| c < b);
        // The piece's points: its ends and the loop's points between them.
        let mut prev = pa;
        for k in k0..k1 {
            let Some(&p) = ring.get(k) else { continue };
            best = best.min(seg_d(q, prev, p));
            prev = p;
            *work += 1;
        }
        best = best.min(seg_d(q, prev, pb));
        *work += 1;
        if *work > MAX_WORK {
            return Err(Refused::TooLarge);
        }
    }
    Ok(best)
}

/// The distance from `p` to the segment `a b`.
fn seg_d(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + ab * t - p).length()
}
