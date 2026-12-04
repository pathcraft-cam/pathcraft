//! Loops made tight where the free space bulges away from them: a move between two loop vertices
//! that the part does not touch may still pass well inside the level's boundary (the chord
//! across an inside corner of a pocket, across a concave wall), and the material between stays.
//! Such a move gets a new vertex on the boundary, until every move's middle lies within
//! [`TIGHT`] of it.
//!
//! Source: the chord-height (flatness) rule of polyline approximation (L. Piegl and W. Tiller,
//! "The NURBS Book", 2nd ed., Springer 1997, §5.4.2), measured here at a move's middle towards
//! the blocked side with the vertex cutter. A sharp corner is recovered as the sharp features of
//! a contour through sampled data are: the boundary pieces on either side, extended, meet at the
//! feature (L. P. Kobbelt, M. Botsch, U. Schwanecke, H.-P. Seidel, "Feature sensitive surface
//! extraction from volume data", SIGGRAPH 2001, §4: the intersection of the tangent elements of
//! a cell's samples). Here the pieces are the loop's moves before and after the slack one. That
//! point is only a guess: the vertex is the last point free for the vertex cutter on the way
//! from the move's middle towards it (bisection, `net::bisect`), and the two moves it adds go
//! through the same interference test and subdivision as every other move (`refine`). Where the
//! neighbours give no usable point, the vertex is searched along the move's normal, which
//! halves the distance to a corner at least every second step.
//!
//! What it guarantees, for straight walls meeting at a corner of the free space with the
//! interior angle θ: a move is left alone when the vertex cutter is blocked [`TIGHT`] beside its
//! middle, so its nearer end lies within `2·TIGHT / sin θ` of the corner along the wall, and the
//! loop passes the corner within `2·TIGHT` (θ ≥ 90°) or `2·TIGHT / sin θ` (θ < 90°). A concave
//! wall of radius ρ is followed within `TIGHT` plus the sag of the final moves. A move that stays
//! slack (its new moves cannot be kept off the part, or the work's bound is reached) is
//! returned as a [`Slack`], which the plan reports.
//!
//! Tightening never changes a loop's shape in the large: the moves added between two vertices
//! keep [`CLEAR`] from the rest of the loop (beyond [`APART`] along it from their ends). Where
//! they would not, the free space beyond the move is a stretch the loop already follows (a
//! channel narrower than the net between an island and a wall, traced from one mouth and
//! reached again from the other), and the move stays as it is, a [`Slack`]. So a simple loop
//! stays simple and follows no wall twice. Where the net's contour folds back along a line (a
//! line of the net on the boundary), the fold is taken out first. Different loops of a level
//! may meet: the net splits a free space narrower than its spacing into several loops (a
//! turned slot), which tightening joins along the walls. The work is bounded per loop and per
//! move ([`MAX_ADDED_PER_MOVE`]).
//!
//! Not tightened, and no [`Slack`]: a move whose left side is open as far as the search goes
//! ([`REACH`] move lengths). The net puts a loop around every free node, so space open that far beside a move
//! holds no node: it is the space between the nodes that `narrow` finds, traces or reports.
//! Neither are moves the tool does not meet the stock on (they cut air; along the net's border
//! there is no part to follow), nor moves along the border of a finer net's mask (`narrow`),
//! which is no wall either.

use super::net::BISECT_TOL;
use super::net::PlaceError;
use super::net::bisect;
use super::net::height;
use super::rect_dist;
use super::refine::Probe;
use pathcraft_geom::Vec2;

/// A move's middle lies at most this far (mm) inside the vertex cutter's boundary, measured
/// along the move's normal.
pub(crate) const TIGHT: f64 = 0.005;
/// The boundary is searched this many move lengths from a move's middle at most.
const REACH: f64 = 4.0;
/// A corner guessed from the neighbouring moves is overshot by this (mm) to find the blocked
/// end of its search (the guess is good to a few [`BISECT_TOL`]).
const OVER: f64 = 2e-4;
/// A search that ran past a wall is shortened to the wall at most this often.
const MAX_SHORTEN: usize = 6;
/// Moves shorter than this (mm) are left alone (two vertices from the same boundary point).
const MIN_MOVE: f64 = 4.0 * BISECT_TOL;
/// Vertices added to one loop at most, per vertex it had and on top.
const MAX_ADDED_PER_VERTEX: usize = 64;
const MAX_ADDED: usize = 4096;
/// Vertices added between two of the loop's own vertices at most.
const MAX_ADDED_PER_MOVE: usize = 128;
/// The moves added keep this far (mm) from the rest of the loop.
const CLEAR: f64 = 2.0 * TIGHT;
/// The loop's moves within this length (mm) along it from the ends of a slack move are its
/// neighbours, which an acute corner brings closer than [`CLEAR`]; they are not checked against.
const APART: f64 = 8.0 * CLEAR;

/// A loop that turns back along the line it came on, to within this (mm), folds there.
const FOLD: f64 = 1e-3;

/// What a loop is tightened in.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around<'a> {
    /// Where the net the loop was traced on is real, with its spacing: a finer net of `narrow`
    /// counts everything outside its mask as blocked, and moves along that border are not
    /// tightened.
    pub border: Option<(&'a dyn Fn(Vec2) -> bool, f64)>,
}

/// A move that stays inside the level's boundary: its middle, and how far (mm) the boundary
/// lies from there at least (where the search reached it, else [`TIGHT`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slack {
    pub at: Vec2,
    pub by: f64,
}

/// Where the lines through `p0 → a` and `b1 → b`, extended beyond `a` and `b`, meet.
fn meet(p0: Vec2, a: Vec2, b: Vec2, b1: Vec2) -> Option<Vec2> {
    let (d1, d2) = (a - p0, b - b1);
    let cross = d1.x * d2.y - d1.y * d2.x;
    if cross.abs() <= 1e-9 * d1.length() * d2.length() || !cross.is_finite() {
        return None;
    }
    let w = b - a;
    let s = (w.x * d2.y - w.y * d2.x) / cross;
    let t = (w.x * d1.y - w.y * d1.x) / cross;
    let x = a + d1 * s;
    (s >= 0.0 && t >= 0.0 && x.is_finite()).then_some(x)
}

/// The distance from `p` to the move `a → b`.
fn to_move(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + d * t - p).length()
}

/// The distance between the moves `p → q` and `r → s` (0 where they cross).
fn between(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> f64 {
    let side = |a: Vec2, b: Vec2, c: Vec2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
    if side(r, s, p) * side(r, s, q) < 0.0 && side(p, q, r) * side(p, q, s) < 0.0 {
        return 0.0;
    }
    to_move(p, r, s)
        .min(to_move(q, r, s))
        .min(to_move(r, p, q))
        .min(to_move(s, p, q))
}

/// Whether the moves along `path` come within [`CLEAR`] of a move of the loop `at(0) …
/// at(m - 1)` (with `at(m - 1) = at(0)`) other than move `i` (the one `path` replaces) and its
/// neighbours within [`APART`] along the loop. NaN counts as near.
fn crowded(path: &[Vec2], at: &dyn Fn(usize) -> Option<Vec2>, m: usize, i: usize) -> bool {
    let (mut lo, mut hi) = (Vec2::new(f64::MAX, f64::MAX), Vec2::new(f64::MIN, f64::MIN));
    for p in path {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    let near = |r: Vec2, s: Vec2| {
        if r.x.max(s.x) < lo.x - CLEAR
            || r.x.min(s.x) > hi.x + CLEAR
            || r.y.max(s.y) < lo.y - CLEAR
            || r.y.min(s.y) > hi.y + CLEAR
        {
            return false;
        }
        path.windows(2).any(|w| match w {
            [p, q] => {
                let d = between(*p, *q, r, s);
                d.is_nan() || d < CLEAR
            }
            _ => false,
        })
    };
    // The loop's moves `0 … moves - 1`, move `k` from `at(k)` to `at(k + 1)`.
    let moves = m.saturating_sub(1);
    if moves < 2 {
        return false;
    }
    let mv = |k: usize| at(k).zip(at(k + 1));
    let length = |k: usize| mv(k).map_or(f64::INFINITY, |(r, s)| (s - r).length());
    // How many moves before move `i` and after it are its neighbours.
    let reach = |step: &dyn Fn(usize) -> usize| {
        let (mut k, mut n, mut run) = (i, 0usize, 0.0);
        while run < APART && n + 2 < moves {
            k = step(k);
            run += length(k);
            n += 1;
        }
        n
    };
    let back = reach(&|k| (k + moves - 1) % moves);
    let ahead = reach(&|k| (k + 1) % moves);
    (0..moves).any(|k| {
        let (b, a) = ((i + moves - k) % moves, (k + moves - i) % moves);
        if k == i || (1..=back).contains(&b) || (1..=ahead).contains(&a) {
            return false;
        }
        mv(k).is_none_or(|(r, s)| near(r, s))
    })
}

impl Probe<'_> {
    /// The closed loop `pts` (blocked side on the left, every move clear: [`Probe::refine`]'s
    /// result) with vertices added until every move the tool meets the stock on is tight (the
    /// module's note), and the moves that stay slack. Every move added passed
    /// [`Probe::split`] and keeps [`CLEAR`] from the rest of the loop; `around` says where the
    /// net is real.
    pub fn tighten(
        &self,
        pts: &[Vec2],
        limit: f64,
        around: Around,
    ) -> Result<(Vec<Vec2>, Vec<Slack>), PlaceError> {
        let budget = pts
            .len()
            .saturating_mul(MAX_ADDED_PER_VERTEX)
            .saturating_add(MAX_ADDED);
        self.tighten_within(pts, limit, budget, around)
    }

    /// [`Probe::tighten`] adding `budget` vertices at most; the slack moves beyond that are
    /// measured and returned, not tightened.
    pub(super) fn tighten_within(
        &self,
        pts: &[Vec2],
        limit: f64,
        mut budget: usize,
        around: Around,
    ) -> Result<(Vec<Vec2>, Vec<Slack>), PlaceError> {
        let pts = &self.unfold(pts, limit)?;
        let n = pts.len();
        let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
            return Ok((Vec::new(), Vec::new()));
        };
        if n < 3 {
            return Ok((pts.to_vec(), Vec::new()));
        }
        let mut slack = Vec::new();
        // Done vertices, and those still to come, the next one last (the first again at the end),
        // each with whether the loop had it (the vertices added since the last such one count
        // against `MAX_ADDED_PER_MOVE`).
        let mut out: Vec<Vec2> = Vec::with_capacity(n + 8);
        out.push(first);
        let mut todo: Vec<(Vec2, bool)> = Vec::with_capacity(n + 8);
        todo.push((first, true));
        todo.extend(pts.iter().skip(1).rev().map(|&p| (p, true)));
        let (mut steps, mut added) = (0usize, 0usize);
        while let (Some(&a), Some(&(b, own))) = (out.last(), todo.last()) {
            steps += 1;
            if steps.is_multiple_of(32) {
                self.cancel.check().map_err(|_| PlaceError::Cancelled)?;
            }
            // The vertices before `a` and after `b` (round the loop's ends).
            let before = out.len().checked_sub(2).and_then(|k| out.get(k)).copied();
            let after = todo
                .len()
                .checked_sub(2)
                .and_then(|k| todo.get(k))
                .map(|t| t.0);
            let p0 = before.unwrap_or(last);
            let b1 = after.or(out.get(1).copied()).unwrap_or(first);
            let on_border = around.border.is_some_and(|(live, h)| {
                let d = b - a;
                let len = d.length();
                len > 0.0 && !live(a + d * 0.5 + Vec2::new(-d.y, d.x) * (1.5 * h / len))
            });
            let found = if on_border {
                None
            } else {
                self.bulge(p0, a, b, b1, limit, &mut slack)?
            };
            if let Some((new, by)) = found {
                let fits =
                    new.len() <= budget && added.saturating_add(new.len()) <= MAX_ADDED_PER_MOVE;
                // The loop as it stands: `out`, then `todo` from its end.
                let (no, nt) = (out.len(), todo.len());
                let at = |k: usize| {
                    if k < no {
                        out.get(k).copied()
                    } else {
                        (nt + no)
                            .checked_sub(k + 1)
                            .and_then(|j| todo.get(j))
                            .map(|t| t.0)
                    }
                };
                let path: Vec<Vec2> = std::iter::once(a)
                    .chain(new.iter().copied())
                    .chain(std::iter::once(b))
                    .collect();
                if fits && !crowded(&path, &at, no + nt, no.saturating_sub(1)) {
                    budget -= new.len();
                    added += new.len();
                    todo.extend(new.iter().rev().map(|&p| (p, false)));
                    continue;
                }
                // Beyond the work's bound, or where the new moves would come near another
                // stretch of a loop, a slack move stays as it is.
                slack.push(Slack {
                    at: a + (b - a) * 0.5,
                    by,
                });
            }
            todo.pop();
            out.push(b);
            if own {
                added = 0;
            }
        }
        out.dedup();
        while out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        Ok((out, slack))
    }

    /// The closed loop `pts` without the vertices where it turns back along the line it came
    /// on (within [`FOLD`]), where the move that replaces the two keeps the check cutter at or
    /// below `limit`. A net's contour folds so where one of its lines lies on the boundary; the
    /// fold would follow a wall twice, and a vertex tightened beside it would come near it.
    fn unfold(&self, pts: &[Vec2], limit: f64) -> Result<Vec<Vec2>, PlaceError> {
        let mut out: Vec<Vec2> = Vec::with_capacity(pts.len());
        for (k, &v) in pts.iter().enumerate() {
            if k % 32 == 31 {
                self.cancel.check().map_err(|_| PlaceError::Cancelled)?;
            }
            while let [.., p, q] = out[..] {
                let (d1, d2) = (q - p, v - q);
                let l1 = d1.length();
                let off = (d1.x * (v - p).y - d1.y * (v - p).x).abs() / l1;
                if !(l1 > 0.0 && d1.dot(d2) < 0.0 && off <= FOLD)
                    || self.check.above_along(p, v, limit)?.is_some()
                {
                    break;
                }
                out.pop();
            }
            if out.last() != Some(&v) {
                out.push(v);
            }
        }
        Ok(out)
    }

    /// The vertices to add strictly between `a` and `b` (with the moves through them clear), if
    /// the move from `a` to `b` is slack and can be tightened, and how far (mm) the boundary
    /// lay from its middle; `p0` comes before `a` and `b1` after `b` on the loop. A slack move
    /// that cannot is pushed to `slack`.
    pub(super) fn bulge(
        &self,
        p0: Vec2,
        a: Vec2,
        b: Vec2,
        b1: Vec2,
        limit: f64,
        slack: &mut Vec<Slack>,
    ) -> Result<Option<(Vec<Vec2>, f64)>, PlaceError> {
        let d = b - a;
        let len = d.length();
        if len.is_nan() || len < MIN_MOVE {
            return Ok(None);
        }
        let mid = a + d * 0.5;
        if rect_dist(mid, self.stock.0, self.stock.1) >= self.radius {
            return Ok(None);
        }
        // The blocked side is on the left.
        let n = Vec2::new(-d.y, d.x) * (1.0 / len);
        let vertex = &self.cut.vertex;
        let near = mid + n * TIGHT;
        if height(vertex, near)? > limit {
            return Ok(None);
        }
        let reach = REACH * len;
        // Towards the corner the neighbouring moves point at, then along the normal.
        let corner = meet(p0, a, b, b1).and_then(|x| {
            let v = x - mid;
            let l = v.length();
            (v.dot(n) >= TIGHT && l <= reach).then(|| x + v * (OVER / l))
        });
        // Beyond the tool's reach of the stock nothing is looked for.
        let outside = |p: Vec2| rect_dist(p, self.stock.0, self.stock.1) > self.radius + OVER;
        let (mut by, mut walled) = (TIGHT, false);
        for (k, far) in [corner, None].into_iter().enumerate() {
            let far = match far {
                Some(far) if outside(far) => None,
                Some(far) => (height(vertex, far)? > limit).then_some(far),
                None if k == 0 => continue,
                None => {
                    // The first blocked point in doubling steps along the normal.
                    let mut found = None;
                    let mut s = 2.0 * TIGHT;
                    while found.is_none() && s <= reach.max(2.0 * TIGHT) {
                        let q = mid + n * s;
                        if outside(q) {
                            break;
                        }
                        if height(vertex, q)? > limit {
                            found = Some(q);
                        }
                        s *= 2.0;
                    }
                    found
                }
            };
            let Some(mut far) = far else {
                continue;
            };
            walled = true;
            // The last free point on the way there, with nothing of the part passed on the way.
            let mut q = None;
            for _ in 0..MAX_SHORTEN {
                let c = bisect(vertex, near, far, limit)?.0;
                match self.check.above_along(mid, c, limit)? {
                    None => {
                        q = Some(c);
                        break;
                    }
                    Some(hit) => far = mid + (c - mid) * hit.t,
                }
            }
            let Some(q) = q else {
                continue;
            };
            let gain = (q - mid).dot(n);
            by = by.max(gain);
            if gain < 0.5 * TIGHT {
                continue;
            }
            // The two moves through the new vertex, made safe like every other.
            let mut new = Vec::new();
            let safe = self.split(a, q, limit, 0, &mut new).and_then(|()| {
                new.push(q);
                self.split(q, b, limit, 0, &mut new)
            });
            match safe {
                Ok(()) => return Ok(Some((new, gain))),
                Err(PlaceError::Unresolved { .. }) => continue,
                Err(e) => return Err(e),
            }
        }
        if walled {
            slack.push(Slack { at: mid, by });
        }
        Ok(None)
    }
}
