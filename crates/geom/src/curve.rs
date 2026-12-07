//! Planar polylines with arcs, and regions with holes.
//!
//! Source: the bulge representation of arc segments, bulge = tan(θ/4) with θ the signed sweep
//! (counter-clockwise positive), as in the AutoCAD DXF Reference (`LWPOLYLINE` group code 42).
//! Circular-segment area and chord geometry from elementary analytic geometry: for chord length
//! d and bulge b, radius r = d(1 + b²)/(4|b|), sagitta s = |b|·d/2, segment area
//! r²/2·(θ − sin θ). Point containment is the crossing-number test (Haines, "Point in Polygon
//! Strategies", Graphics Gems IV, 1994) with its half-open rule for edge endpoints; arcs are cut
//! at their top and bottom points into pieces monotone in y, each of which crosses a horizontal
//! ray at most once, so the same rule applies to them.

use std::fmt;

use crate::Aabb2;
use crate::Vec2;
use crate::m;

/// Segments shorter than this are rejected: no direction, no arc centre.
pub const MIN_SEGMENT: f64 = 1e-9;

/// Why a curve or region was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum GeomError {
    /// A polyline needs at least 2 vertices; a closed one at least 2 with an arc, or 3.
    TooFewVertices,
    /// A coordinate or bulge at this vertex is NaN or infinite.
    NonFinite { vertex: usize },
    /// The segment starting at this vertex is shorter than [`MIN_SEGMENT`].
    ZeroLength { vertex: usize },
    /// A region boundary must be closed.
    NotClosed,
    /// A region boundary encloses no area.
    ZeroArea,
    /// Linearising would need more points than the caller allows.
    TooManyPoints { limit: usize },
    /// A tolerance must be finite and positive (an offset distance finite).
    BadTolerance,
    /// The work would exceed this limit (offset segments or intersections).
    TooComplex { limit: usize },
    /// Offsetting could not close a curve near this point (a numerical failure; never a
    /// silently wrong result).
    OffsetFailed { at: Vec2 },
    /// Two curves (or one curve with itself, when equal) cross or touch at this point.
    Crossing {
        first: usize,
        second: usize,
        at: Vec2,
    },
    /// This curve encloses no area.
    Degenerate { curve: usize },
    /// Splitting the plane into faces, or a face into triangles, failed near this point (a
    /// numerical failure on near-degenerate input; never a silently wrong result).
    Planar { at: Vec2 },
    /// A boolean operation could not join the boundary pieces near this point into closed
    /// curves (a numerical failure on near-degenerate input; never a silently wrong result).
    BooleanFailed { at: Vec2 },
}

impl fmt::Display for GeomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeomError::TooFewVertices => write!(f, "too few vertices"),
            GeomError::NonFinite { vertex } => {
                write!(f, "vertex {vertex} has a non-finite coordinate or bulge")
            }
            GeomError::ZeroLength { vertex } => {
                write!(f, "the segment from vertex {vertex} has zero length")
            }
            GeomError::NotClosed => write!(f, "the boundary is not closed"),
            GeomError::ZeroArea => write!(f, "the boundary encloses no area"),
            GeomError::TooManyPoints { limit } => {
                write!(f, "linearising needs more than {limit} points")
            }
            GeomError::BadTolerance => write!(f, "the tolerance must be finite and positive"),
            GeomError::TooComplex { limit } => {
                write!(f, "the geometry needs more than {limit} pieces")
            }
            GeomError::OffsetFailed { at } => {
                write!(f, "offsetting failed to close a curve near {at}")
            }
            GeomError::Crossing { first, second, at } if first == second => {
                write!(f, "curve {first} crosses or touches itself at {at}")
            }
            GeomError::Crossing { first, second, at } => {
                write!(f, "curves {first} and {second} cross or touch at {at}")
            }
            GeomError::Degenerate { curve } => write!(f, "curve {curve} encloses no area"),
            GeomError::Planar { at } => {
                write!(f, "splitting the plane into faces failed near {at}")
            }
            GeomError::BooleanFailed { at } => {
                write!(
                    f,
                    "a boolean operation failed to close a boundary near {at}"
                )
            }
        }
    }
}

impl std::error::Error for GeomError {}

/// A side of the direction of travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A polyline vertex. `bulge` describes the segment from this vertex to the next:
/// 0 is a straight line, otherwise tan(θ/4) of the arc's signed sweep θ (positive
/// counter-clockwise; 1 is a half circle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub p: Vec2,
    pub bulge: f64,
}

impl Vertex {
    pub const fn line(p: Vec2) -> Self {
        Vertex { p, bulge: 0.0 }
    }

    pub const fn arc(p: Vec2, bulge: f64) -> Self {
        Vertex { p, bulge }
    }
}

/// The circle an arc segment lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcGeom {
    pub center: Vec2,
    pub radius: f64,
    /// Signed sweep in radians, counter-clockwise positive, |sweep| < 2π.
    pub sweep: f64,
}

/// One segment of a polyline: a line when `bulge == 0`, else an arc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub a: Vec2,
    pub b: Vec2,
    pub bulge: f64,
}

impl Segment {
    pub fn is_arc(&self) -> bool {
        self.bulge != 0.0
    }

    /// Centre, radius and sweep; `None` for a line.
    pub fn arc(&self) -> Option<ArcGeom> {
        let (center, radius) = self.circle()?;
        Some(self.arc_on(center, radius))
    }

    /// Centre and radius of the arc's circle, without the sweep (an arctangent); `None` for a
    /// line. [`Segment::arc`] takes them from here, so both give the same values.
    fn circle(&self) -> Option<(Vec2, f64)> {
        let bu = self.bulge;
        if bu == 0.0 {
            return None;
        }
        let c = self.b - self.a;
        let d = c.length();
        let mid = (self.a + self.b) * 0.5;
        Some((
            mid + c.perp() * ((1.0 - bu * bu) / (4.0 * bu)),
            d * (1.0 + bu * bu) / (4.0 * bu.abs()),
        ))
    }

    /// The arc on the circle [`Segment::circle`] gave.
    fn arc_on(&self, center: Vec2, radius: f64) -> ArcGeom {
        ArcGeom {
            center,
            radius,
            sweep: 4.0 * m::atan(self.bulge),
        }
    }

    pub fn length(&self) -> f64 {
        match self.arc() {
            None => (self.b - self.a).length(),
            Some(g) => g.radius * g.sweep.abs(),
        }
    }

    /// True when `q`, a point on the segment's circle, lies on the arc: the counter-clockwise
    /// arc from `a` to `b` is the part of the circle right of the directed chord, a clockwise
    /// one the part left of it.
    fn arc_side(&self, q: Vec2) -> f64 {
        let s = (self.b - self.a).cross(q - self.a);
        if self.bulge > 0.0 { -s } else { s }
    }

    /// This segment's term of the signed area of a closed curve: the shoelace term of the chord
    /// plus the signed area between chord and arc.
    pub(crate) fn area_term(&self) -> f64 {
        let chord = 0.5 * self.a.cross(self.b);
        let Some(g) = self.arc() else {
            return chord;
        };
        let t = g.sweep;
        // θ − sin θ cancels badly for small sweeps; its Taylor series converges fast there.
        let t_minus_sin = if t.abs() < 1e-2 {
            let t3 = t * t * t;
            t3 / 6.0 - t3 * t * t / 120.0 + t3 * t3 * t / 5040.0
        } else {
            t - m::sin(t)
        };
        chord + 0.5 * g.radius * g.radius * t_minus_sin
    }

    /// Extend `bb` by the segment, including the arc's extreme points.
    fn extend_box(&self, bb: &mut Aabb2) {
        bb.add(self.a);
        bb.add(self.b);
        if let Some(g) = self.arc() {
            for dir in [
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(-1.0, 0.0),
                Vec2::new(0.0, -1.0),
            ] {
                let q = g.center + dir * g.radius;
                if self.arc_side(q) > 0.0 {
                    bb.add(q);
                }
            }
        }
    }

    /// True when the ray from `p` towards +x crosses the segment an odd number of times, with
    /// the half-open endpoint rule (an endpoint counts when it lies strictly above `p`).
    fn crosses_ray(&self, p: Vec2) -> bool {
        let mut odd = false;
        self.row_crossings(p.y, |x| odd ^= x > p.x);
        odd
    }

    /// Calls `f` with the x of every crossing of the horizontal line at height `y` that the
    /// half-open rule counts: the ray from (x₀, y) towards +x crosses the segment an odd number
    /// of times exactly when an odd number of these are greater than x₀.
    ///
    /// An arc is cut at its circle's top and bottom points into pieces monotone in y, so every
    /// piece ends at two of these four points: the arc's ends and the circle's top and bottom.
    /// When all four lie above the line, or all on or below it, no piece straddles it, and the
    /// arc is passed over before its sweep and start angle (arctangents) are computed. The four
    /// heights are the ones the cut uses, computed the same way, so this changes no result.
    fn row_crossings(&self, y: f64, f: impl FnMut(f64)) {
        let Some((center, radius)) = self.circle() else {
            self.arc_or_line_crossings(None, y, f);
            return;
        };
        let heights = [self.a.y, self.b.y, center.y + radius, center.y - radius];
        if heights.iter().all(|&h| h > y) || heights.iter().all(|&h| h <= y) {
            return;
        }
        self.arc_or_line_crossings(Some(self.arc_on(center, radius)), y, f);
    }

    /// [`Segment::row_crossings`] without the height check; `g` is the segment's arc, `None`
    /// for a line.
    fn arc_or_line_crossings(&self, g: Option<ArcGeom>, y: f64, mut f: impl FnMut(f64)) {
        let Some(g) = g else {
            if let Some(x) = crossing(self.a, self.b, y, |y| {
                self.a.x + (y - self.a.y) / (self.b.y - self.a.y) * (self.b.x - self.a.x)
            }) {
                f(x);
            }
            return;
        };
        // Break points: the arc's top and bottom points, in traversal order.
        let r0 = self.a - g.center;
        let start = m::atan2(r0.y, r0.x);
        let mut breaks: Vec<(f64, Vec2)> = [(m::PI / 2.0, 1.0), (-m::PI / 2.0, -1.0)]
            .into_iter()
            .filter_map(|(angle, dy)| {
                let turn = 2.0 * m::PI;
                let along = if g.sweep > 0.0 {
                    angle - start
                } else {
                    start - angle
                };
                let along = along.rem_euclid(turn);
                (along > 0.0 && along < g.sweep.abs())
                    .then(|| (along, g.center + Vec2::new(0.0, dy * g.radius)))
            })
            .collect();
        breaks.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut u = self.a;
        for w in breaks.iter().map(|b| b.1).chain([self.b]) {
            // Counter-clockwise, y rises on the right half of the circle and falls on the left.
            let right = (w.y > u.y) == (g.sweep > 0.0);
            if let Some(x) = crossing(u, w, y, |y| {
                let dy = y - g.center.y;
                let dx = (g.radius * g.radius - dy * dy).max(0.0).sqrt();
                if right {
                    g.center.x + dx
                } else {
                    g.center.x - dx
                }
            }) {
                f(x);
            }
            u = w;
        }
    }

    /// The points [`Polyline::linearize_avoiding`] puts in for this segment: from (excluding) `a`
    /// to (including) `b`, at most `limit` of them, computed exactly as there, so a caller that
    /// linearises segment by segment gets the polyline's points and knows which segment each
    /// straight edge stands for.
    pub fn linearize_avoiding(
        &self,
        tol: f64,
        limit: usize,
        avoid: Option<Side>,
    ) -> Result<Vec<Vec2>, GeomError> {
        if !(tol.is_finite() && tol > 0.0) {
            return Err(GeomError::BadTolerance);
        }
        let mut out = Vec::new();
        self.push_points(tol, &mut out, limit, avoid)?;
        Ok(out)
    }

    /// Points from (excluding) `a` to (including) `b`, with every chord within `tol` of the arc.
    /// When `avoid` names the side of travel the centre lies on, the arc is replaced by a
    /// circumscribed polygon instead (edges tangent to the arc, vertices outside it), so no
    /// point comes closer to the centre than the radius; otherwise by inscribed chords.
    fn push_points(
        &self,
        tol: f64,
        out: &mut Vec<Vec2>,
        limit: usize,
        avoid: Option<Side>,
    ) -> Result<(), GeomError> {
        let Some(g) = self.arc() else {
            if out.len() >= limit {
                return Err(GeomError::TooManyPoints { limit });
            }
            out.push(self.b);
            return Ok(());
        };
        // Counter-clockwise arcs have their centre on the left of the travel.
        let centre_side = if g.sweep > 0.0 {
            Side::Left
        } else {
            Side::Right
        };
        let outside = avoid == Some(centre_side);
        // Largest step with the deviation within tol, at most a quarter turn: the sagitta
        // r(1 − cos(φ/2)) for chords, r(1/cos(φ/2) − 1) for tangents.
        let step = if tol >= g.radius {
            m::PI / 2.0
        } else if outside {
            (2.0 * m::acos(g.radius / (g.radius + tol))).min(m::PI / 2.0)
        } else {
            (2.0 * m::acos(1.0 - tol / g.radius)).min(m::PI / 2.0)
        };
        let n = (g.sweep.abs() / step).ceil();
        if !(n >= 1.0 && n <= limit as f64) {
            return Err(GeomError::TooManyPoints { limit });
        }
        let n = n as usize;
        let needed = if outside { n + 1 } else { n };
        if out.len().saturating_add(needed) > limit {
            return Err(GeomError::TooManyPoints { limit });
        }
        let r0 = self.a - g.center;
        let start = m::atan2(r0.y, r0.x);
        let phi = g.sweep / n as f64;
        if outside {
            // Tangents at the n + 1 points meet halfway between them, at r / cos(φ/2).
            let r_out = g.radius / m::cos(phi / 2.0);
            for k in 0..n {
                let t = start + phi * (k as f64 + 0.5);
                out.push(g.center + Vec2::new(m::cos(t), m::sin(t)) * r_out);
            }
        } else {
            for k in 1..n {
                let t = start + phi * k as f64;
                out.push(g.center + Vec2::new(m::cos(t), m::sin(t)) * g.radius);
            }
        }
        out.push(self.b);
        Ok(())
    }
}

/// The half-open crossing rule for a piece from `u` to `w` that is monotone in y: where the
/// horizontal line at height `y` crosses it, if it does. `x_at` gives the piece's x at a height
/// strictly between the endpoints'.
fn crossing(u: Vec2, w: Vec2, y: f64, x_at: impl Fn(f64) -> f64) -> Option<f64> {
    ((u.y > y) != (w.y > y)).then(|| x_at(y))
}

/// An open or closed sequence of line and arc segments.
#[derive(Debug, Clone, PartialEq)]
pub struct Polyline {
    vertices: Vec<Vertex>,
    closed: bool,
}

impl Polyline {
    /// Checks the vertices: finite coordinates and bulges, no segment shorter than
    /// [`MIN_SEGMENT`]. The last vertex's bulge of an open polyline is ignored (set to 0).
    pub fn new(mut vertices: Vec<Vertex>, closed: bool) -> Result<Self, GeomError> {
        let n = vertices.len();
        if n < 2 {
            return Err(GeomError::TooFewVertices);
        }
        if !closed && let Some(last) = vertices.last_mut() {
            last.bulge = 0.0;
        }
        for (i, v) in vertices.iter().enumerate() {
            if !v.p.is_finite() || !v.bulge.is_finite() {
                return Err(GeomError::NonFinite { vertex: i });
            }
        }
        let pl = Polyline { vertices, closed };
        for (i, s) in pl.segments().enumerate() {
            if (s.b - s.a).length() < MIN_SEGMENT {
                return Err(GeomError::ZeroLength { vertex: i });
            }
        }
        if closed && n == 2 && pl.vertices.iter().all(|v| v.bulge == 0.0) {
            return Err(GeomError::TooFewVertices);
        }
        Ok(pl)
    }

    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The segments in order; a closed polyline ends with the segment back to its first vertex.
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let n = self.vertices.len();
        let count = if self.closed { n } else { n.saturating_sub(1) };
        (0..count).filter_map(move |i| {
            let a = self.vertices.get(i)?;
            let b = self.vertices.get((i + 1) % n)?;
            Some(Segment {
                a: a.p,
                b: b.p,
                bulge: a.bulge,
            })
        })
    }

    pub fn length(&self) -> f64 {
        self.segments().map(|s| s.length()).sum()
    }

    /// Signed enclosed area, positive when counter-clockwise; `None` for an open polyline.
    pub fn signed_area(&self) -> Option<f64> {
        self.closed
            .then(|| self.segments().map(|s| s.area_term()).sum())
    }

    /// The bounding box, including arc extremes.
    pub fn bbox(&self) -> Aabb2 {
        let first = self.vertices.first().map(|v| v.p).unwrap_or_default();
        let mut bb = Aabb2 {
            min: first,
            max: first,
        };
        for s in self.segments() {
            s.extend_box(&mut bb);
        }
        bb
    }

    /// The curve moved by `d`, checked again (a far move can round a short segment away).
    pub fn translated(&self, d: Vec2) -> Result<Polyline, GeomError> {
        Polyline::new(
            self.vertices
                .iter()
                .map(|v| Vertex::arc(v.p + d, v.bulge))
                .collect(),
            self.closed,
        )
    }

    /// The same curve traversed the other way.
    pub fn reversed(&self) -> Polyline {
        let n = self.vertices.len();
        let mut out = Vec::with_capacity(n);
        if self.closed {
            // Segment i runs v[i] → v[i+1]; reversed, v[i+1] → v[i] with bulge −b[i].
            for k in 0..n {
                let i = (2 * n - 1 - k) % n; // v[0], v[n−1], v[n−2], …
                let prev = (i + n - 1) % n;
                if let (Some(v), Some(pv)) = (self.vertices.get(i), self.vertices.get(prev)) {
                    out.push(Vertex::arc(v.p, -pv.bulge));
                }
            }
        } else {
            for k in (0..n).rev() {
                let bulge = k
                    .checked_sub(1)
                    .and_then(|j| self.vertices.get(j))
                    .map_or(0.0, |v| -v.bulge);
                if let Some(v) = self.vertices.get(k) {
                    out.push(Vertex::arc(v.p, bulge));
                }
            }
        }
        Polyline {
            vertices: out,
            closed: self.closed,
        }
    }

    /// Crossing-number containment for a closed polyline; points on the boundary may land on
    /// either side. Always false for an open polyline.
    pub fn contains(&self, p: Vec2) -> bool {
        if !self.closed {
            return false;
        }
        let mut inside = false;
        for s in self.segments() {
            inside ^= s.crosses_ray(p);
        }
        inside
    }

    /// Appends to `out` the x of every crossing of the horizontal line at height `y` that
    /// [`Polyline::contains`] counts, unsorted: the point (x, y) is contained exactly when an
    /// odd number of them are greater than x. Deciding a row of points from these visits the
    /// boundary once per row instead of once per point. NaN crossings, which never count, are
    /// left out; an open polyline has none.
    pub fn row_crossings(&self, y: f64, out: &mut Vec<f64>) {
        if !self.closed {
            return;
        }
        for s in self.segments() {
            s.row_crossings(y, |x| {
                if !x.is_nan() {
                    out.push(x);
                }
            });
        }
    }

    /// The vertices as points, with each arc replaced by chords within `tol` of it. A closed
    /// polyline does not repeat its first point. Fails when more than `limit` points are needed.
    pub fn linearize(&self, tol: f64, limit: usize) -> Result<Vec<Vec2>, GeomError> {
        self.linearize_avoiding(tol, limit, None)
    }

    /// Like [`Polyline::linearize`], but no point comes closer than the curve itself to
    /// anything on the `avoid` side of the travel: arcs bending towards that side are replaced
    /// by circumscribed polygons (deviating outwards by at most `tol`), the others by chords.
    /// A tool centre path linearised this way never moves towards the material it must leave.
    pub fn linearize_avoiding(
        &self,
        tol: f64,
        limit: usize,
        avoid: Option<Side>,
    ) -> Result<Vec<Vec2>, GeomError> {
        if !(tol.is_finite() && tol > 0.0) {
            return Err(GeomError::BadTolerance);
        }
        let mut out = Vec::new();
        if let Some(v) = self.vertices.first() {
            out.push(v.p);
        }
        for s in self.segments() {
            s.push_points(tol, &mut out, limit, avoid)?;
        }
        if self.closed {
            out.pop();
        }
        Ok(out)
    }
}

/// A closed outer boundary with holes. The outer boundary runs counter-clockwise and every hole
/// clockwise, so the region lies left of every boundary. Holes are not checked for nesting or
/// intersection here; the boolean operations (M1.2) produce valid regions.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    outer: Polyline,
    holes: Vec<Polyline>,
}

impl Region {
    /// Orients the boundaries (outer counter-clockwise, holes clockwise). Every boundary must be
    /// closed and enclose an area.
    pub fn new(outer: Polyline, holes: Vec<Polyline>) -> Result<Self, GeomError> {
        let outer = oriented(outer, true)?;
        let holes = holes
            .into_iter()
            .map(|h| oriented(h, false))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Region { outer, holes })
    }

    pub fn outer(&self) -> &Polyline {
        &self.outer
    }

    pub fn holes(&self) -> &[Polyline] {
        &self.holes
    }

    /// Outer area minus the hole areas.
    pub fn area(&self) -> f64 {
        let a = |p: &Polyline| p.signed_area().unwrap_or(0.0);
        a(&self.outer) + self.holes.iter().map(a).sum::<f64>()
    }

    pub fn bbox(&self) -> Aabb2 {
        self.outer.bbox()
    }

    pub fn contains(&self, p: Vec2) -> bool {
        self.outer.contains(p) && !self.holes.iter().any(|h| h.contains(p))
    }
}

fn oriented(p: Polyline, ccw: bool) -> Result<Polyline, GeomError> {
    let Some(area) = p.signed_area() else {
        return Err(GeomError::NotClosed);
    };
    if area.is_nan() || area == 0.0 {
        return Err(GeomError::ZeroArea);
    }
    Ok(if (area > 0.0) == ccw { p } else { p.reversed() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn translated_moves_every_vertex_and_keeps_bulges() {
        let c = Polyline::new(
            vec![
                Vertex::arc(v(1.0, 0.0), 1.0),
                Vertex::arc(v(-1.0, 0.0), 1.0),
            ],
            true,
        )
        .unwrap();
        let t = c.translated(v(10.0, -5.0)).unwrap();
        assert_eq!(t.vertices()[0], Vertex::arc(v(11.0, -5.0), 1.0));
        assert_eq!(t.vertices()[1], Vertex::arc(v(9.0, -5.0), 1.0));
        assert!((t.signed_area().unwrap() - c.signed_area().unwrap()).abs() < 1e-12);
        // A move that loses the coordinates to rounding is an error, not a broken curve.
        assert!(square(1e-3).translated(v(1e15, 0.0)).is_err());
    }

    fn square(s: f64) -> Polyline {
        Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::line(v(s, 0.0)),
                Vertex::line(v(s, s)),
                Vertex::line(v(0.0, s)),
            ],
            true,
        )
        .unwrap()
    }

    /// A full circle of radius r around the origin as two half-circle arcs.
    fn circle(r: f64) -> Polyline {
        Polyline::new(
            vec![Vertex::arc(v(r, 0.0), 1.0), Vertex::arc(v(-r, 0.0), 1.0)],
            true,
        )
        .unwrap()
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn arc_geometry_from_bulge() {
        // Quarter circle, counter-clockwise from (1, 0) to (0, 1) around the origin.
        let s = Segment {
            a: v(1.0, 0.0),
            b: v(0.0, 1.0),
            bulge: m::sin(m::PI / 8.0) / m::cos(m::PI / 8.0),
        };
        let g = s.arc().unwrap();
        assert!(g.center.length() < 1e-15 && close(g.radius, 1.0, 1e-15));
        assert!(close(g.sweep, m::PI / 2.0, 1e-15));
        assert!(close(s.length(), m::PI / 2.0, 1e-15));
        // The same chord clockwise is the 3/4 arc's mirror: centre at (1, 1).
        let cw = Segment {
            bulge: -s.bulge,
            ..s
        };
        assert!((cw.arc().unwrap().center - v(1.0, 1.0)).length() < 1e-15);
        assert_eq!(Segment { bulge: 0.0, ..s }.arc(), None);
    }

    #[test]
    fn areas_with_and_without_arcs() {
        assert_eq!(square(2.0).signed_area(), Some(4.0));
        assert_eq!(square(2.0).reversed().signed_area(), Some(-4.0));
        let c = circle(3.0).signed_area().unwrap();
        assert!(close(c, 9.0 * m::PI, 1e-12), "{c}");
        assert!(close(circle(3.0).length(), 6.0 * m::PI, 1e-12));
        // A slot: two half circles joined by straight sides, radius 1, straights 4 long.
        let slot = Polyline::new(
            vec![
                Vertex::line(v(0.0, -1.0)),
                Vertex::arc(v(4.0, -1.0), 1.0),
                Vertex::line(v(4.0, 1.0)),
                Vertex::arc(v(0.0, 1.0), 1.0),
            ],
            true,
        )
        .unwrap();
        assert!(close(slot.signed_area().unwrap(), 8.0 + m::PI, 1e-12));
        // A tiny bulge: the series branch agrees with the exact segment area.
        let flat = Polyline::new(
            vec![Vertex::arc(v(0.0, 0.0), 1e-4), Vertex::line(v(10.0, 0.0))],
            true,
        )
        .unwrap();
        // Segment area ≈ (2/3)·d·s with sagitta s = b·d/2.
        let expect = 2.0 / 3.0 * 10.0 * (1e-4 * 10.0 / 2.0);
        assert!(close(flat.signed_area().unwrap(), expect, 1e-9));
        assert_eq!(
            Polyline::new(
                vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(1.0, 0.0))],
                false
            )
            .unwrap()
            .signed_area(),
            None
        );
    }

    #[test]
    fn boxes_include_arc_extremes() {
        let b = circle(2.0).bbox();
        assert_eq!((b.min, b.max), (v(-2.0, -2.0), v(2.0, 2.0)));
        // Upper half only: counter-clockwise from (2, 0) to (−2, 0).
        let half = Polyline::new(
            vec![Vertex::arc(v(2.0, 0.0), 1.0), Vertex::line(v(-2.0, 0.0))],
            false,
        )
        .unwrap();
        let b = half.bbox();
        assert_eq!((b.min, b.max), (v(-2.0, 0.0), v(2.0, 2.0)));
    }

    #[test]
    fn containment_with_arcs() {
        let c = circle(1.0);
        assert!(c.contains(v(0.0, 0.0)));
        assert!(c.contains(v(0.0, 0.99)) && c.contains(v(0.0, -0.99)));
        assert!(c.contains(v(0.7, 0.7)) && !c.contains(v(0.71, 0.71)));
        assert!(!c.contains(v(1.01, 0.0)) && !c.contains(v(0.0, 1.01)));
        // Clockwise boundaries contain the same points.
        assert!(c.reversed().contains(v(0.0, 0.99)));
        let sq = square(4.0);
        assert!(sq.contains(v(1.0, 1.0)) && !sq.contains(v(5.0, 1.0)));
        // A square whose right side is a half circle from (4, 0) to (4, 4), counter-clockwise:
        // centre (4, 2), radius 2, bulging outwards to x = 6.
        let d = Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::arc(v(4.0, 0.0), 1.0),
                Vertex::line(v(4.0, 4.0)),
                Vertex::line(v(0.0, 4.0)),
            ],
            true,
        )
        .unwrap();
        assert!(d.contains(v(5.5, 2.0)) && !d.contains(v(6.5, 2.0)));
        assert!(d.contains(v(2.0, 2.0)) && !d.contains(v(5.5, 0.2)));
        assert!(close(d.signed_area().unwrap(), 16.0 + 2.0 * m::PI, 1e-12));
        // The same side bulging inwards (clockwise): the bite is outside.
        let bite = Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::arc(v(4.0, 0.0), -1.0),
                Vertex::line(v(4.0, 4.0)),
                Vertex::line(v(0.0, 4.0)),
            ],
            true,
        )
        .unwrap();
        assert!(!bite.contains(v(3.0, 2.0)) && bite.contains(v(1.0, 2.0)));
        assert!(close(
            bite.signed_area().unwrap(),
            16.0 - 2.0 * m::PI,
            1e-12
        ));
    }

    #[test]
    fn regions_orient_and_subtract_holes() {
        let hole = circle(1.0).reversed().reversed(); // counter-clockwise on input
        let r = Region::new(
            Polyline::new(
                vec![
                    Vertex::line(v(-3.0, -3.0)),
                    Vertex::line(v(-3.0, 3.0)),
                    Vertex::line(v(3.0, 3.0)),
                    Vertex::line(v(3.0, -3.0)),
                ],
                true,
            )
            .unwrap(),
            vec![hole],
        )
        .unwrap();
        assert!(r.outer().signed_area().unwrap() > 0.0);
        assert!(r.holes().iter().all(|h| h.signed_area().unwrap() < 0.0));
        assert!(close(r.area(), 36.0 - m::PI, 1e-12));
        assert!(r.contains(v(2.0, 2.0)) && !r.contains(v(0.0, 0.0)) && !r.contains(v(4.0, 0.0)));
        let open = Polyline::new(
            vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(1.0, 0.0))],
            false,
        )
        .unwrap();
        assert_eq!(Region::new(open, vec![]), Err(GeomError::NotClosed));
        let flat = Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::line(v(1.0, 0.0)),
                Vertex::line(v(2.0, 0.0)),
            ],
            true,
        )
        .unwrap();
        assert_eq!(Region::new(flat, vec![]), Err(GeomError::ZeroArea));
    }

    #[test]
    fn reversal_round_trips() {
        let p = Polyline::new(
            vec![
                Vertex::arc(v(0.0, 0.0), 0.3),
                Vertex::arc(v(5.0, 0.0), -0.2),
                Vertex::line(v(5.0, 5.0)),
            ],
            true,
        )
        .unwrap();
        assert_eq!(p.reversed().reversed(), p);
        assert!(close(
            p.reversed().signed_area().unwrap(),
            -p.signed_area().unwrap(),
            1e-12
        ));
        let open = Polyline::new(
            vec![Vertex::arc(v(0.0, 0.0), 0.5), Vertex::line(v(3.0, 1.0))],
            false,
        )
        .unwrap();
        let r = open.reversed();
        assert_eq!(r.vertices()[0], Vertex::arc(v(3.0, 1.0), -0.5));
        assert_eq!(r.vertices()[1], Vertex::line(v(0.0, 0.0)));
        assert_eq!(r.reversed(), open);
    }

    #[test]
    fn linearisation_stays_within_tolerance() {
        let tol = 0.002;
        let pts = circle(10.0).linearize(tol, 10_000).unwrap();
        // Every chord's midpoint is within tol of the circle, and every point on it.
        for (i, p) in pts.iter().enumerate() {
            assert!(close(p.length(), 10.0, 1e-12));
            let q = pts[(i + 1) % pts.len()];
            assert!(10.0 - ((*p + q) * 0.5).length() <= tol + 1e-12);
        }
        // Segment endpoints are kept exactly.
        assert!(pts.contains(&v(10.0, 0.0)) && pts.contains(&v(-10.0, 0.0)));
        assert_eq!(square(1.0).linearize(tol, 10).unwrap().len(), 4);
        assert_eq!(
            circle(10.0).linearize(1e-9, 1000),
            Err(GeomError::TooManyPoints { limit: 1000 })
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(circle(1.0).linearize(bad, 10), Err(GeomError::BadTolerance));
        }
        // A tolerance larger than the radius still gives a polygon (quarter-turn steps).
        assert_eq!(circle(1.0).linearize(5.0, 100).unwrap().len(), 4);
    }

    /// Avoiding the centre side, every point of every edge stays at or outside the radius and
    /// within `tol` of it; the other side keeps the inscribed chords.
    #[test]
    fn circumscribed_linearisation_never_enters_the_circle() {
        let tol = 0.002;
        let c = circle(10.0); // counter-clockwise: the centre is on the left
        let pts = c.linearize_avoiding(tol, 10_000, Some(Side::Left)).unwrap();
        let n = pts.len();
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            // The closest point of the edge to the centre.
            let d = b - a;
            let t = (-a.dot(d) / d.dot(d)).clamp(0.0, 1.0);
            let closest = (a + d * t).length();
            assert!(closest >= 10.0 - 1e-12, "edge {i}: {closest}");
            assert!(a.length() <= 10.0 + tol + 1e-12);
        }
        // The arc end points are kept exactly.
        assert!(pts.contains(&v(10.0, 0.0)) && pts.contains(&v(-10.0, 0.0)));
        // Avoiding the other side gives the plain chords.
        assert_eq!(
            c.linearize_avoiding(tol, 10_000, Some(Side::Right))
                .unwrap(),
            c.linearize(tol, 10_000).unwrap()
        );
        // Clockwise, the centre is on the right.
        let cw = c
            .reversed()
            .linearize_avoiding(tol, 10_000, Some(Side::Right))
            .unwrap();
        assert!(cw.iter().all(|p| p.length() >= 10.0 - 1e-12));
    }

    /// Segment by segment, the points are the polyline's, bit for bit.
    #[test]
    fn segment_linearisation_gives_the_polylines_points() {
        let tol = 0.002;
        let c = Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::arc(v(10.0, 0.0), 0.4),
                Vertex::arc(v(10.0, 7.0), -0.3),
                Vertex::line(v(0.0, 7.0)),
            ],
            true,
        )
        .unwrap();
        for avoid in [None, Some(Side::Left), Some(Side::Right)] {
            let whole = c.linearize_avoiding(tol, 10_000, avoid).unwrap();
            let mut parts = vec![c.vertices()[0].p];
            for s in c.segments() {
                parts.extend(s.linearize_avoiding(tol, 10_000, avoid).unwrap());
            }
            parts.pop(); // a closed polyline does not repeat its first point
            assert_eq!(parts, whole, "{avoid:?}");
        }
        let s = c.segments().nth(1).unwrap();
        assert_eq!(
            s.linearize_avoiding(0.0, 10, None),
            Err(GeomError::BadTolerance)
        );
        assert_eq!(
            s.linearize_avoiding(1e-9, 10, None),
            Err(GeomError::TooManyPoints { limit: 10 })
        );
    }

    #[test]
    fn bad_input_is_an_error() {
        let ok = Vertex::line(v(0.0, 0.0));
        assert_eq!(
            Polyline::new(vec![ok], false),
            Err(GeomError::TooFewVertices)
        );
        assert_eq!(
            Polyline::new(vec![ok, Vertex::line(v(f64::NAN, 0.0))], false),
            Err(GeomError::NonFinite { vertex: 1 })
        );
        assert_eq!(
            Polyline::new(
                vec![
                    Vertex::arc(v(0.0, 0.0), f64::INFINITY),
                    Vertex::line(v(1.0, 0.0))
                ],
                false
            ),
            Err(GeomError::NonFinite { vertex: 0 })
        );
        assert_eq!(
            Polyline::new(vec![ok, ok, Vertex::line(v(1.0, 0.0))], false),
            Err(GeomError::ZeroLength { vertex: 0 })
        );
        // Closed: the closing segment counts too.
        assert_eq!(
            Polyline::new(vec![ok, Vertex::line(v(1.0, 0.0)), ok], true),
            Err(GeomError::ZeroLength { vertex: 2 })
        );
        assert_eq!(
            Polyline::new(vec![ok, Vertex::line(v(1.0, 0.0))], true),
            Err(GeomError::TooFewVertices)
        );
        // An open polyline's last bulge is meaningless and dropped.
        let p = Polyline::new(vec![ok, Vertex::arc(v(1.0, 0.0), 0.7)], false).unwrap();
        assert_eq!(p.vertices()[1].bulge, 0.0);
    }

    /// `crosses_ray` without the height check: the arc's pieces are always computed.
    fn crosses_unfiltered(s: &Segment, p: Vec2) -> bool {
        let mut odd = false;
        s.arc_or_line_crossings(s.arc(), p.y, |x| odd ^= x > p.x);
        odd
    }

    /// The height check passes over arcs above or below a row and changes no answer: rows just
    /// beyond, on and just inside the arc's extremes and end points, through arcs of every kind.
    #[test]
    fn arcs_off_a_row_are_missed_without_changing_a_result() {
        // A half circle over (−1, 0)–(1, 0): its top touches y = 1.
        let top = Segment {
            a: v(1.0, 0.0),
            b: v(-1.0, 0.0),
            bulge: 1.0,
        };
        assert!(!top.crosses_ray(v(0.0, 1.0)) && !top.crosses_ray(v(0.0, 1.5)));
        assert!(!top.crosses_ray(v(0.0, -0.5)));
        // The half-open rule counts the row through the lower end points.
        assert!(top.crosses_ray(v(0.0, 0.0)) && !top.crosses_ray(v(1.0, 0.0)));
        assert!(top.crosses_ray(v(0.0, 0.5)) && !top.crosses_ray(v(0.9, 0.5)));
        assert!(!top.crosses_ray(v(-0.9, 0.5)) && top.crosses_ray(v(-0.86, 0.5)));
        let mut seed = 0x0de1_7a5e_ed00_u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let (mut missed, mut crossed) = (0, 0);
        for k in 0..4000 {
            let a = v(4.0 * rnd() - 2.0, 4.0 * rnd() - 2.0);
            let b = if k % 4 == 0 {
                v(-a.x, a.y) // a horizontal chord
            } else {
                v(4.0 * rnd() - 2.0, 4.0 * rnd() - 2.0)
            };
            let bulge = match k % 3 {
                0 => [1.0, -1.0, 0.5, -0.5, 3.0, -0.01][k % 6],
                _ => 4.0 * rnd() - 2.0,
            };
            let s = Segment { a, b, bulge };
            let Some((c, r)) = s.circle() else {
                continue;
            };
            for h in [a.y, b.y, c.y + r, c.y - r, c.y, 4.0 * rnd() - 2.0] {
                for y in [h.next_down(), h, h.next_up(), h + 0.25, h - 0.25] {
                    let mut xs = Vec::new();
                    s.row_crossings(y, |x| xs.push(x));
                    if xs.is_empty() {
                        missed += 1;
                    }
                    for x in xs
                        .iter()
                        .copied()
                        .chain([c.x, c.x - r, c.x + r, 4.0 * rnd() - 2.0])
                    {
                        for x in [x.next_down(), x, x.next_up()] {
                            let p = v(x, y);
                            assert_eq!(s.crosses_ray(p), crosses_unfiltered(&s, p), "{s:?} {p}");
                            crossed += usize::from(s.crosses_ray(p));
                        }
                    }
                }
            }
        }
        assert!(missed > 10_000 && crossed > 10_000, "{missed} {crossed}");
    }

    /// A row's crossings decide containment as the point test does, sample by sample.
    #[test]
    fn row_crossings_decide_as_contains() {
        let mut seed = 0x0c0f_fee5_u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut checked = 0;
        for _ in 0..300 {
            // Vertices on a quarter lattice, so rows run through vertices and along edges.
            let n = 3 + (rnd() * 6.0) as usize;
            let verts: Vec<Vertex> = (0..n)
                .map(|_| {
                    let q = |t: f64| (t * 16.0).floor() * 0.25;
                    let bulge = if rnd() < 0.5 { 0.0 } else { 2.0 * rnd() - 1.0 };
                    Vertex::arc(v(q(rnd()), q(rnd())), bulge)
                })
                .collect();
            let Ok(pl) = Polyline::new(verts, true) else {
                continue;
            };
            for row in 0..20 {
                let y = row as f64 * 0.25 - 0.5 + if row % 2 == 0 { 0.0 } else { 0.1 };
                let mut xs = Vec::new();
                pl.row_crossings(y, &mut xs);
                let mut open = Vec::new();
                Polyline::new(pl.vertices().to_vec(), false)
                    .unwrap()
                    .row_crossings(y, &mut open);
                assert!(open.is_empty());
                for x in (0..40).map(|i| i as f64 * 0.125 - 0.5).chain(xs.clone()) {
                    let p = v(x, y);
                    let odd = xs.iter().filter(|&&c| c > x).count() % 2 == 1;
                    assert_eq!(pl.contains(p), odd, "{p} in {pl:?}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 100_000, "{checked}");
    }

    fn dist_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
        (p - (a + ab * t)).length()
    }

    /// Containment with arcs agrees with containment of a fine linearisation, away from the
    /// boundary, on random star-shaped curves with random bulges.
    #[test]
    fn containment_agrees_with_the_linearisation() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut checked = 0;
        for _ in 0..200 {
            let n = 3 + (rnd() * 6.0) as usize;
            let verts: Vec<Vertex> = (0..n)
                .map(|i| {
                    let t = 2.0 * m::PI * (i as f64 + 0.3 * rnd()) / n as f64;
                    let r = 5.0 + 5.0 * rnd();
                    Vertex::arc(v(r * m::cos(t), r * m::sin(t)), 0.6 * rnd() - 0.3)
                })
                .collect();
            let pl = Polyline::new(verts, true).unwrap();
            let pts = pl.linearize(1e-4, 1_000_000).unwrap();
            let poly = Polyline::new(pts.iter().map(|&q| Vertex::line(q)).collect(), true).unwrap();
            for _ in 0..200 {
                let q = v(30.0 * rnd() - 15.0, 30.0 * rnd() - 15.0);
                let near = (0..pts.len())
                    .any(|i| dist_to_segment(q, pts[i], pts[(i + 1) % pts.len()]) < 1e-3);
                if near {
                    continue;
                }
                assert_eq!(pl.contains(q), poly.contains(q), "{q} in {pl:?}");
                assert_eq!(pl.reversed().contains(q), poly.contains(q));
                checked += 1;
            }
        }
        assert!(checked > 30_000, "{checked}");
    }

    /// Never crash (AGENTS.md rule 3): hostile coordinates and bulges give errors or curves,
    /// and every operation on an accepted curve returns.
    #[test]
    fn hostile_numbers_never_panic() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let pick = |r: u64| -> f64 {
            [
                0.0,
                -0.0,
                1e-300,
                1e-12,
                1.0,
                -1.0,
                1e12,
                1e300,
                -1e300,
                f64::MAX,
                f64::MIN_POSITIVE,
            ][(r % 11) as usize]
                * if r & 64 == 0 { 1.0 } else { 0.5 }
        };
        for _ in 0..3000 {
            let n = 1 + (rnd() % 5) as usize;
            let verts: Vec<Vertex> = (0..n)
                .map(|_| Vertex::arc(v(pick(rnd()), pick(rnd())), pick(rnd())))
                .collect();
            for closed in [false, true] {
                if let Ok(p) = Polyline::new(verts.clone(), closed) {
                    let _ = p.length();
                    let _ = p.signed_area();
                    let _ = p.bbox();
                    let _ = p.contains(v(pick(rnd()), pick(rnd())));
                    let _ = p.reversed();
                    let _ = p.linearize(0.01, 1000);
                    let _ = Region::new(p, vec![]);
                }
            }
        }
    }
}
