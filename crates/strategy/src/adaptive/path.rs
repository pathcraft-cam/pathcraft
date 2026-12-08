//! Lines and arcs for the adaptive passes: points and directions along them, pieces of them,
//! distances to them, and the tool-centre zone's room for a circle.
//!
//! Source: no published algorithm; elementary geometry of the line and the circle. An arc is
//! `geom::Segment`'s (two ends and a bulge); a place on a route is its length from the start.

use super::Fail;
use crate::track::ARC_MAX_RADIUS;
use crate::track::ARC_MIN_RADIUS;
use crate::track::Bend2;
use crate::track::LINEARIZE_TOL;
use crate::track::Track;
use pathcraft_geom::GeomError;
use pathcraft_geom::MIN_SEGMENT;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;

pub(super) const TAU: f64 = 2.0 * m::PI;
/// Pieces of a route shorter than this (mm) are left out.
pub(super) const MIN_PIECE: f64 = 1e-6;
/// A circle may come this close (mm) to the zone's edge beyond touching it: the rounding of a
/// circle tangent to the edge.
const FIT_TOL: f64 = 1e-6;

/// One move with what its geometry needs: the arc's centre, radius, start angle and signed
/// sweep (`None` for a line), and its length.
#[derive(Debug, Clone, Copy)]
pub(super) struct Piece {
    pub seg: Segment,
    arc: Option<(Vec2, f64, f64, f64)>,
    pub len: f64,
}

impl Piece {
    /// `None` for a move without length or with a coordinate that is not finite.
    pub fn new(seg: Segment) -> Option<Piece> {
        if !(seg.a.is_finite() && seg.b.is_finite() && seg.bulge.is_finite()) {
            return None;
        }
        let arc = seg.arc().map(|g| {
            let r0 = seg.a - g.center;
            (g.center, g.radius, m::atan2(r0.y, r0.x), g.sweep)
        });
        let len = match arc {
            None => (seg.b - seg.a).length(),
            Some((c, r, a0, sweep)) => {
                if !(c.is_finite() && r.is_finite() && a0.is_finite() && sweep.is_finite()) {
                    return None;
                }
                r * sweep.abs()
            }
        };
        (len.is_finite() && len >= MIN_SEGMENT && (seg.b - seg.a).length() >= MIN_SEGMENT)
            .then_some(Piece { seg, arc, len })
    }

    /// The point at fraction `t` (0 the start, 1 the end).
    pub fn point(&self, t: f64) -> Vec2 {
        if t <= 0.0 {
            return self.seg.a;
        }
        if t >= 1.0 {
            return self.seg.b;
        }
        match self.arc {
            None => self.seg.a + (self.seg.b - self.seg.a) * t,
            Some((c, r, a0, sweep)) => {
                let a = a0 + sweep * t;
                c + Vec2::new(m::cos(a), m::sin(a)) * r
            }
        }
    }

    /// The unit direction of travel at fraction `t`.
    pub fn dir(&self, t: f64) -> Vec2 {
        match self.arc {
            None => (self.seg.b - self.seg.a) * (1.0 / self.len),
            Some((c, _, _, sweep)) => {
                let rad = self.point(t) - c;
                let l = rad.length();
                if l > 0.0 {
                    rad.perp() * (sweep.signum() / l)
                } else {
                    Vec2::ZERO
                }
            }
        }
    }

    /// The part from fraction `t0` to `t1`.
    pub fn sub(&self, t0: f64, t1: f64) -> Segment {
        let (a, b) = (self.point(t0), self.point(t1));
        let bulge = match self.arc {
            None => 0.0,
            Some((.., sweep)) => m::tan(sweep * (t1 - t0).clamp(0.0, 1.0) / 4.0),
        };
        Segment { a, b, bulge }
    }

    /// The distance from `p` and the fraction of the nearest point.
    pub fn nearest(&self, p: Vec2) -> (f64, f64) {
        match self.arc {
            None => {
                let d = self.seg.b - self.seg.a;
                let t = ((p - self.seg.a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
                ((p - (self.seg.a + d * t)).length(), t)
            }
            Some((c, r, a0, sweep)) => {
                let w = p - c;
                let ang = m::atan2(w.y, w.x);
                let along = if sweep > 0.0 { ang - a0 } else { a0 - ang }.rem_euclid(TAU);
                if along <= sweep.abs() {
                    ((w.length() - r).abs(), along / sweep.abs())
                } else {
                    let (da, db) = ((p - self.seg.a).length(), (p - self.seg.b).length());
                    if da <= db { (da, 0.0) } else { (db, 1.0) }
                }
            }
        }
    }

    /// The radius of an arc, `None` for a line.
    pub fn radius(&self) -> Option<f64> {
        self.arc.map(|(_, r, ..)| r)
    }
}

/// Connected moves, measured by the length from the start.
#[derive(Debug, Clone, Default)]
pub(super) struct Route {
    pub pieces: Vec<Piece>,
    /// The length before each piece, and the whole length at the end.
    cum: Vec<f64>,
}

impl Route {
    /// The moves of `segs` that have a length.
    pub fn new(segs: impl IntoIterator<Item = Segment>) -> Route {
        let pieces: Vec<Piece> = segs.into_iter().filter_map(Piece::new).collect();
        let mut cum = Vec::with_capacity(pieces.len() + 1);
        let mut acc = 0.0;
        cum.push(acc);
        for p in &pieces {
            acc += p.len;
            cum.push(acc);
        }
        Route { pieces, cum }
    }

    /// The boundary curve `pl` in its direction, or against it when `reverse`.
    pub fn of(pl: &Polyline, reverse: bool) -> Route {
        if reverse {
            Route::new(pl.reversed().segments())
        } else {
            Route::new(pl.segments())
        }
    }

    pub fn len(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The piece that holds length `s` (the one leaving a vertex; the last at the end) and the
    /// fraction there.
    fn locate(&self, s: f64) -> Option<(&Piece, f64)> {
        let n = self.pieces.len();
        let i = self
            .cum
            .partition_point(|&c| c <= s)
            .saturating_sub(1)
            .min(n.checked_sub(1)?);
        let p = self.pieces.get(i)?;
        let c0 = self.cum.get(i).copied()?;
        Some((p, ((s - c0) / p.len).clamp(0.0, 1.0)))
    }

    /// The point and the unit direction of travel at length `s`.
    pub fn at(&self, s: f64) -> Option<(Vec2, Vec2)> {
        let (p, t) = self.locate(s)?;
        Some((p.point(t), p.dir(t)))
    }

    /// The end of the piece that holds `s`, as a length (the route's length at its end).
    pub fn piece_end(&self, s: f64) -> f64 {
        let i = self.cum.partition_point(|&c| c <= s + MIN_PIECE);
        self.cum.get(i).copied().unwrap_or_else(|| self.len())
    }

    /// The moves from length `s0` to `s1`.
    pub fn sub(&self, s0: f64, s1: f64) -> Vec<Segment> {
        let mut out = Vec::new();
        if s1 - s0 < MIN_PIECE {
            return out;
        }
        for (i, p) in self.pieces.iter().enumerate() {
            let (Some(&c0), Some(&c1)) = (self.cum.get(i), self.cum.get(i + 1)) else {
                break;
            };
            if c1 <= s0 {
                continue;
            }
            if c0 >= s1 {
                break;
            }
            let (lo, hi) = (s0.max(c0), s1.min(c1));
            if hi - lo < MIN_PIECE {
                continue;
            }
            let whole = lo <= c0 && hi >= c1;
            out.push(if whole {
                p.seg
            } else {
                p.sub((lo - c0) / p.len, (hi - c0) / p.len)
            });
        }
        out
    }

    /// The distance from `p` to the route and the length of the nearest point.
    pub fn nearest(&self, p: Vec2) -> Option<(f64, f64)> {
        let mut best: Option<(f64, f64)> = None;
        for (i, piece) in self.pieces.iter().enumerate() {
            let (d, t) = piece.nearest(p);
            let s = self.cum.get(i).copied().unwrap_or(0.0) + t * piece.len;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, s));
            }
        }
        best
    }

    /// A closed route started at length `s0` instead.
    pub fn rotated(&self, s0: f64) -> Route {
        let total = self.len();
        if !(s0 > MIN_PIECE && s0 < total - MIN_PIECE) {
            return self.clone();
        }
        let mut segs = self.sub(s0, total);
        segs.extend(self.sub(0.0, s0));
        Route::new(segs)
    }

    /// The moves themselves.
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        self.pieces.iter().map(|p| p.seg)
    }

    /// The start of the longest straight move as a length, with that move's length.
    pub fn longest_line(&self) -> Option<(f64, f64)> {
        let mut best: Option<(f64, f64)> = None;
        for (i, p) in self.pieces.iter().enumerate() {
            if p.radius().is_none() && best.is_none_or(|(_, l)| p.len > l) {
                best = Some((self.cum.get(i).copied().unwrap_or(0.0), p.len));
            }
        }
        best
    }
}

/// The full circle of radius `r` through `p`, tangent there to the unit direction `d`, with its
/// centre on the left of `d` when `side` is 1 and on the right when −1: the centre and four
/// quarter arcs from `p` round to `p`, travelled along `d` at `p`.
pub(super) fn circle(p: Vec2, d: Vec2, side: f64, r: f64) -> (Vec2, [Segment; 4]) {
    let c = p + d.perp() * (side * r);
    let v0 = p - c;
    let v1 = v0.perp() * side;
    let bulge = side * (std::f64::consts::SQRT_2 - 1.0);
    let q = [c + v0, c + v1, c - v0, c - v1];
    let seg = |a: Vec2, b: Vec2| Segment { a, b, bulge };
    (
        c,
        [seg(p, q[1]), seg(q[1], q[2]), seg(q[2], q[3]), seg(q[3], p)],
    )
}

/// The disc of radius `r` around `c` as a region.
pub(super) fn disc(c: Vec2, r: f64) -> Result<Region, GeomError> {
    let e = Vec2::new(r, 0.0);
    let outline = Polyline::new(vec![Vertex::arc(c + e, 1.0), Vertex::arc(c - e, 1.0)], true)?;
    Region::new(outline, Vec::new())
}

/// The rectangle from `min` to `max` as a region.
pub(super) fn frame(min: Vec2, max: Vec2) -> Result<Region, GeomError> {
    let outline = Polyline::new(
        vec![
            Vertex::line(min),
            Vertex::line(Vec2::new(max.x, min.y)),
            Vertex::line(max),
            Vertex::line(Vec2::new(min.x, max.y)),
        ],
        true,
    )?;
    Region::new(outline, Vec::new())
}

/// The boundary moves of `regions`.
pub(super) fn boundary(regions: &[Region]) -> Vec<Piece> {
    regions
        .iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
        .flat_map(|b| b.segments())
        .filter_map(Piece::new)
        .collect()
}

/// Whether the disc of radius `r` around `p` holds none of `material`.
pub(super) fn clear_at(material: &[Region], p: Vec2, r: f64) -> bool {
    if material.iter().any(|g| g.contains(p)) {
        return false;
    }
    material.iter().all(|g| {
        let bb = g.bbox();
        if bb.min.x > p.x + r || bb.max.x < p.x - r || bb.min.y > p.y + r || bb.max.y < p.y - r {
            return true;
        }
        boundary(std::slice::from_ref(g))
            .iter()
            .all(|piece| piece.nearest(p).0 >= r - 1e-7)
    })
}

/// Where the tool centre may be: the regions of the zone and their boundary.
#[derive(Debug, Clone)]
pub(super) struct Zone {
    regions: Vec<Region>,
    edges: Vec<Piece>,
}

impl Zone {
    pub fn new(regions: &[Region]) -> Zone {
        Zone {
            regions: regions.to_vec(),
            edges: boundary(regions),
        }
    }

    /// How far `p` is from the zone's edge, negative outside the zone.
    pub fn room(&self, p: Vec2) -> f64 {
        let d = self
            .edges
            .iter()
            .map(|e| e.nearest(p).0)
            .fold(f64::INFINITY, f64::min);
        if self.regions.iter().any(|g| g.contains(p)) {
            d
        } else {
            -d
        }
    }

    /// Whether the circle of radius `r` around `c` lies in the zone (it may touch the edge).
    pub fn holds_circle(&self, c: Vec2, r: f64) -> bool {
        self.room(c) >= r - FIT_TOL
    }

    /// The largest radius up to `max` of a circle through `p` with its centre along the unit
    /// vector `n` that lies in the zone; 0 when none does.
    pub fn fit(&self, p: Vec2, n: Vec2, max: f64) -> f64 {
        if self.holds_circle(p + n * max, max) {
            return max;
        }
        let (mut lo, mut hi) = (0.0, max);
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if self.holds_circle(p + n * mid, mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Whether the moves `segs` stay in the zone, sampled every `step` mm (on its edge counts
    /// as inside).
    pub fn holds(&self, segs: &[Segment], step: f64) -> bool {
        segs.iter().filter_map(|s| Piece::new(*s)).all(|p| {
            let n = (p.len / step).ceil().clamp(1.0, 10_000.0) as usize;
            (0..=n).all(|k| self.room(p.point(k as f64 / n as f64)) >= -FIT_TOL)
        })
    }
}

/// A tool-centre path being written, with the feed scale of each of its moves.
#[derive(Debug, Clone, Default)]
pub(super) struct Out {
    pub track: Track,
    pub scales: Vec<f64>,
    /// The side of travel the walls are on (out-of-range arcs become edges that keep off it).
    pub avoid: Option<Side>,
}

impl Out {
    /// Appends the move `seg` at feed scale `scale`; at most `budget` points, what it uses is
    /// taken off.
    pub fn push(&mut self, seg: &Segment, scale: f64, budget: &mut usize) -> Result<(), Fail> {
        let before = self.track.bends.len();
        if self.track.pts.is_empty() {
            self.track = Track::at(seg.a);
        } else {
            self.track.line_to(seg.a);
        }
        match seg.arc() {
            Some(g) if (ARC_MIN_RADIUS..=ARC_MAX_RADIUS).contains(&g.radius) => {
                let n = (g.sweep.abs() / m::PI - 1e-12).ceil().max(1.0) as usize;
                if let Some(piece) = Piece::new(*seg) {
                    for k in 1..=n {
                        let q = piece.point(k as f64 / n as f64);
                        let last = self.track.last().unwrap_or(seg.a);
                        if (q - last).length() <= MIN_PIECE {
                            continue;
                        }
                        self.track.pts.push(q);
                        self.track.bends.push(Bend2::Arc {
                            center: g.center,
                            ccw: g.sweep > 0.0,
                        });
                    }
                }
            }
            Some(_) => {
                let pts = seg
                    .linearize_avoiding(LINEARIZE_TOL, *budget, self.avoid)
                    .map_err(|e| Fail::TooLarge(e.to_string()))?;
                for q in pts {
                    self.track.line_to(q);
                }
            }
            None => self.track.line_to(seg.b),
        }
        let added = self.track.bends.len().saturating_sub(before);
        self.scales.extend(std::iter::repeat_n(scale, added));
        *budget = budget.saturating_sub(added);
        if *budget == 0 {
            return Err(Fail::TooLarge(format!(
                "more than {} points",
                super::MAX_POINTS
            )));
        }
        Ok(())
    }

    /// Where the path ends.
    pub fn last(&self) -> Option<Vec2> {
        self.track.last()
    }
}
