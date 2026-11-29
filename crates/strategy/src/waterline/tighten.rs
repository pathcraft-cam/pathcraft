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
//! Not tightened, and no [`Slack`]: a move whose left side is open as far as the search goes
//! ([`REACH`] move lengths). The net puts a loop around every free node, so space open that far beside a move
//! holds no node: it is the space between the nodes that `narrow` finds, traces or reports.
//! Neither are moves the tool does not meet the stock on (they cut air; along the net's border
//! there is no part to follow).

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

/// A move that stays inside the level's boundary: its middle, and how far (mm) the boundary
/// lies from there.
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

impl Probe<'_> {
    /// The closed loop `pts` (blocked side on the left, every move clear: [`Probe::refine`]'s
    /// result) with vertices added until every move the tool meets the stock on is tight (the
    /// module's note), and the moves that stay slack. Every move added passed
    /// [`Probe::split`].
    pub fn tighten(&self, pts: &[Vec2], limit: f64) -> Result<(Vec<Vec2>, Vec<Slack>), PlaceError> {
        let budget = pts
            .len()
            .saturating_mul(MAX_ADDED_PER_VERTEX)
            .saturating_add(MAX_ADDED);
        self.tighten_within(pts, limit, budget)
    }

    /// [`Probe::tighten`] adding `budget` vertices at most; the slack moves beyond that are
    /// measured and returned, not tightened.
    pub(super) fn tighten_within(
        &self,
        pts: &[Vec2],
        limit: f64,
        mut budget: usize,
    ) -> Result<(Vec<Vec2>, Vec<Slack>), PlaceError> {
        let n = pts.len();
        let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
            return Ok((Vec::new(), Vec::new()));
        };
        if n < 3 {
            return Ok((pts.to_vec(), Vec::new()));
        }
        let mut slack = Vec::new();
        // Done vertices, and those still to come, the next one last (the first again at the end).
        let mut out: Vec<Vec2> = Vec::with_capacity(n + 8);
        out.push(first);
        let mut todo: Vec<Vec2> = Vec::with_capacity(n + 8);
        todo.push(first);
        todo.extend(pts.iter().skip(1).rev().copied());
        let mut steps = 0usize;
        while let (Some(&a), Some(&b)) = (out.last(), todo.last()) {
            steps += 1;
            if steps.is_multiple_of(32) {
                self.cancel.check().map_err(|_| PlaceError::Cancelled)?;
            }
            // The vertices before `a` and after `b` (round the loop's ends).
            let before = out.len().checked_sub(2).and_then(|k| out.get(k)).copied();
            let after = todo.len().checked_sub(2).and_then(|k| todo.get(k)).copied();
            let p0 = before.unwrap_or(last);
            let b1 = after.or(out.get(1).copied()).unwrap_or(first);
            match self.bulge(p0, a, b, b1, limit, &mut slack)? {
                Some((new, _)) if new.len() <= budget => {
                    budget -= new.len();
                    todo.extend(new.iter().rev());
                }
                found => {
                    // Beyond the work's bound a slack move stays as it is.
                    if let Some((_, by)) = found {
                        slack.push(Slack {
                            at: a + (b - a) * 0.5,
                            by,
                        });
                    }
                    todo.pop();
                    out.push(b);
                }
            }
        }
        out.dedup();
        while out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        Ok((out, slack))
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
