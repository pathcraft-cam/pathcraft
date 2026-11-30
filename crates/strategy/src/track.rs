//! Tool-centre curves with their arcs: a curve's linearisation for measuring (lengths, tab
//! positions, nearest points, crossing tests, rooms) and the exact path for cutting, on which
//! the curve's arcs stay arcs (architecture §3, "Strategy output").
//!
//! Source: no published algorithm; elementary geometry of the circle. A curve is linearised
//! segment by segment exactly as `geom::Polyline::linearize_avoiding` does it (chords where the
//! material to avoid is outside an arc, tangent polygons where it is inside), and every straight
//! edge remembers the piece of the curve it stands for: a line, or an arc that is cut as an
//! arc. A stretch of the curve between two points of the linearisation (a loop's start in the
//! middle of an edge, a tab's end) follows that edge to the nearest point where it touches the
//! arc's circle (a chord's end, a tangent edge's tangent point), runs on the exact curve from
//! there, and leaves it the same way at the far end. The edges it follows belong to the avoiding
//! linearisation, so even there the path never moves towards the material it must leave. Arcs
//! too small or too large for the posts to write as arcs (radius outside
//! [`ARC_MIN_RADIUS`, `ARC_MAX_RADIUS`]) stay linearised.

use crate::Bend;
use pathcraft_geom::Polyline;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;

/// Arcs become straight edges within this distance (mm) where they are measured or stay chords:
/// the arc tolerance of the safe common subset.
pub const LINEARIZE_TOL: f64 = 0.002;
/// Arcs with a smaller radius (mm) stay straight edges: the posts write them as chords
/// (gcode.md §1, GRBL error 33).
pub const ARC_MIN_RADIUS: f64 = 0.05;
/// Arcs with a larger radius (mm) stay straight edges (gcode.md §1).
pub const ARC_MAX_RADIUS: f64 = 5000.0;
/// A point this close (mm) to an arc's circle lies on it.
const ON_CIRCLE: f64 = 1e-9;
/// An arc move with a shorter chord (mm) and less than half a turn is straight.
const MIN_ARC_CHORD: f64 = 1e-6;
/// Points closer than this (mm) are one.
const EPS: f64 = 1e-9;
/// How many edges a stretch follows at most to reach an arc's circle (a tangent polygon needs
/// two).
const MAX_SNAP_EDGES: usize = 4;

const TAU: f64 = 2.0 * m::PI;

/// The shape of a move in the plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Bend2 {
    Straight,
    /// Counter-clockwise when `ccw`; below a full turn.
    Arc {
        center: Vec2,
        ccw: bool,
    },
}

/// A path in the plane: `bends[k]` runs from `pts[k]` to `pts[k + 1]`.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Track {
    pub pts: Vec<Vec2>,
    pub bends: Vec<Bend2>,
}

impl Track {
    pub fn at(p: Vec2) -> Track {
        Track {
            pts: vec![p],
            bends: vec![],
        }
    }

    /// Straight moves through `pts`.
    pub fn lines(pts: Vec<Vec2>) -> Track {
        let bends = vec![Bend2::Straight; pts.len().saturating_sub(1)];
        Track { pts, bends }
    }

    pub fn first(&self) -> Option<Vec2> {
        self.pts.first().copied()
    }

    pub fn last(&self) -> Option<Vec2> {
        self.pts.last().copied()
    }

    /// A straight move to `p`, unless the track ends there already.
    pub fn line_to(&mut self, p: Vec2) {
        match self.last() {
            None => self.pts.push(p),
            Some(q) if (p - q).length() <= EPS => {}
            Some(_) => {
                self.pts.push(p);
                self.bends.push(Bend2::Straight);
            }
        }
    }

    /// An arc move to `p` about `center`, turning at most `limit` radians (the arc it is part
    /// of): a turn the angles put beyond `limit` is rounding of a move that turns by nothing,
    /// so it becomes a straight move. More than half a turn is split into equal arcs, so no
    /// arc's ends coincide (which would mean a full turn).
    fn arc_to(&mut self, p: Vec2, center: Vec2, ccw: bool, limit: f64) {
        let Some(q) = self.last() else {
            self.pts.push(p);
            return;
        };
        let (r0, r1) = (q - center, p - center);
        let a0 = m::atan2(r0.y, r0.x);
        let a1 = m::atan2(r1.y, r1.x);
        let sweep = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(TAU);
        let chord = (p - q).length();
        if sweep > limit + 1e-9 || (chord <= MIN_ARC_CHORD && sweep < m::PI) {
            self.line_to(p);
            return;
        }
        let n = (sweep / m::PI - 1e-12).ceil().max(1.0) as usize;
        let sign = if ccw { 1.0 } else { -1.0 };
        let radius = r0.length();
        for k in 1..n {
            let a = a0 + sign * sweep * k as f64 / n as f64;
            self.pts
                .push(center + Vec2::new(m::cos(a), m::sin(a)) * radius);
            self.bends.push(Bend2::Arc { center, ccw });
        }
        self.pts.push(p);
        self.bends.push(Bend2::Arc { center, ccw });
    }

    /// Appends `other`, joined by a straight move when it starts elsewhere.
    pub fn append(&mut self, other: &Track) {
        let Some(f) = other.first() else { return };
        self.line_to(f);
        self.pts.extend(other.pts.iter().skip(1).copied());
        self.bends.extend(other.bends.iter().copied());
    }

    /// Whether the track ends where it starts (with a move between).
    pub fn is_closed(&self) -> bool {
        self.pts.len() > 2 && self.pts.first() == self.pts.last()
    }

    /// A closed track started at its point `k` instead.
    pub fn rotated(&self, k: usize) -> Track {
        if !self.is_closed() || k == 0 || k + 1 >= self.pts.len() {
            return self.clone();
        }
        let mut pts: Vec<Vec2> = self.pts.get(k..).unwrap_or(&[]).to_vec();
        pts.extend_from_slice(self.pts.get(1..=k).unwrap_or(&[]));
        let mut bends: Vec<Bend2> = self.bends.get(k..).unwrap_or(&[]).to_vec();
        bends.extend_from_slice(self.bends.get(..k).unwrap_or(&[]));
        Track { pts, bends }
    }

    /// The track starting with a straight move from `p`.
    pub fn entered_from(&self, p: Vec2) -> Track {
        let mut out = Track::at(p);
        out.append(self);
        out
    }

    /// The direction of travel at the start of the first move (zero without a move).
    pub fn start_direction(&self) -> Vec2 {
        match (self.pts.first(), self.pts.get(1), self.bends.first()) {
            (Some(&a), Some(&b), bend) => direction(a, b, bend.copied(), false),
            _ => Vec2::ZERO,
        }
    }

    /// The direction of travel at the end of the last move (zero without a move).
    pub fn end_direction(&self) -> Vec2 {
        let n = self.pts.len();
        let Some(k) = n.checked_sub(2) else {
            return Vec2::ZERO;
        };
        match (self.pts.get(k), self.pts.get(k + 1)) {
            (Some(&a), Some(&b)) => direction(a, b, self.bends.get(k).copied(), true),
            _ => Vec2::ZERO,
        }
    }

    /// The points at height `z` and the bends of the moves between them.
    pub fn lift(&self, z: f64) -> (Vec<Vec3>, Vec<Bend>) {
        let pts = self.pts.iter().map(|p| Vec3::new(p.x, p.y, z)).collect();
        let bends = self
            .bends
            .iter()
            .map(|b| match *b {
                Bend2::Straight => Bend::Straight,
                Bend2::Arc { center, ccw } => Bend::Arc {
                    center: Vec3::new(center.x, center.y, z),
                    ccw,
                },
            })
            .collect();
        (pts, bends)
    }
}

/// The direction of travel of the move from `a` to `b` at its start or end.
fn direction(a: Vec2, b: Vec2, bend: Option<Bend2>, at_end: bool) -> Vec2 {
    match bend {
        Some(Bend2::Arc { center, ccw }) => {
            let r = if at_end { b } else { a } - center;
            if ccw { r.perp() } else { -r.perp() }
        }
        _ => b - a,
    }
}

/// A piece of the exact curve: a line, or an arc cut as an arc.
#[derive(Debug, Clone, Copy)]
enum Piece {
    Line {
        b: Vec2,
    },
    Arc {
        b: Vec2,
        center: Vec2,
        radius: f64,
        ccw: bool,
        /// The arc's turn (rad, above 0).
        sweep: f64,
    },
}

/// A place on a curve's linearisation: the point, the edge it lies on and, on a closed curve,
/// how many times the place has gone round (a stretch may run past the end of a loop).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Loc {
    pub p: Vec2,
    pub edge: usize,
    pub round: i64,
}

/// A tool-centre curve: its linearisation (`lin`, a closed curve repeating its first point at
/// the end) and, for each edge, the piece of the exact curve it stands for.
#[derive(Debug, Clone)]
pub(crate) struct Traced {
    pub lin: Vec<Vec2>,
    pub closed: bool,
    /// Length along `lin` at every point.
    pub cum: Vec<f64>,
    /// Per edge: its piece.
    tag: Vec<usize>,
    /// Per edge: the count of pieces before it along the curve; the two halves of a loop's
    /// first piece (a loop may start inside a piece) count as one.
    unrolled: Vec<i64>,
    /// Pieces per round of a closed curve.
    per_round: i64,
    pieces: Vec<Piece>,
}

impl Traced {
    /// The curve `pl` (already in the direction of travel), linearised within [`LINEARIZE_TOL`]
    /// avoiding `avoid` (`geom::Polyline::linearize_avoiding`). A closed curve starts in the
    /// middle of its longest edge (the first on ties) when `from_longest`, else on its first
    /// vertex. At most `budget` points; what it uses is taken off.
    pub fn new(
        pl: &Polyline,
        avoid: Option<Side>,
        from_longest: bool,
        budget: &mut usize,
    ) -> Result<Traced, String> {
        let mut lin: Vec<Vec2> = pl.vertices().first().map(|v| v.p).into_iter().collect();
        let mut tag: Vec<usize> = Vec::new();
        let mut pieces: Vec<Piece> = Vec::new();
        for s in pl.segments() {
            let left = budget.saturating_sub(lin.len());
            let pts = s
                .linearize_avoiding(LINEARIZE_TOL, left, avoid)
                .map_err(|e| e.to_string())?;
            match s.arc() {
                Some(g) if (ARC_MIN_RADIUS..=ARC_MAX_RADIUS).contains(&g.radius) => {
                    tag.extend(std::iter::repeat_n(pieces.len(), pts.len()));
                    pieces.push(Piece::Arc {
                        b: s.b,
                        center: g.center,
                        radius: g.radius,
                        ccw: g.sweep > 0.0,
                        sweep: g.sweep.abs(),
                    });
                }
                _ => {
                    for &b in &pts {
                        tag.push(pieces.len());
                        pieces.push(Piece::Line { b });
                    }
                }
            }
            lin.extend(pts);
        }
        let closed = pl.is_closed();
        if closed {
            lin.pop(); // the first vertex again
            let n = lin.len();
            let len = |k: usize| match (lin.get(k), lin.get((k + 1) % n)) {
                (Some(a), Some(b)) => (*b - *a).length(),
                _ => 0.0,
            };
            let l = if from_longest {
                (0..n)
                    .max_by(|&i, &j| len(i).total_cmp(&len(j)).then(j.cmp(&i)))
                    .unwrap_or(0)
            } else {
                0
            };
            let (Some(&a), Some(&b)) = (lin.get(l), lin.get((l + 1) % n)) else {
                return Err("a closed curve without edges".to_owned());
            };
            // From the middle of edge l round to it, or from the first vertex round to it.
            let mut ring = Vec::with_capacity(n + 2);
            let mut tags = Vec::with_capacity(n + 1);
            if from_longest {
                ring.push((a + b) * 0.5);
                for k in 1..=n {
                    ring.extend(lin.get((l + k) % n).copied());
                    tags.extend(tag.get((l + k - 1) % n).copied());
                }
                ring.push((a + b) * 0.5);
                tags.extend(tag.get(l).copied());
            } else {
                ring.extend(lin.iter().copied());
                ring.push(a);
                tags = tag;
            }
            lin = ring;
            tag = tags;
        }
        *budget = budget.saturating_sub(lin.len());
        let mut unrolled = Vec::with_capacity(tag.len());
        let mut u = 0i64;
        for (k, t) in tag.iter().enumerate() {
            if k > 0 && tag.get(k - 1) != Some(t) {
                u += 1;
            }
            unrolled.push(u);
        }
        let per_round = if closed && tag.first() == tag.last() {
            u
        } else {
            u + 1
        };
        let mut cum = Vec::with_capacity(lin.len());
        let mut acc = 0.0;
        let mut prev = lin.first().copied();
        for p in &lin {
            if let Some(q) = prev {
                acc += (*p - q).length();
            }
            cum.push(acc);
            prev = Some(*p);
        }
        if tag.len() + 1 != lin.len() || per_round < 1 {
            return Err("a curve without edges".to_owned());
        }
        Ok(Traced {
            lin,
            closed,
            cum,
            tag,
            unrolled,
            per_round,
            pieces,
        })
    }

    pub fn length(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    /// The edges of the linearisation.
    pub fn edges(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        self.lin
            .windows(2)
            .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
    }

    /// The arc that edge `edge` of the linearisation stands for: its centre, its radius and
    /// whether it runs counter-clockwise (its centre is then on the left of the travel).
    /// `None` on a line, and on an arc too small or too large to be cut as one.
    pub fn arc_at(&self, edge: usize) -> Option<(Vec2, f64, bool)> {
        match self.tag.get(edge).and_then(|&t| self.pieces.get(t)) {
            Some(&Piece::Arc {
                center,
                radius,
                ccw,
                ..
            }) => Some((center, radius, ccw)),
            _ => None,
        }
    }

    /// The piece of the curve that edge `edge` stands for, as a number: the edges of one arc
    /// share theirs, every straight edge has its own.
    pub fn piece_at(&self, edge: usize) -> Option<usize> {
        self.tag.get(edge).copied()
    }

    fn edge_count(&self) -> usize {
        self.tag.len()
    }

    /// The place at length `s` along the linearisation; on a closed curve `s` may lie beyond
    /// its length (it wraps), otherwise it is clamped.
    pub fn locate(&self, s: f64) -> Loc {
        let total = self.length();
        let (s, round) = if self.closed && total > 0.0 {
            let r = s.rem_euclid(total);
            (r, ((s - r) / total).round() as i64)
        } else {
            (s.clamp(0.0, total), 0)
        };
        let k = self.cum.partition_point(|&c| c < s).max(1);
        match (
            self.cum.get(k - 1),
            self.cum.get(k),
            self.lin.get(k - 1),
            self.lin.get(k),
        ) {
            (Some(&c0), Some(&c1), Some(&p0), Some(&p1)) => {
                let t = if c1 > c0 { (s - c0) / (c1 - c0) } else { 0.0 };
                Loc {
                    p: p0 + (p1 - p0) * t,
                    edge: k - 1,
                    round,
                }
            }
            _ => self.end(),
        }
    }

    /// The start of the curve.
    pub fn start(&self) -> Loc {
        Loc {
            p: self.lin.first().copied().unwrap_or(Vec2::ZERO),
            edge: 0,
            round: 0,
        }
    }

    /// The end of the curve (a closed curve's end is its start, one round on).
    pub fn end(&self) -> Loc {
        Loc {
            p: self.lin.last().copied().unwrap_or(Vec2::ZERO),
            edge: self.edge_count().saturating_sub(1),
            round: 0,
        }
    }

    /// The whole curve, from its start to its end.
    pub fn whole(&self) -> Track {
        self.stretch(self.start(), self.end())
    }

    /// The whole closed curve started at `p` on edge `edge`, round to `p` again.
    pub fn round_from(&self, p: Vec2, edge: usize) -> Track {
        let from = Loc { p, edge, round: 0 };
        let to = Loc { p, edge, round: 1 };
        self.stretch(from, to)
    }

    /// The piece count of a place, counted along the curve (and its rounds).
    fn unrolled_at(&self, l: Loc) -> i64 {
        self.unrolled.get(l.edge).copied().unwrap_or(0) + l.round * self.per_round
    }

    /// The piece of an unrolled count.
    fn piece(&self, u: i64) -> Option<Piece> {
        let base = self
            .unrolled
            .partition_point(|&x| x < u.rem_euclid(self.per_round));
        let t = *self.tag.get(base)?;
        self.pieces.get(t).copied()
    }

    /// The edge after (or before) `l`'s, with its round.
    fn step(&self, edge: usize, round: i64, forward: bool) -> Option<(usize, i64)> {
        let n = self.edge_count();
        if forward {
            if edge + 1 < n {
                Some((edge + 1, round))
            } else if self.closed {
                Some((0, round + 1))
            } else {
                None
            }
        } else if edge > 0 {
            Some((edge - 1, round))
        } else if self.closed {
            Some((n.checked_sub(1)?, round - 1))
        } else {
            None
        }
    }

    /// From `l` along the linearisation to the nearest point (ahead when `forward`, else
    /// behind) where it touches the circle of `l`'s arc: the points on the way, the last of
    /// them on the circle. Empty when `l` is on the exact curve already.
    fn snap(&self, l: Loc, forward: bool) -> Option<Vec<Vec2>> {
        let u = self.unrolled_at(l);
        let Some(Piece::Arc { center, radius, .. }) = self.piece(u) else {
            return Some(vec![]);
        };
        let on = |q: Vec2| ((q - center).length() - radius).abs() <= ON_CIRCLE;
        if on(l.p) {
            return Some(vec![]);
        }
        let mut out = Vec::new();
        let (mut edge, mut round, mut from) = (l.edge, l.round, l.p);
        for _ in 0..MAX_SNAP_EDGES {
            let (Some(&a), Some(&b)) = (self.lin.get(edge), self.lin.get(edge + 1)) else {
                return None;
            };
            let (start, end) = if forward { (a, b) } else { (b, a) };
            let d = end - start;
            let dd = d.dot(d);
            if dd > 0.0 {
                // The tangent point of a tangent edge, if it lies ahead.
                let t = (center - start).dot(d) / dd;
                let f = start + d * t;
                if t > 0.0 && t < 1.0 && (f - from).dot(d) > 0.0 && on(f) {
                    out.push(f);
                    return Some(out);
                }
            }
            out.push(end);
            if on(end) {
                return Some(out);
            }
            let (e, r) = self.step(edge, round, forward)?;
            if self.unrolled_at(Loc {
                p: end,
                edge: e,
                round: r,
            }) != u
            {
                return None;
            }
            (edge, round, from) = (e, r, end);
        }
        None
    }

    /// The linearisation from `from` to `to`, as straight moves.
    fn straight(&self, from: Loc, to: Loc) -> Track {
        let n = self.edge_count() as i64;
        let g0 = from.edge as i64 + from.round * n;
        let g1 = to.edge as i64 + to.round * n;
        let mut out = Track::at(from.p);
        let mut g = g0;
        while g < g1 {
            let e = g.rem_euclid(n.max(1)) as usize;
            if let Some(&q) = self.lin.get(e + 1) {
                out.line_to(q);
            }
            g += 1;
        }
        out.line_to(to.p);
        out
    }

    /// The exact curve from `from` to `to` (`to` not before `from`, less than a round on
    /// past the curve's start), with its arcs: along the linearisation to the first point on
    /// the exact curve, on it, and along the linearisation again at the end. Falls back to the
    /// linearisation where the two ends meet inside one arc.
    pub fn stretch(&self, from: Loc, to: Loc) -> Track {
        let fallback = || self.straight(from, to);
        let (Some(ahead), Some(behind)) = (self.snap(from, true), self.snap(to, false)) else {
            return fallback();
        };
        let u0 = self.unrolled_at(from);
        let u1 = self.unrolled_at(to);
        if u1 < u0 || u1 - u0 > 2 * self.per_round {
            return fallback();
        }
        let p0 = ahead.last().copied().unwrap_or(from.p);
        let p1 = behind.last().copied().unwrap_or(to.p);
        let mut out = Track::at(from.p);
        for &q in &ahead {
            out.line_to(q);
        }
        let go = |out: &mut Track, piece: Piece, target: Vec2| match piece {
            Piece::Line { .. } => out.line_to(target),
            Piece::Arc {
                center, ccw, sweep, ..
            } => out.arc_to(target, center, ccw, sweep),
        };
        if u0 == u1 {
            let Some(piece) = self.piece(u0) else {
                return fallback();
            };
            // Both ends inside one piece: p1 must not lie before p0.
            let ok = match piece {
                Piece::Line { .. } => {
                    let d = to.p - from.p;
                    (p1 - p0).dot(d) >= -EPS
                }
                Piece::Arc {
                    center, ccw, sweep, ..
                } => {
                    let (r0, r1) = (p0 - center, p1 - center);
                    let turn = if ccw {
                        m::atan2(r1.y, r1.x) - m::atan2(r0.y, r0.x)
                    } else {
                        m::atan2(r0.y, r0.x) - m::atan2(r1.y, r1.x)
                    }
                    .rem_euclid(TAU);
                    turn <= sweep + 1e-9 || (p1 - p0).length() <= EPS
                }
            };
            if !ok {
                return fallback();
            }
            go(&mut out, piece, p1);
        } else {
            for u in u0..u1 {
                let Some(piece) = self.piece(u) else {
                    return fallback();
                };
                let end = match piece {
                    Piece::Line { b } | Piece::Arc { b, .. } => b,
                };
                go(&mut out, piece, end);
            }
            let Some(piece) = self.piece(u1) else {
                return fallback();
            };
            go(&mut out, piece, p1);
        }
        for &q in behind.iter().rev().skip(1) {
            out.line_to(q);
        }
        out.line_to(to.p);
        out
    }
}

#[cfg(test)]
mod tests;
