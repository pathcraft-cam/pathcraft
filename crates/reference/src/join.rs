//! The reference's own reading of `geometry.overlaps: "join"` (D97): different closed curves of
//! a drawing that cross, overlap or touch are read as their union before the regions nest. It is
//! written apart from the strategies' union in `geom` (D36), so that a mistake in either shows
//! as a disagreement.
//!
//! - Curves are grouped transitively: two curves belong together when they cross, overlap, or
//!   come within [`CURVE_TOUCH_MM`] of each other. A curve alone in its group is returned
//!   unchanged, so a counter (the inside of an `o`) still nests as a hole.
//! - A group becomes the union of its curves' interiors, whatever the curves' directions: the
//!   area SVG paints for separate overlapping shapes.
//! - Touching is made exact first. Every curve, in file order, snaps its vertices onto the
//!   earlier curves of its group (onto a vertex, else onto a segment) when they lie within the
//!   tolerance; an earlier curve's vertex within the tolerance of a later curve's segment is
//!   inserted into it there; and two segments whose closest interior points lie within the
//!   tolerance meet at the earlier one's point. So a gap narrower than the tolerance closes, and
//!   the geometry moves by at most the tolerance.
//! - The arrangement: the segments (lines and arcs) are split at their crossings, found in
//!   closed form. A tangency loses half the digits, so two crossings of one pair closer than
//!   `CROSS_MAX` are one, and a near-tangent crossing within `CROSS_EPS` per mm of radius (at
//!   most `CROSS_MAX`) of an end lying on both segments is that end; a crossing at an angle
//!   is not moved, and no point is inserted beyond a segment's ends; points closer than [`NODE_EPS`] are one
//!   node; pieces between the same nodes with bulges within `BULGE_EPS` are one edge.
//!   An edge bounds the union when exactly one side of it is covered (a probe just off its
//!   middle on each side, tested exactly against every curve of the group with
//!   [`crate::select`]'s ray test). The boundary edges, the covered side on their left, are
//!   linked into loops: nodes within the tolerance of a junction (more than two boundary edges)
//!   are merged into it first, so no turn sees an edge shorter than the tolerance; at each node
//!   the edge leaving furthest clockwise from the way back, judged a short way along the edges
//!   (`TURN_ALONG`). Then a loop that touches itself (two of its nodes within the tolerance
//!   and more than four times that apart along it) is split there, so regions in point contact
//!   (also a line or arc tangent to an arc, at any angle) are separate whichever way a turn
//!   went. Nesting then tests each loop at the middle of its
//!   longest segment, which no other loop passes through (loops may share a vertex).
//! - A group must not mix holes and solids. Each curve's even-odd depth is counted among the
//!   curves it neither crosses nor touches; two curves in contact whose depths differ in
//!   parity (a counter crossed by another letter's stroke) are refused, naming the hole's
//!   curve, the other and a point of contact, since the union could not tell whether the
//!   counter stays open. Overlapping holes join as one hole.
//! - Two readings the union cannot settle are refused as `crossing_curves` (D99): a curve in
//!   no group lying inside two or more curves of one group (inside their overlap), and a curve
//!   of a group lying inside another of it that it touches, even at a point (a counter
//!   touching its outline). The latter is decided from the two curves' union: none of the
//!   inner curve's own edges is on its boundary (edges both share do not count), which does
//!   not depend on where the curves are split.
//! - A curve whose whole extent lies within the touch tolerance is refused (`invalid_value`):
//!   it cannot be read at that tolerance. A larger one that snapping still collapses onto an
//!   earlier curve lay within the tolerance of it everywhere and is absorbed.
//! - A curve that crosses or touches itself is refused: two of its segments meet away from a
//!   shared vertex, or two of its points lie within [`CURVE_TOUCH_MM`] and more than four
//!   times that apart along the curve (a slit or neck narrower than the tolerance; a finely
//!   divided bend is no touch).
//! - The reading does not depend on the order of the curves, up to the snapping's movement.
//! - Nesting outlines are read without `join` (architecture §3).
//!
//! Source: the arrangement of line segments and its overlay (M. de Berg, O. Cheong,
//! M. van Kreveld, M. Overmars, *Computational Geometry: Algorithms and Applications*, 3rd ed.,
//! 2008, ch. 2, "Line Segment Intersection", §2.3 the doubly-connected edge list and the
//! overlay, with faces classified by a point in them), extended to circular arcs by their
//! closed-form intersections with lines and circles; snap rounding of near-coincident features
//! to a tolerance (J. D. Hobby, "Practical segment intersection with finite precision output",
//! Computational Geometry 13, 1999), applied here to vertices and segments within the touch
//! tolerance.

use crate::Error;
use crate::code;
use crate::select::arc_of;
use crate::select::inside;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use std::collections::BTreeMap;

/// Curves closer than this (mm) touch (D97; the owner's value is `curve_touch_mm` in
/// `oracle/tolerances.json`, which a test holds this constant to).
pub const CURVE_TOUCH_MM: f64 = 0.002;

/// Points closer than this (mm) are one node of the arrangement: far below the touch tolerance,
/// far above the rounding of the closed-form crossings.
const NODE_EPS: f64 = 1e-9;

/// Bulges of two pieces between the same nodes closer than this are one piece (an arc's sagitta
/// differs by about `chord · Δbulge / 2`: well under a nanometre on a drawing's scale).
const BULGE_EPS: f64 = 1e-9;

/// Most segments `join` reads in one selection; more is `too_large`, never a partial reading.
const MAX_SEGMENTS: usize = 200_000;

/// Most segment pairs whose boxes overlap; more is `too_large`.
const MAX_PAIRS: usize = 20_000_000;

/// Most vertex–segment and segment–segment comparisons the snapping of one group makes (it
/// compares every pair of its curves); more is `too_large`, never a partial snapping.
const MAX_SNAP_WORK: usize = 50_000_000;

/// One segment: start, end and bulge (`tan(θ/4)`, counter-clockwise positive).
#[derive(Debug, Clone, Copy)]
struct Seg {
    a: Vec2,
    b: Vec2,
    bulge: f64,
}

/// The circle of an arc segment: centre, radius, start angle and signed sweep.
#[derive(Debug, Clone, Copy)]
struct Arc {
    c: Vec2,
    r: f64,
    start: f64,
    sweep: f64,
}

impl Seg {
    fn arc(&self) -> Option<Arc> {
        let (c, r, sweep) = arc_of(self.a, self.b, self.bulge)?;
        Some(Arc {
            c,
            r,
            start: m::atan2(self.a.y - c.y, self.a.x - c.x),
            sweep,
        })
    }

    /// A box holding the segment: its ends, and for an arc the extremes of its circle along X
    /// and Y that its sweep passes.
    fn bbox(&self, grow: f64) -> [f64; 4] {
        let (mut lo, mut hi) = (self.a.min(self.b), self.a.max(self.b));
        if let Some(a) = self.arc() {
            for k in 0..4 {
                let t = k as f64 * m::PI / 2.0;
                if on_sweep(&a, t, 0.0) {
                    let p = point_at(&a, t);
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
        }
        [lo.x - grow, lo.y - grow, hi.x + grow, hi.y + grow]
    }
}

/// The angle `t` measured from the arc's start in the direction of its sweep, in `[0, 2π)`.
fn along(a: &Arc, t: f64) -> f64 {
    let d = if a.sweep >= 0.0 {
        t - a.start
    } else {
        a.start - t
    };
    let tau = 2.0 * m::PI;
    let r = d - tau * (d / tau).floor();
    if r >= tau { 0.0 } else { r }
}

/// Whether the angle `t` lies on the arc's sweep (within `eps` radians).
fn on_sweep(a: &Arc, t: f64, eps: f64) -> bool {
    let s = along(a, t);
    s <= a.sweep.abs() + eps || s >= 2.0 * m::PI - eps
}

fn point_at(a: &Arc, t: f64) -> Vec2 {
    a.c + Vec2::new(m::cos(t), m::sin(t)) * a.r
}

/// The point of `s` nearest to `p`.
fn foot(s: &Seg, p: Vec2) -> Vec2 {
    match s.arc() {
        None => {
            let d = s.b - s.a;
            let dd = d.dot(d);
            if dd <= 0.0 {
                return s.a;
            }
            let t = ((p - s.a).dot(d) / dd).clamp(0.0, 1.0);
            s.a + d * t
        }
        Some(a) => {
            let v = p - a.c;
            if v.length() > 0.0 {
                let t = m::atan2(v.y, v.x);
                if on_sweep(&a, t, 0.0) {
                    return point_at(&a, t);
                }
            }
            if (p - s.a).length() <= (p - s.b).length() {
                s.a
            } else {
                s.b
            }
        }
    }
}

/// The crossings of two segments, and for collinear or co-circular overlaps the ends of the
/// overlap, found in closed form; ends within [`NODE_EPS`] count. Where the two meet at a
/// near-tangent (their directions there differ by less than `TANGENT_SIN`), the closed form
/// loses half its digits (a square root of a rounding-sized discriminant: about 1.4e-8 times
/// the radius), so such a crossing within `CROSS_EPS` per mm of radius of a segment's end, and
/// never farther than `CROSS_MAX`, is that end, and two such crossings that close are one. A
/// crossing at an angle is well conditioned and is not moved.
fn crossings(s: &Seg, t: &Seg) -> Vec<Vec2> {
    let raw = crossings_raw(s, t);
    let scale = [s.arc(), t.arc()]
        .into_iter()
        .flatten()
        .fold(1.0f64, |m, a| m.max(a.r));
    let eps = (CROSS_EPS * scale).min(CROSS_MAX);
    let tangent_at = |p: Vec2| dir_at(s, p).cross(dir_at(t, p)).abs() < TANGENT_SIN;
    let mut out: Vec<Vec2> = Vec::with_capacity(raw.len());
    for p in raw {
        let near = if tangent_at(p) { eps } else { NODE_EPS };
        // Only onto an end that lies on both segments within that distance, so the point
        // stays on both.
        let p = [s.a, s.b, t.a, t.b]
            .into_iter()
            .filter(|e| {
                (*e - p).length() <= near
                    && (foot(s, *e) - *e).length() <= near
                    && (foot(t, *e) - *e).length() <= near
            })
            .min_by(|x, y| (*x - p).length().total_cmp(&(*y - p).length()))
            .unwrap_or(p);
        if out.iter().all(|q| (*q - p).length() > near) {
            out.push(p);
        }
    }
    out
}

/// The unit direction of a segment at a point on it (an arc's tangent there).
fn dir_at(s: &Seg, p: Vec2) -> Vec2 {
    match s.arc() {
        None => {
            let d = s.b - s.a;
            d * (1.0 / d.length().max(f64::MIN_POSITIVE))
        }
        Some(a) => {
            let r = p - a.c;
            let r = r * (1.0 / r.length().max(f64::MIN_POSITIVE));
            if a.sweep >= 0.0 { r.perp() } else { -r.perp() }
        }
    }
}

/// How far a near-tangent crossing found in closed form may lie from where it belongs, per mm
/// of radius: several times the tangency error.
const CROSS_EPS: f64 = 1e-7;

/// The most a near-tangent crossing is moved onto a segment's end (mm): a quarter of the touch
/// tolerance, whatever the radius.
const CROSS_MAX: f64 = 5e-4;

/// Directions whose cross product is under this meet at a near-tangent.
const TANGENT_SIN: f64 = 1e-3;

fn crossings_raw(s: &Seg, t: &Seg) -> Vec<Vec2> {
    let eps = NODE_EPS;
    let mut out = Vec::new();
    match (s.arc(), t.arc()) {
        (None, None) => {
            let (d, e) = (s.b - s.a, t.b - t.a);
            let den = d.cross(e);
            let scale = d.length() * e.length();
            if den.abs() > 1e-12 * scale {
                let w = t.a - s.a;
                let u = w.cross(e) / den;
                let v = w.cross(d) / den;
                let (ul, vl) = (eps / d.length(), eps / e.length());
                if (-ul..=1.0 + ul).contains(&u) && (-vl..=1.0 + vl).contains(&v) {
                    out.push(s.a + d * u.clamp(0.0, 1.0));
                }
            } else {
                // Parallel: the ends of each lying on the other.
                for p in [t.a, t.b] {
                    if (foot(s, p) - p).length() <= eps {
                        out.push(p);
                    }
                }
                for p in [s.a, s.b] {
                    if (foot(t, p) - p).length() <= eps {
                        out.push(p);
                    }
                }
            }
        }
        (None, Some(a)) | (Some(a), None) => {
            let line = if s.arc().is_none() { s } else { t };
            let d = line.b - line.a;
            let dd = d.dot(d);
            if dd > 0.0 {
                // |line.a + d·u − c|² = r²
                let f = line.a - a.c;
                let bq = 2.0 * f.dot(d);
                let cq = f.dot(f) - a.r * a.r;
                let disc = bq * bq - 4.0 * dd * cq;
                let ul = eps / dd.sqrt();
                let mut us = Vec::new();
                if disc >= 0.0 {
                    let sq = disc.sqrt();
                    if sq / dd.sqrt() <= CROSS_MAX {
                        // Two crossings this close are one tangency (see the arc case).
                        us.push(-bq / (2.0 * dd));
                    } else {
                        us.push((-bq - sq) / (2.0 * dd));
                        us.push((-bq + sq) / (2.0 * dd));
                    }
                } else {
                    // A near-tangent line misses by rounding: its closest point, if close.
                    let u = -bq / (2.0 * dd);
                    let p = line.a + d * u;
                    if ((p - a.c).length() - a.r).abs() <= eps {
                        us.push(u);
                    }
                }
                for u in us {
                    if (-ul..=1.0 + ul).contains(&u) {
                        let p = line.a + d * u.clamp(0.0, 1.0);
                        let q = p - a.c;
                        if on_sweep(&a, m::atan2(q.y, q.x), eps / a.r) {
                            out.push(p);
                        }
                    }
                }
            }
        }
        (Some(a1), Some(a2)) => {
            let w = a2.c - a1.c;
            let dist = w.length();
            if dist <= eps && (a1.r - a2.r).abs() <= eps {
                // One circle: the ends of each lying on the other.
                for (p, arc) in [(t.a, a1), (t.b, a1), (s.a, a2), (s.b, a2)] {
                    let q = p - arc.c;
                    if on_sweep(&arc, m::atan2(q.y, q.x), eps / arc.r) {
                        out.push(p);
                    }
                }
            } else if dist > 0.0 {
                // The chord of the two circles' crossings, from the first centre.
                let x = (dist * dist + a1.r * a1.r - a2.r * a2.r) / (2.0 * dist);
                let h2 = a1.r * a1.r - x * x;
                let u = w * (1.0 / dist);
                let mut ps = Vec::new();
                if h2 >= 0.0 {
                    let h = h2.sqrt();
                    let base = a1.c + u * x;
                    if 2.0 * h <= CROSS_MAX {
                        // Two crossings this close are one tangency, which the closed form
                        // splits by rounding (an internal tangency loses the most digits).
                        ps.push(base);
                    } else {
                        ps.push(base + u.perp() * h);
                        ps.push(base - u.perp() * h);
                    }
                } else if h2 > -2.0 * eps * a1.r.max(a2.r) {
                    // Tangent but for rounding.
                    ps.push(a1.c + u * x);
                }
                for p in ps {
                    let (q1, q2) = (p - a1.c, p - a2.c);
                    if on_sweep(&a1, m::atan2(q1.y, q1.x), eps / a1.r)
                        && on_sweep(&a2, m::atan2(q2.y, q2.x), eps / a2.r)
                    {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

/// The closest pair of interior points of two segments that do not cross (an arc against a
/// line or an arc, along the perpendicular through a centre); `None` where the nearest points
/// are ends, which the vertex snapping covers.
fn closest_interior(s: &Seg, t: &Seg) -> Option<(Vec2, Vec2)> {
    let pairs: Vec<(Vec2, Vec2)> = match (s.arc(), t.arc()) {
        (None, None) => Vec::new(),
        (Some(a), None) => {
            let f = foot(t, a.c);
            let v = f - a.c;
            (v.length() > 0.0)
                .then(|| (a.c + v * (a.r / v.length()), f))
                .into_iter()
                .collect()
        }
        (None, Some(a)) => {
            let f = foot(s, a.c);
            let v = f - a.c;
            (v.length() > 0.0)
                .then(|| (f, a.c + v * (a.r / v.length())))
                .into_iter()
                .collect()
        }
        (Some(a1), Some(a2)) => {
            let w = a2.c - a1.c;
            let d = w.length();
            if d <= 0.0 {
                Vec::new()
            } else {
                let u = w * (1.0 / d);
                let mut v = Vec::new();
                for s1 in [1.0, -1.0] {
                    for s2 in [1.0, -1.0] {
                        v.push((a1.c + u * (s1 * a1.r), a2.c + u * (s2 * a2.r)));
                    }
                }
                v
            }
        }
    };
    pairs
        .into_iter()
        .filter(|&(p, q)| {
            let ok = |seg: &Seg, x: Vec2| match seg.arc() {
                Some(a) => {
                    let r = x - a.c;
                    on_sweep(&a, m::atan2(r.y, r.x), 0.0)
                }
                None => (foot(seg, x) - x).length() <= NODE_EPS,
            };
            ok(s, p) && ok(t, q)
        })
        .min_by(|x, y| (x.0 - x.1).length().total_cmp(&(y.0 - y.1).length()))
}

/// A point where two segments cross, or the middle of their closest points when those lie
/// within [`CURVE_TOUCH_MM`]; `None` when they are farther apart.
fn contact(s: &Seg, t: &Seg) -> Option<Vec2> {
    if let Some(p) = crossings(s, t).first() {
        return Some(*p);
    }
    let mut best: Option<(f64, Vec2)> = None;
    let mut take = |p: Vec2, q: Vec2| {
        let d = (p - q).length();
        if d <= CURVE_TOUCH_MM && best.is_none_or(|b| d < b.0) {
            best = Some((d, (p + q) * 0.5));
        }
    };
    for p in [s.a, s.b] {
        take(p, foot(t, p));
    }
    for p in [t.a, t.b] {
        take(p, foot(s, p));
    }
    if let Some((p, q)) = closest_interior(s, t) {
        take(p, q);
    }
    best.map(|b| b.1)
}

/// Where a vertex snaps: its distance, the point, and the earlier curve's segment it lies on
/// (none when it is that curve's vertex).
type Snap = (f64, Vec2, Option<(usize, usize)>);

/// A closed curve as vertices and the bulge of the segment leaving each.
type Ring = Vec<(Vec2, f64)>;

fn ring_of(c: &Polyline) -> Ring {
    c.vertices().iter().map(|v| (v.p, v.bulge)).collect()
}

fn segs(r: &Ring) -> Vec<Seg> {
    let n = r.len();
    (0..n)
        .filter_map(|i| {
            let (a, bulge) = *r.get(i)?;
            let (b, _) = *r.get((i + 1) % n)?;
            Some(Seg { a, b, bulge })
        })
        .collect()
}

/// Pairs `(i, j)`, `i < j`, of boxes that overlap, by a sweep over their left edges; more than
/// `cap` pairs is an error.
fn box_pairs(boxes: &[[f64; 4]], cap: usize) -> Result<Vec<(usize, usize)>, String> {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&i, &j| {
        let (a, b) = (
            boxes.get(i).map_or(0.0, |b| b[0]),
            boxes.get(j).map_or(0.0, |b| b[0]),
        );
        a.total_cmp(&b).then(i.cmp(&j))
    });
    let mut active: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for &i in &order {
        let Some(bi) = boxes.get(i) else { continue };
        active.retain(|&j| boxes.get(j).is_some_and(|bj| bj[2] >= bi[0]));
        for &j in &active {
            if let Some(bj) = boxes.get(j)
                && bj[1] <= bi[3]
                && bi[1] <= bj[3]
            {
                out.push((i.min(j), i.max(j)));
                if out.len() > cap {
                    return Err(format!("more than {cap} pairs of nearby segments"));
                }
            }
        }
        active.push(i);
    }
    out.sort_unstable();
    Ok(out)
}

/// The closest pair of points of two segments that do not cross, when they lie within
/// [`CURVE_TOUCH_MM`]: the point on `s`, the point on `t`.
fn near_pair(s: &Seg, t: &Seg) -> Option<(Vec2, Vec2)> {
    let mut best: Option<(f64, Vec2, Vec2)> = None;
    let mut take = |p: Vec2, q: Vec2| {
        let d = (p - q).length();
        if d <= CURVE_TOUCH_MM && best.is_none_or(|b| d < b.0) {
            best = Some((d, p, q));
        }
    };
    for p in [s.a, s.b] {
        take(p, foot(t, p));
    }
    for q in [t.a, t.b] {
        take(foot(s, q), q);
    }
    if let Some((p, q)) = closest_interior(s, t) {
        take(p, q);
    }
    best.map(|b| (b.1, b.2))
}

/// How far along the segment `p` lies from its start.
fn along_seg(s: &Seg, p: Vec2) -> f64 {
    match s.arc() {
        None => (p - s.a).length(),
        Some(a) => {
            let q = p - a.c;
            a.r * along(&a, m::atan2(q.y, q.x)).min(a.sweep.abs())
        }
    }
}

/// Whether the closed curve crosses or touches itself: two of its segments meet anywhere but
/// at the vertices they share, or two of its points come within [`CURVE_TOUCH_MM`] while lying
/// more than four times that apart along the curve (a slit or a neck narrower than the touch
/// tolerance; points close along the curve, as on a finely divided bend, do not count).
fn crosses_itself(r: &Ring) -> Result<bool, String> {
    let s = segs(r);
    let n = s.len();
    // Where each segment starts along the curve, and the curve's length.
    let mut start = Vec::with_capacity(n);
    let mut total = 0.0;
    for x in &s {
        start.push(total);
        total += seg_len(x);
    }
    let boxes: Vec<[f64; 4]> = s.iter().map(|x| x.bbox(CURVE_TOUCH_MM)).collect();
    for (i, j) in box_pairs(&boxes, MAX_PAIRS)? {
        let (Some(si), Some(sj)) = (s.get(i), s.get(j)) else {
            continue;
        };
        // The vertices the two share: j follows i, or i follows j around the ring.
        let mut shared = Vec::new();
        if (i + 1) % n == j {
            shared.push(si.b);
        }
        if (j + 1) % n == i {
            shared.push(sj.b);
        }
        // Two segments meeting at a shared vertex double back on each other only when they
        // overlap beyond it, which `crossings` reports as ends other than that vertex.
        let mut pts = crossings(si, sj);
        pts.retain(|p| shared.iter().all(|q| (*p - *q).length() > NODE_EPS));
        if !pts.is_empty() {
            return Ok(true);
        }
        if let Some((p, q)) = near_pair(si, sj) {
            let (a, b) = (
                start.get(i).copied().unwrap_or(0.0) + along_seg(si, p),
                start.get(j).copied().unwrap_or(0.0) + along_seg(sj, q),
            );
            let apart = (a - b).abs().min(total - (a - b).abs());
            if apart > 4.0 * CURVE_TOUCH_MM {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Inserts `p` into the segment `k` of the ring (between its vertex `k` and the next), keeping
/// an arc's circle: each part takes the share of the sweep up to or past `p`'s angle. A point
/// within [`NODE_EPS`] of an end is not inserted.
fn insert(r: &mut Ring, k: usize, p: Vec2) {
    let n = r.len();
    let (Some(&(a, bulge)), Some(&(b, _))) = (r.get(k), r.get((k + 1) % n)) else {
        return;
    };
    if (p - a).length() <= NODE_EPS || (p - b).length() <= NODE_EPS {
        return;
    }
    let s = Seg { a, b, bulge };
    // A point beyond the segment's ends is not inserted (it would fold the curve back): the
    // end itself is the node there.
    if (foot(&s, p) - a).length() <= NODE_EPS || (foot(&s, p) - b).length() <= NODE_EPS {
        return;
    }
    let (b1, b2) = match s.arc() {
        None => (0.0, 0.0),
        Some(arc) => {
            let q = p - arc.c;
            let s1 = along(&arc, m::atan2(q.y, q.x)).min(arc.sweep.abs());
            let s2 = arc.sweep.abs() - s1;
            let sign = arc.sweep.signum();
            (sign * m::tan(s1 / 4.0), sign * m::tan(s2 / 4.0))
        }
    };
    if let Some(v) = r.get_mut(k) {
        v.1 = b1;
    }
    r.insert(k + 1, (p, b2));
}

/// Where along segment `k` of the ring `p` lies (for ordering insertions).
fn param(r: &Ring, k: usize, p: Vec2) -> f64 {
    let n = r.len();
    let (Some(&(a, bulge)), Some(&(b, _))) = (r.get(k), r.get((k + 1) % n)) else {
        return 0.0;
    };
    let s = Seg { a, b, bulge };
    match s.arc() {
        None => (p - a).length(),
        Some(arc) => {
            let q = p - arc.c;
            along(&arc, m::atan2(q.y, q.x))
        }
    }
}

/// Inserts every point of `adds` (segment index, point) into the ring, later segments first and
/// along each segment from its far end, so indices stay valid.
fn insert_all(r: &mut Ring, mut adds: Vec<(usize, Vec2)>) {
    let mut keyed: Vec<(usize, f64, Vec2)> = adds
        .drain(..)
        .map(|(k, p)| (k, param(r, k, p), p))
        .collect();
    keyed.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.total_cmp(&x.1)));
    for (k, _, p) in keyed {
        insert(r, k, p);
    }
}

/// An edge of the arrangement: its two nodes, bulge, and the lowest curve index it came from.
#[derive(Debug, Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    bulge: f64,
    curve: usize,
    /// The ring (position in the group) the edge comes from, when it comes from one alone;
    /// `None` for a piece two rings share.
    sole: Option<usize>,
}

/// The nodes: points closer than [`NODE_EPS`] are one, found through a grid of that size.
#[derive(Default)]
struct Nodes {
    pts: Vec<Vec2>,
    grid: BTreeMap<(i64, i64), Vec<usize>>,
}

impl Nodes {
    fn id(&mut self, p: Vec2) -> usize {
        let key = |v: f64| (v / NODE_EPS).floor() as i64;
        let (kx, ky) = (key(p.x), key(p.y));
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(ids) = self
                    .grid
                    .get(&(kx.saturating_add(dx), ky.saturating_add(dy)))
                {
                    for &i in ids {
                        if self
                            .pts
                            .get(i)
                            .is_some_and(|q| (*q - p).length() <= NODE_EPS)
                        {
                            return i;
                        }
                    }
                }
            }
        }
        let i = self.pts.len();
        self.pts.push(p);
        self.grid.entry((kx, ky)).or_default().push(i);
        i
    }

    fn at(&self, i: usize) -> Vec2 {
        self.pts.get(i).copied().unwrap_or(Vec2::new(0.0, 0.0))
    }
}

/// The middle of a segment and the unit normal on its left.
fn middle(s: &Seg) -> (Vec2, Vec2) {
    match s.arc() {
        None => {
            let d = s.b - s.a;
            let l = d.length().max(f64::MIN_POSITIVE);
            ((s.a + s.b) * 0.5, d.perp() * (1.0 / l))
        }
        Some(a) => {
            let t = a.start + a.sweep / 2.0;
            let rv = Vec2::new(m::cos(t), m::sin(t));
            // Turning counter-clockwise the left is the centre's side.
            let left = if a.sweep >= 0.0 { -rv } else { rv };
            (point_at(&a, t), left)
        }
    }
}

fn seg_len(s: &Seg) -> f64 {
    match s.arc() {
        None => (s.b - s.a).length(),
        Some(a) => a.r * a.sweep.abs(),
    }
}

/// The union of one group of curves (indices `idx` into `rings`), as loops with the lowest
/// curve index of each.
fn union_group(rings: &[Ring], idx: &[usize], at: &str) -> Result<Vec<(usize, Polyline)>, Error> {
    let (bound, nodes, _) = arrange(rings, idx, at)?;
    let bound = cluster(&bound, &nodes);
    link(&bound, &nodes).map_err(|m| {
        Error::new(
            code::UNSUPPORTED,
            format!("{at}/geometry"),
            format!("the union of contours {}{m}", list(idx)),
        )
    })
}

/// The union's boundary edges of a group (its inside on their left) with their nodes, and for
/// each ring whether snapping collapsed it (absorbed by the earlier rings).
fn arrange(
    rings: &[Ring],
    idx: &[usize],
    at: &str,
) -> Result<(Vec<Edge>, Nodes, Vec<bool>), Error> {
    let too_large = |m: String| Error::new(code::TOO_LARGE, format!("{at}/geometry"), m);
    // Snap and split, curve by curve in file order.
    let mut rs: Vec<Ring> = rings.to_vec();
    let n = rs.len();
    // The snapping compares the vertices and segments of every pair of the group's curves:
    // bounded before it starts by the square of the group's segment count.
    let total: usize = rs.iter().map(Vec::len).sum();
    if total.saturating_mul(total) > MAX_SNAP_WORK {
        return Err(too_large(format!(
            "joining contours {} compares more than {MAX_SNAP_WORK} pairs of segments",
            list(idx)
        )));
    }
    // 1. Each curve's vertices onto the earlier curves.
    for y in 1..n {
        let mut adds: Vec<Vec<(usize, Vec2)>> = vec![Vec::new(); y];
        let Some(ry) = rs.get(y).cloned() else {
            continue;
        };
        let mut moved = ry.clone();
        for (vi, &(v, _)) in ry.iter().enumerate() {
            // An earlier vertex within the tolerance, else the nearest point of an earlier
            // segment within it.
            let mut best: Option<Snap> = None;
            for rx in rs.iter().take(y) {
                for &(q, _) in rx {
                    let d = (q - v).length();
                    if d <= CURVE_TOUCH_MM && best.is_none_or(|b| d < b.0) {
                        best = Some((d, q, None));
                    }
                }
            }
            if best.is_none() {
                for (x, rx) in rs.iter().enumerate().take(y) {
                    for (k, s) in segs(rx).iter().enumerate() {
                        let f = foot(s, v);
                        let d = (f - v).length();
                        if d <= CURVE_TOUCH_MM && best.is_none_or(|b| d < b.0) {
                            best = Some((d, f, Some((x, k))));
                        }
                    }
                }
            }
            if let Some((_, q, on)) = best {
                if let Some(slot) = moved.get_mut(vi) {
                    slot.0 = q;
                }
                if let Some((x, k)) = on
                    && let Some(list) = adds.get_mut(x)
                {
                    list.push((k, q));
                }
            }
        }
        // Moving vertices onto one point can leave a segment of no length: drop its start.
        let mut kept: Ring = Vec::with_capacity(moved.len());
        let m_len = moved.len();
        for i in 0..m_len {
            let (Some(&cur), Some(&next)) = (moved.get(i), moved.get((i + 1) % m_len)) else {
                continue;
            };
            if (next.0 - cur.0).length() > NODE_EPS {
                kept.push(cur);
            }
        }
        // A curve that snapping collapses (fewer than two vertices left, or two joined by
        // straight segments) lay within the tolerance of the earlier curves everywhere: it is
        // absorbed by them, moving the union by less than the tolerance.
        if kept.len() < 2 || (kept.len() == 2 && kept.iter().all(|v| v.1 == 0.0)) {
            kept.clear();
        }
        if let Some(slot) = rs.get_mut(y) {
            *slot = kept;
        }
        for (x, list) in adds.into_iter().enumerate() {
            if let Some(rx) = rs.get_mut(x) {
                insert_all(rx, list);
            }
        }
    }
    // 2. Earlier vertices into later segments, and close interior approaches.
    for x in 0..n {
        for y in (x + 1)..n {
            let (Some(rx), Some(ry)) = (rs.get(x).cloned(), rs.get(y).cloned()) else {
                continue;
            };
            let (sx, sy) = (segs(&rx), segs(&ry));
            let mut add_x = Vec::new();
            let mut add_y = Vec::new();
            for &(v, _) in &rx {
                for (k, t) in sy.iter().enumerate() {
                    let d = (foot(t, v) - v).length();
                    if d <= CURVE_TOUCH_MM && d > NODE_EPS {
                        add_y.push((k, v));
                    }
                }
            }
            for (i, s) in sx.iter().enumerate() {
                for (k, t) in sy.iter().enumerate() {
                    if !crossings(s, t).is_empty() {
                        continue;
                    }
                    if let Some((p, q)) = closest_interior(s, t) {
                        let d = (p - q).length();
                        let far = |x: Vec2, s: &Seg| {
                            (x - s.a).length() > CURVE_TOUCH_MM
                                && (x - s.b).length() > CURVE_TOUCH_MM
                        };
                        if d <= CURVE_TOUCH_MM && far(p, s) && far(q, t) {
                            add_x.push((i, p));
                            add_y.push((k, p));
                        }
                    }
                }
            }
            if let Some(r) = rs.get_mut(x) {
                insert_all(r, add_x);
            }
            if let Some(r) = rs.get_mut(y) {
                insert_all(r, add_y);
            }
        }
    }
    // 3. Crossings between different curves.
    let mut all: Vec<(usize, usize, Seg)> = Vec::new();
    for (ci, r) in rs.iter().enumerate() {
        for (k, s) in segs(r).into_iter().enumerate() {
            all.push((ci, k, s));
        }
    }
    if all.len() > MAX_SEGMENTS {
        return Err(too_large(format!(
            "joining the curves needs more than {MAX_SEGMENTS} segments"
        )));
    }
    let boxes: Vec<[f64; 4]> = all.iter().map(|(_, _, s)| s.bbox(NODE_EPS)).collect();
    let mut adds: Vec<Vec<(usize, Vec2)>> = vec![Vec::new(); n];
    for (i, j) in box_pairs(&boxes, MAX_PAIRS).map_err(too_large)? {
        let (Some(&(ci, ki, si)), Some(&(cj, kj, sj))) = (all.get(i), all.get(j)) else {
            continue;
        };
        if ci == cj {
            continue;
        }
        for p in crossings(&si, &sj) {
            if let Some(l) = adds.get_mut(ci) {
                l.push((ki, p));
            }
            if let Some(l) = adds.get_mut(cj) {
                l.push((kj, p));
            }
        }
    }
    for (ci, list) in adds.into_iter().enumerate() {
        if let Some(r) = rs.get_mut(ci) {
            insert_all(r, list);
        }
    }
    // The arrangement: nodes and edges, coincident edges once.
    let mut nodes = Nodes::default();
    let mut edges: Vec<Edge> = Vec::new();
    // Edges by their lower and higher node; a piece whose bulge, seen from the lower node, is
    // within `BULGE_EPS` of one there is the same piece.
    let mut seen: BTreeMap<(usize, usize), Vec<(f64, usize)>> = BTreeMap::new();
    for (ci, r) in rs.iter().enumerate() {
        let curve = idx.get(ci).copied().unwrap_or(ci);
        for s in segs(r) {
            let (a, b) = (nodes.id(s.a), nodes.id(s.b));
            if a == b {
                continue;
            }
            // The same piece either way round: the bulge seen from the lower node.
            let (lo, hi, bl) = if a < b {
                (a, b, s.bulge)
            } else {
                (b, a, -s.bulge)
            };
            let same = seen
                .get(&(lo, hi))
                .and_then(|v| v.iter().find(|(b, _)| (b - bl).abs() <= BULGE_EPS))
                .map(|&(_, e)| e);
            match same.and_then(|e| edges.get_mut(e)) {
                Some(e) => {
                    e.curve = e.curve.min(curve);
                    if e.sole != Some(ci) {
                        e.sole = None;
                    }
                }
                None => {
                    seen.entry((lo, hi)).or_default().push((bl, edges.len()));
                    edges.push(Edge {
                        a,
                        b,
                        bulge: s.bulge,
                        curve,
                        sole: Some(ci),
                    });
                }
            }
        }
    }
    // Which edges bound the union, its side on their left.
    let mut polys: Vec<Polyline> = Vec::with_capacity(rs.len());
    for r in rs.iter().filter(|r| !r.is_empty()) {
        let c = Polyline::new(r.iter().map(|&(p, b)| Vertex::arc(p, b)).collect(), true).map_err(
            |e| {
                Error::new(
                    code::UNSUPPORTED,
                    format!("{at}/geometry"),
                    format!(
                        "joining contours {}: a contour after snapping: {e}",
                        list(idx)
                    ),
                )
            },
        )?;
        polys.push(c);
    }
    let covered = |p: Vec2| polys.iter().any(|c| inside(c, p));
    let mut bound: Vec<Edge> = Vec::new();
    for e in &edges {
        let s = Seg {
            a: nodes.at(e.a),
            b: nodes.at(e.b),
            bulge: e.bulge,
        };
        let (mid, left) = middle(&s);
        let delta = (seg_len(&s) * 1e-3).clamp(1e-8, 1e-6);
        match (covered(mid + left * delta), covered(mid - left * delta)) {
            (true, false) => bound.push(*e),
            (false, true) => bound.push(Edge {
                a: e.b,
                b: e.a,
                bulge: -e.bulge,
                curve: e.curve,
                sole: e.sole,
            }),
            _ => {}
        }
    }
    let collapsed = rs.iter().map(Vec::is_empty).collect();
    Ok((bound, nodes, collapsed))
}

/// Whether the closed curve `inner` lies inside `outer`, which it touches (D99 (b)): no part
/// of `inner`'s own edges on the boundary of the two's union lies farther than
/// [`CURVE_TOUCH_MM`] from `outer` (edges they share do not count, nor does a sliver that
/// snapping bent out by less than the tolerance), and snapping did not collapse it. Decided
/// from the union, so it depends neither on sample points of the curves nor on where they are
/// split; each such edge is walked at half the tolerance, which bounds its distance to `outer`
/// everywhere between.
fn lies_inside(inner: &Ring, outer: &Ring, at: &str) -> Result<bool, Error> {
    let (bound, nodes, collapsed) = arrange(&[outer.clone(), inner.clone()], &[0, 1], at)?;
    if collapsed.get(1).copied().unwrap_or(true) {
        return Ok(false);
    }
    let os = segs(outer);
    let near = |p: Vec2| {
        os.iter()
            .any(|s| (foot(s, p) - p).length() <= CURVE_TOUCH_MM / 2.0)
    };
    let mut work = 0usize;
    for e in bound.iter().filter(|e| e.sole == Some(1)) {
        let sg = Seg {
            a: nodes.at(e.a),
            b: nodes.at(e.b),
            bulge: e.bulge,
        };
        let len = seg_len(&sg);
        let n = (len / (CURVE_TOUCH_MM / 2.0)).ceil() as usize;
        work = work.saturating_add(n.saturating_add(1).saturating_mul(os.len()));
        if work > MAX_SNAP_WORK {
            return Err(Error::new(
                code::TOO_LARGE,
                format!("{at}/geometry"),
                format!(
                    "judging whether a contour lies inside another passes {MAX_SNAP_WORK} comparisons"
                ),
            ));
        }
        for i in 0..=n {
            let d = if n == 0 {
                0.0
            } else {
                len * i as f64 / n as f64
            };
            if !near(point_along(&sg, false, d)) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// A closed chain of edges (indices into `bound`) cut wherever it touches itself: two of its
/// nodes within [`CURVE_TOUCH_MM`] (the same node included) that lie more than four times that
/// apart along it, the rule a curve touching itself is refused by. Each cut gives two shorter
/// chains, the jump between the two nodes closing each.
fn split_pinched(chain: &[usize], bound: &[Edge], nodes: &Nodes) -> Vec<Vec<usize>> {
    let mut todo = vec![chain.to_vec()];
    let mut out = Vec::new();
    // Each cut makes two shorter chains, so at most `chain.len()` cuts.
    for _ in 0..=chain.len().saturating_mul(2) {
        let Some(c) = todo.pop() else { break };
        match pinch(&c, bound, nodes) {
            Some((j, i)) => {
                let inner: Vec<usize> = c.get(j..i).map(<[usize]>::to_vec).unwrap_or_default();
                let mut outer: Vec<usize> = c.get(..j).map(<[usize]>::to_vec).unwrap_or_default();
                outer.extend(c.get(i..).into_iter().flatten().copied());
                todo.push(inner);
                todo.push(outer);
            }
            None => out.push(c),
        }
    }
    out.extend(todo);
    out
}

/// The first pair of positions `(j, i)`, `j < i`, where the chain touches itself (see
/// [`split_pinched`]), found through a grid of the touch tolerance.
fn pinch(c: &[usize], bound: &[Edge], nodes: &Nodes) -> Option<(usize, usize)> {
    let mut at = Vec::with_capacity(c.len());
    let mut len = Vec::with_capacity(c.len());
    let mut total = 0.0;
    for &k in c {
        let e = bound.get(k)?;
        at.push(nodes.at(e.a));
        len.push(total);
        total += seg_len(&Seg {
            a: nodes.at(e.a),
            b: nodes.at(e.b),
            bulge: e.bulge,
        });
    }
    let cell = |p: Vec2| {
        (
            (p.x / CURVE_TOUCH_MM).floor() as i64,
            (p.y / CURVE_TOUCH_MM).floor() as i64,
        )
    };
    let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, &p) in at.iter().enumerate() {
        let (cx, cy) = cell(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let key = (cx.saturating_add(dx), cy.saturating_add(dy));
                for &j in grid.get(&key).into_iter().flatten() {
                    let (Some(&q), Some(&lj), Some(&li)) = (at.get(j), len.get(j), len.get(i))
                    else {
                        continue;
                    };
                    let apart = (li - lj).min(total - (li - lj));
                    if (p - q).length() <= CURVE_TOUCH_MM && apart > 4.0 * CURVE_TOUCH_MM {
                        return Some((j, i));
                    }
                }
            }
        }
        grid.entry((cx, cy)).or_default().push(i);
    }
    None
}

/// The boundary edges with the nodes near a junction (a node where more than two boundary
/// edges meet) merged into it: every node within [`CURVE_TOUCH_MM`] of a junction becomes that
/// junction, and an edge whose ends become one node is dropped. So the turns at a junction never
/// see an edge shorter than the touch tolerance. Nodes along a finely divided curve, away from
/// junctions, are left alone (merging them in a chain would collapse the curve).
fn cluster(bound: &[Edge], nodes: &Nodes) -> Vec<Edge> {
    let mut degree: BTreeMap<usize, usize> = BTreeMap::new();
    for e in bound {
        *degree.entry(e.a).or_default() += 1;
        *degree.entry(e.b).or_default() += 1;
    }
    let junctions: Vec<usize> = degree
        .iter()
        .filter(|&(_, &d)| d > 2)
        .map(|(&n, _)| n)
        .collect();
    if junctions.is_empty() {
        return bound.to_vec();
    }
    // Junctions within the tolerance of each other are one; then every node joins the nearest
    // junction within the tolerance.
    let mut rep: BTreeMap<usize, usize> = BTreeMap::new();
    for &j in &junctions {
        let pj = nodes.at(j);
        let to = junctions
            .iter()
            .copied()
            .filter(|&k| (nodes.at(k) - pj).length() <= CURVE_TOUCH_MM)
            .min()
            .unwrap_or(j);
        let to = rep.get(&to).copied().unwrap_or(to);
        rep.insert(j, to);
    }
    for &n in degree.keys() {
        if rep.contains_key(&n) {
            continue;
        }
        let pn = nodes.at(n);
        if let Some(&j) = junctions
            .iter()
            .filter(|&&k| (nodes.at(k) - pn).length() <= CURVE_TOUCH_MM)
            .min_by(|&&x, &&y| {
                (nodes.at(x) - pn)
                    .length()
                    .total_cmp(&(nodes.at(y) - pn).length())
            })
        {
            rep.insert(n, rep.get(&j).copied().unwrap_or(j));
        }
    }
    bound
        .iter()
        .map(|e| Edge {
            a: rep.get(&e.a).copied().unwrap_or(e.a),
            b: rep.get(&e.b).copied().unwrap_or(e.b),
            ..*e
        })
        .filter(|e| e.a != e.b)
        .collect()
}

/// The signed curvature of a segment (1/r, positive turning left; 0 for a line).
fn curvature(s: &Seg) -> f64 {
    s.arc().map_or(0.0, |a| a.sweep.signum() / a.r)
}

/// The point `d` along a segment from its start, or (`back`) from its end towards its start.
fn point_along(sg: &Seg, back: bool, d: f64) -> Vec2 {
    match sg.arc() {
        None => {
            let v = sg.b - sg.a;
            let u = v * (1.0 / v.length().max(f64::MIN_POSITIVE));
            if back { sg.b - u * d } else { sg.a + u * d }
        }
        Some(a) => {
            let dt = a.sweep.signum() * d / a.r;
            let t = if back {
                a.start + a.sweep - dt
            } else {
                a.start + dt
            };
            point_at(&a, t)
        }
    }
}

/// The clockwise angle in `[0, 2π)` from direction `from` to direction `to`.
fn clockwise(from: Vec2, to: Vec2) -> f64 {
    let ccw = m::atan2(from.cross(to), from.dot(to));
    if ccw > 0.0 { 2.0 * m::PI - ccw } else { -ccw }
}

/// How far along the edges (mm, at most) a node's turn is decided: far enough that edges
/// leaving tangent apart by curvature (by `d²·Δκ/2`) separate by much more than rounding,
/// near enough that no other node lies between.
const TURN_ALONG: f64 = 1e-3;

/// The boundary edges (inside on their left) linked into closed loops: at each node the edge
/// leaving furthest to the right of the way back, so loops that touch at a node stay apart.
/// Each loop comes with the lowest curve index of its edges. An edge left over that does not
/// close is an error (the suffix of its message).
fn link(bound: &[Edge], nodes: &Nodes) -> Result<Vec<(usize, Polyline)>, String> {
    let mut from: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, e) in bound.iter().enumerate() {
        from.entry(e.a).or_default().push(i);
    }
    let seg_of = |e: &Edge| Seg {
        a: nodes.at(e.a),
        b: nodes.at(e.b),
        bulge: e.bulge,
    };
    let mut used = vec![false; bound.len()];
    let mut loops = Vec::new();
    for start in 0..bound.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut chain = vec![start];
        if let Some(u) = used.get_mut(start) {
            *u = true;
        }
        let mut cur = start;
        let mut closed = false;
        for _ in 0..=bound.len() {
            let Some(e) = bound.get(cur) else { break };
            let s_in = seg_of(e);
            let node = nodes.at(e.b);
            let cands: Vec<usize> = from
                .get(&e.b)
                .into_iter()
                .flatten()
                .copied()
                .filter(|&k| k == start || !used.get(k).copied().unwrap_or(true))
                .collect();
            // Decided a short way along the edges, not by tangents: edges leaving tangent to
            // each other (or to the way back) separate by their curvature there, by far more
            // than the rounding of their directions.
            let d = cands
                .iter()
                .filter_map(|&k| bound.get(k))
                .map(|x| seg_len(&seg_of(x)))
                .fold(seg_len(&s_in), f64::min)
                .min(4.0 * TURN_ALONG)
                / 4.0;
            let back = point_along(&s_in, true, d) - node;
            let next = cands.into_iter().min_by(|&p, &q| {
                let key = |k: usize| {
                    bound.get(k).map_or((f64::INFINITY, 0.0), |x| {
                        let sx = seg_of(x);
                        (
                            clockwise(back, point_along(&sx, false, d) - node),
                            -curvature(&sx),
                        )
                    })
                };
                let ((ap, kp), (aq, kq)) = (key(p), key(q));
                ap.total_cmp(&aq).then(kp.total_cmp(&kq)).then(p.cmp(&q))
            });
            match next {
                Some(k) if k == start => {
                    closed = true;
                    break;
                }
                Some(k) => {
                    if let Some(u) = used.get_mut(k) {
                        *u = true;
                    }
                    chain.push(k);
                    cur = k;
                }
                None => break,
            }
        }
        if !closed {
            return Err(" does not close into loops".to_string());
        }
        // Contact at a point leaves regions apart: a loop through one node twice is two
        // loops there, whichever way the turns went.
        for piece in split_pinched(&chain, bound, nodes) {
            let verts: Vec<Vertex> = piece
                .iter()
                .filter_map(|&k| bound.get(k))
                .map(|e| Vertex::arc(nodes.at(e.a), e.bulge))
                .collect();
            let low = piece
                .iter()
                .filter_map(|&k| bound.get(k).map(|e| e.curve))
                .min()
                .unwrap_or(0);
            match Polyline::new(verts, true) {
                Ok(p) => loops.push((low, p)),
                // Two straight edges back and forth: no area, nothing to bound.
                Err(pathcraft_geom::GeomError::TooFewVertices) => {}
                Err(e) => return Err(format!(": {e}")),
            }
        }
    }
    Ok(loops)
}

/// The curves as contour numbers, counted from 1 as the app shows them (indices stay 0-based in
/// data and locations).
fn list(idx: &[usize]) -> String {
    idx.iter()
        .map(|i| i.saturating_add(1).to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The groups of curves that cross, overlap or touch (within [`CURVE_TOUCH_MM`]),
/// transitively, each in curve order and the groups in the order of their first curve; and for
/// every pair of curves in direct contact (lower index first) a point of contact.
#[allow(clippy::type_complexity)]
fn groups(
    rings: &[Ring],
    at: &str,
) -> Result<(Vec<Vec<usize>>, BTreeMap<(usize, usize), Vec2>), Error> {
    let geometry = format!("{at}/geometry");
    let mut all: Vec<(usize, Seg)> = Vec::new();
    for (ci, r) in rings.iter().enumerate() {
        for s in segs(r) {
            all.push((ci, s));
        }
    }
    if all.len() > MAX_SEGMENTS {
        return Err(Error::new(
            code::TOO_LARGE,
            geometry,
            format!("joining the curves needs more than {MAX_SEGMENTS} segments"),
        ));
    }
    let boxes: Vec<[f64; 4]> = all.iter().map(|(_, s)| s.bbox(CURVE_TOUCH_MM)).collect();
    let mut contacts: BTreeMap<(usize, usize), Vec2> = BTreeMap::new();
    for (i, j) in box_pairs(&boxes, MAX_PAIRS)
        .map_err(|m| Error::new(code::TOO_LARGE, geometry.clone(), m))?
    {
        let (Some(&(ci, si)), Some(&(cj, sj))) = (all.get(i), all.get(j)) else {
            continue;
        };
        let key = (ci.min(cj), ci.max(cj));
        if ci == cj || contacts.contains_key(&key) {
            continue;
        }
        if let Some(p) = contact(&si, &sj) {
            contacts.insert(key, p);
        }
    }
    let mut parent: Vec<usize> = (0..rings.len()).collect();
    fn root(p: &[usize], mut i: usize) -> usize {
        for _ in 0..p.len() {
            let up = p.get(i).copied().unwrap_or(i);
            if up == i {
                break;
            }
            i = up;
        }
        i
    }
    for &(a, b) in contacts.keys() {
        let (ra, rb) = (root(&parent, a), root(&parent, b));
        if ra != rb
            && let Some(p) = parent.get_mut(ra.max(rb))
        {
            *p = ra.min(rb);
        }
    }
    let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for k in 0..rings.len() {
        by_root.entry(root(&parent, k)).or_default().push(k);
    }
    Ok((by_root.into_values().collect(), contacts))
}

/// A point on the closed curve that no other curve of the drawing passes through, for the
/// nesting test: the middle of its longest segment. Union loops meet other loops only at nodes
/// (point contact), never at a segment's middle, so the point decides which loops hold it.
pub(crate) fn probe(c: &Polyline) -> Option<Vec2> {
    segs(&ring_of(c))
        .iter()
        .max_by(|a, b| seg_len(a).total_cmp(&seg_len(b)))
        .map(|s| middle(s).0)
}

/// The groups of more than one curve that `join` reads as one (curve indices `idx`), in the
/// order of their lowest index: what the `curves_joined` diagnostic names.
pub(crate) fn joined(
    loops: &[&Polyline],
    idx: &[usize],
    at: &str,
) -> Result<Vec<Vec<usize>>, Error> {
    let rings: Vec<Ring> = loops.iter().map(|c| ring_of(c)).collect();
    let (groups, _) = groups(&rings, at)?;
    let mut out: Vec<Vec<usize>> = groups
        .into_iter()
        .filter(|g| g.len() > 1)
        .map(|g| {
            let mut v: Vec<usize> = g.into_iter().filter_map(|k| idx.get(k).copied()).collect();
            v.sort_unstable();
            v
        })
        .collect();
    out.sort();
    Ok(out)
}

/// The closed curves `loops` (curve indices `idx`) with the groups that cross, overlap or touch
/// replaced by their unions, each loop with the lowest curve index it holds, in that order.
pub(crate) fn join(
    loops: &[&Polyline],
    idx: &[usize],
    at: &str,
) -> Result<Vec<(usize, Polyline)>, Error> {
    let geometry = format!("{at}/geometry");
    let rings: Vec<Ring> = loops.iter().map(|c| ring_of(c)).collect();
    let count: usize = rings.iter().map(Vec::len).sum();
    if count > MAX_SEGMENTS {
        return Err(Error::new(
            code::TOO_LARGE,
            geometry,
            format!("joining the curves needs more than {MAX_SEGMENTS} segments"),
        ));
    }
    // A curve whose whole extent lies within the touch tolerance cannot be read at it: every
    // point of it touches every other.
    for (k, r) in rings.iter().enumerate() {
        let b = segs(r).iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |b, x| {
                let c = x.bbox(0.0);
                [
                    b[0].min(c[0]),
                    b[1].min(c[1]),
                    b[2].max(c[2]),
                    b[3].max(c[3]),
                ]
            },
        );
        if b[2] - b[0] <= CURVE_TOUCH_MM && b[3] - b[1] <= CURVE_TOUCH_MM {
            return Err(Error::new(
                code::INVALID_VALUE,
                geometry,
                format!(
                    "contour {} lies within {} mm, the touch tolerance: `overlaps: join` cannot read it",
                    idx.get(k).copied().unwrap_or(k).saturating_add(1),
                    CURVE_TOUCH_MM
                ),
            ));
        }
    }
    // A curve that crosses itself is refused, even under `join`.
    for (k, r) in rings.iter().enumerate() {
        if crosses_itself(r).map_err(|m| Error::new(code::TOO_LARGE, geometry.clone(), m))? {
            return Err(Error::new(
                code::CROSSING_CURVES,
                geometry,
                format!(
                    "contour {} crosses or touches itself; `overlaps: join` joins different contours only",
                    idx.get(k).copied().unwrap_or(k).saturating_add(1)
                ),
            ));
        }
    }
    let (groups, contacts) = groups(&rings, at)?;
    // A group must not mix holes and solids: each curve's even-odd depth among the curves it
    // neither crosses nor touches, compared along every contact.
    let depth = |k: usize| -> usize {
        let Some(probe) = rings.get(k).and_then(|r| r.first()).map(|v| v.0) else {
            return 0;
        };
        loops
            .iter()
            .enumerate()
            .filter(|&(j, c)| {
                j != k && !contacts.contains_key(&(k.min(j), k.max(j))) && inside(c, probe)
            })
            .count()
    };
    let mut parity: BTreeMap<usize, usize> = BTreeMap::new();
    for members in groups.iter().filter(|g| g.len() > 1) {
        for &k in members {
            parity.insert(k, depth(k) % 2);
        }
    }
    let name = |k: usize| idx.get(k).copied().unwrap_or(k).saturating_add(1);
    for (&(a, b), p) in &contacts {
        let (pa, pb) = (parity.get(&a), parity.get(&b));
        if pa != pb {
            let (hole, other) = if pa == Some(&1) { (a, b) } else { (b, a) };
            return Err(Error::new(
                code::CROSSING_CURVES,
                geometry,
                format!(
                    "contour {}, a hole of the drawing, crosses or touches contour {} at ({}, {}); `overlaps: join` cannot tell whether the hole stays open",
                    name(hole),
                    name(other),
                    p.x,
                    p.y
                ),
            ));
        }
    }
    // D99 (b): a curve of a group lying inside another of it and touching it, even at a
    // point (a counter touching its outline): the union cannot tell whether it stays a hole.
    for (&(a, b), p) in &contacts {
        for (inner, outer) in [(a, b), (b, a)] {
            if let (Some(ri), Some(ro)) = (rings.get(inner), rings.get(outer))
                && lies_inside(ri, ro, at)?
            {
                return Err(Error::new(
                    code::CROSSING_CURVES,
                    geometry,
                    format!(
                        "contour {} lies inside contour {} and touches it at ({}, {}); `overlaps: join` cannot tell whether it stays a hole",
                        name(inner),
                        name(outer),
                        p.x,
                        p.y
                    ),
                ));
            }
        }
    }
    // D99 (a): a curve in no group lying inside two or more curves of one group (inside their
    // overlap): the union cannot tell whether it is a hole.
    for members in groups.iter().filter(|g| g.len() == 1) {
        let Some(&k) = members.first() else { continue };
        let Some(p) = loops.get(k).and_then(|c| probe(c)) else {
            continue;
        };
        for g in groups.iter().filter(|g| g.len() > 1) {
            let over: Vec<usize> = g
                .iter()
                .copied()
                .filter(|&j| loops.get(j).is_some_and(|c| inside(c, p)))
                .collect();
            if over.len() >= 2 {
                return Err(Error::new(
                    code::CROSSING_CURVES,
                    geometry,
                    format!(
                        "contour {} lies inside where contours {} overlap, at ({}, {}); `overlaps: join` cannot tell whether it is a hole",
                        name(k),
                        over.iter()
                            .map(|&j| name(j).to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                        p.x,
                        p.y
                    ),
                ));
            }
        }
    }
    let mut out: Vec<(usize, Polyline)> = Vec::new();
    for members in &groups {
        if let [k] = members.as_slice() {
            if let (Some(c), Some(&i)) = (loops.get(*k), idx.get(*k)) {
                out.push((i, (*c).clone()));
            }
            continue;
        }
        let rs: Vec<Ring> = members
            .iter()
            .filter_map(|&k| rings.get(k).cloned())
            .collect();
        let ids: Vec<usize> = members
            .iter()
            .filter_map(|&k| idx.get(k).copied())
            .collect();
        out.extend(union_group(&rs, &ids, at)?);
    }
    out.sort_by_key(|(i, _)| *i);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select::RegionRef;
    use crate::select::regions_with;
    use pathcraft_job::Overlaps;
    use pathcraft_job::Selection;

    fn poly(pts: &[(f64, f64, f64)]) -> Polyline {
        Polyline::new(
            pts.iter()
                .map(|&(x, y, b)| Vertex::arc(Vec2::new(x, y), b))
                .collect(),
            true,
        )
        .expect("a valid curve")
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
        poly(&[(x0, y0, 0.0), (x1, y0, 0.0), (x1, y1, 0.0), (x0, y1, 0.0)])
    }

    /// A circle of radius `r` about `(cx, cy)` as two half arcs.
    fn round(cx: f64, cy: f64, r: f64) -> Polyline {
        poly(&[(cx - r, cy, 1.0), (cx + r, cy, 1.0)])
    }

    fn join_all(curves: &[Polyline]) -> Result<Vec<RegionRef>, Error> {
        regions_with(curves, &Selection::All, Overlaps::Join, "/op")
    }

    fn area(c: &Polyline) -> f64 {
        c.signed_area().expect("an area")
    }

    /// A region's area: its outer boundary less its holes.
    fn region_area(r: &RegionRef) -> f64 {
        area(&r.outer) + r.holes.iter().map(area).sum::<f64>()
    }

    /// The constant is the owner's value in `oracle/tolerances.json`.
    #[test]
    fn the_touch_tolerance_is_the_owners() {
        let t = pathcraft_oracle::Tolerances::owner().expect("the owner's tolerances");
        assert_eq!(t.curve_touch_mm, CURVE_TOUCH_MM);
    }

    /// The shape of #467: an outer rectangle with two overlapping rectangles inside. Under
    /// `join` the two read as one hole, their union (2000 mm²), in the outer one; under
    /// `refuse` the reading is the even-odd one of today.
    #[test]
    fn two_overlapping_rectangles_in_an_outline_are_one_hole() {
        let curves = vec![
            rect(0.0, 0.0, 100.0, 60.0),
            rect(10.0, 10.0, 50.0, 40.0),
            rect(30.0, 20.0, 70.0, 50.0),
        ];
        let r = order_free(&curves).expect("joined");
        assert_eq!(r.len(), 1, "{r:?}");
        let r0 = r.first().expect("a region");
        assert_eq!(r0.outer, curves[0]);
        assert_eq!(r0.holes.len(), 1);
        assert!(
            (area(&r0.holes[0]) + 2000.0).abs() < 1e-9,
            "{}",
            area(&r0.holes[0])
        );
        assert!((region_area(r0) - 4000.0).abs() < 1e-9);
        // Refuse reads every curve by even-odd nesting, as before.
        let before = regions_with(&curves, &Selection::All, Overlaps::Refuse, "/op").expect("read");
        assert_eq!(
            before,
            crate::select::regions(&curves, &Selection::All, "/op").expect("read")
        );
    }

    /// Two squares side by side: a gap just under the touch tolerance closes (one region, the
    /// gap's area included), one just over it stays (two regions), and a shared edge joins.
    #[test]
    fn a_gap_under_the_touch_tolerance_closes_and_one_over_it_stays() {
        for (gap, want) in [(0.0, 1), (0.0019, 1), (0.0021, 2), (0.01, 2)] {
            let curves = vec![
                rect(0.0, 0.0, 10.0, 10.0),
                rect(10.0 + gap, 0.0, 20.0 + gap, 10.0),
            ];
            let r = order_free(&curves).expect("joined");
            assert_eq!(r.len(), want, "gap {gap}: {r:?}");
            let total: f64 = r.iter().map(region_area).sum();
            let expect = if want == 1 { 200.0 + 10.0 * gap } else { 200.0 };
            assert!(
                (total - expect).abs() < 1e-6,
                "gap {gap}: {total} against {expect}"
            );
        }
    }

    /// Overlapping circles join into one region with the lens counted once; circles that touch
    /// at a point (within the tolerance) stay two regions meeting there.
    #[test]
    fn circles_join_by_their_overlap_and_touch_at_a_point() {
        let r = order_free(&[round(0.0, 0.0, 5.0), round(8.0, 0.0, 5.0)]).expect("joined");
        assert_eq!(r.len(), 1, "{r:?}");
        // Two discs less their lens: d = 8, r = 5.
        let (d, rr) = (8.0_f64, 5.0_f64);
        let lens =
            2.0 * rr * rr * m::acos(d / (2.0 * rr)) - 0.5 * d * (4.0 * rr * rr - d * d).sqrt();
        let want = 2.0 * m::PI * rr * rr - lens;
        assert!(
            (region_area(&r[0]) - want).abs() < 1e-9,
            "{}",
            region_area(&r[0])
        );
        for gap in [0.0, 0.001] {
            let r = order_free(&[round(0.0, 0.0, 5.0), round(10.0 + gap, 0.0, 5.0)]).expect("read");
            assert_eq!(r.len(), 2, "gap {gap}: {r:?}");
            // Snapping moves the second circle's end onto the first's by the gap, which scales
            // its half arcs: the area changes by at most the perimeter times the tolerance.
            let slack = if gap == 0.0 {
                1e-9
            } else {
                10.0 * m::PI * CURVE_TOUCH_MM
            };
            for x in &r {
                assert!(
                    (region_area(x) - 25.0 * m::PI).abs() < slack,
                    "{}",
                    region_area(x)
                );
            }
        }
    }

    /// A curve that crosses itself is refused under `join`, located at the operation's
    /// geometry and naming the curve; `refuse` reads it by even-odd crossing as before.
    #[test]
    fn a_curve_that_crosses_itself_is_refused_under_join() {
        // A pentagon whose third edge runs back across its first (area 35 mm²).
        let crossed = poly(&[
            (0.0, 0.0, 0.0),
            (10.0, 0.0, 0.0),
            (10.0, 10.0, 0.0),
            (4.0, -3.0, 0.0),
            (0.0, 10.0, 0.0),
        ]);
        let curves = vec![rect(-20.0, -20.0, -10.0, -10.0), crossed];
        let e = order_free(&curves).expect_err("refused");
        assert_eq!(e.code, code::CROSSING_CURVES);
        assert!(e.message.contains("contour 2 crosses"), "{}", e.message);
        assert!(regions_with(&curves, &Selection::All, Overlaps::Refuse, "/op").is_ok());
    }

    /// A counter that touches nothing stays a hole: the `o` of a word whose letters overlap.
    /// The outline crossing a neighbour joins it; the counter inside nests as before.
    #[test]
    fn a_counter_that_touches_nothing_stays_a_hole() {
        let curves = vec![
            rect(0.0, 0.0, 10.0, 10.0), // the `o`'s outline
            rect(3.0, 3.0, 7.0, 7.0),   // its counter
            rect(9.0, 0.0, 15.0, 10.0), // the next letter, overlapping the outline
        ];
        let r = order_free(&curves).expect("joined");
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].holes.len(), 1);
        assert_eq!(r[0].holes[0], curves[1].reversed());
        assert!((region_area(&r[0]) - (150.0 - 16.0)).abs() < 1e-9);
    }

    /// An arc's box holds only its sweep: one circle drawn as 6400 arcs has few box pairs
    /// and is read, as without `join`.
    #[test]
    fn a_circle_of_many_arcs_is_read() {
        let n = 6400usize;
        let b = m::tan(2.0 * m::PI / n as f64 / 4.0);
        let c = poly(
            &(0..n)
                .map(|i| {
                    let t = 2.0 * m::PI * i as f64 / n as f64;
                    (10.0 * m::cos(t), 10.0 * m::sin(t), b)
                })
                .collect::<Vec<_>>(),
        );
        let r = join_all(&[c]).expect("read");
        assert!((region_area(&r[0]) - 100.0 * m::PI).abs() < 1e-6);
    }

    /// A group too large to snap is `too_large`, never a partial reading: two overlapping
    /// circles of 4000 chords each compare 64 M pairs, past the 50 M bound.
    #[test]
    fn a_group_too_large_to_snap_is_refused() {
        let ngon = |cx: f64, k: usize| {
            poly(
                &(0..k)
                    .map(|i| {
                        let t = 2.0 * m::PI * i as f64 / k as f64;
                        (cx + 10.0 * m::cos(t), 10.0 * m::sin(t), 0.0)
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let e = join_all(&[ngon(0.0, 4000), ngon(5.0, 4000)]).expect_err("too large");
        assert_eq!(e.code, code::TOO_LARGE);
        // A smaller pair joins.
        assert_eq!(
            join_all(&[ngon(0.0, 400), ngon(5.0, 400)])
                .expect("joined")
                .len(),
            1
        );
    }

    /// An `o` whose counter a stroke crosses (the stroke crossing the outline too) mixes a hole
    /// and a solid: refused, naming the counter, the stroke and a point of contact. A stroke
    /// overlapping only the outline joins it, and the counter stays open.
    #[test]
    fn a_counter_crossed_by_a_stroke_is_refused_and_one_left_alone_stays_open() {
        let crossed = vec![
            rect(0.0, 0.0, 10.0, 10.0), // 0: the `o`'s outline
            rect(3.0, 3.0, 7.0, 7.0),   // 1: its counter
            rect(5.0, -2.0, 6.0, 12.0), // 2: a stroke through outline and counter
        ];
        let e = order_free(&crossed).expect_err("refused");
        assert_eq!(e.code, code::CROSSING_CURVES);
        assert_eq!(e.pointer, "/op/geometry");
        assert!(
            e.message
                .starts_with("contour 2, a hole of the drawing, crosses or touches contour 3 at ("),
            "{}",
            e.message
        );
        // The same stroke beside the counter, crossing only the outline.
        let beside = vec![
            rect(0.0, 0.0, 10.0, 10.0),
            rect(3.0, 3.0, 7.0, 7.0),
            rect(8.0, -2.0, 9.0, 12.0),
        ];
        let r = order_free(&beside).expect("joined");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].holes, vec![beside[1].reversed()]);
        // 100 + the stroke's two ends outside (2 × 1 × 2), less the counter.
        assert!((region_area(&r[0]) - (104.0 - 16.0)).abs() < 1e-9);
    }

    /// The groups `curves_joined` names: groups of more than one curve, by their lowest index;
    /// the selection by curves reads only the chosen ones.
    #[test]
    fn joined_groups_name_the_curves_read_as_one() {
        let curves = vec![
            rect(50.0, 0.0, 60.0, 10.0), // 0: alone
            rect(0.0, 0.0, 10.0, 10.0),  // 1
            rect(20.0, 0.0, 30.0, 10.0), // 2
            rect(5.0, 5.0, 15.0, 15.0),  // 3: joins 1
            rect(25.0, 5.0, 35.0, 15.0), // 4: joins 2
        ];
        let g = crate::select::joined_groups(&curves, &Selection::All, "/op").expect("read");
        assert_eq!(g, vec![vec![1, 3], vec![2, 4]]);
        let g = crate::select::joined_groups(&curves, &Selection::Curves(vec![4, 1, 2]), "/op")
            .expect("read");
        assert_eq!(g, vec![vec![2, 4]]);
    }

    /// Random rectangles and circles: the regions' area agrees with a count on a fine grid of
    /// the points that an odd number of groups cover (each group the union of its curves, the
    /// groups nested even-odd). A layout that mixes a hole and a solid is refused instead.
    #[test]
    fn random_overlaps_agree_with_a_grid_count() {
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let (mut joined, mut refused) = (0, 0);
        for _ in 0..40 {
            let curves: Vec<Polyline> = (0..4)
                .map(|_| {
                    let (x, y) = (2.0 + 16.0 * next(), 2.0 + 16.0 * next());
                    let (w, h) = (1.0 + 7.0 * next(), 1.0 + 7.0 * next());
                    if next() < 0.5 {
                        rect(x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0)
                    } else {
                        round(x, y, w / 2.0)
                    }
                })
                .collect();
            // A curve in no group inside two or more curves of one group is refused (D99 (a)).
            let refs: Vec<&Polyline> = curves.iter().collect();
            let all_groups = joined_of(&refs);
            let in_overlap = all_groups.iter().filter(|g| g.len() == 1).any(|g| {
                let Some(p) = g.first().and_then(|&k| probe(&curves[k])) else {
                    return false;
                };
                all_groups
                    .iter()
                    .filter(|h| h.len() > 1)
                    .any(|h| h.iter().filter(|&&j| inside(&curves[j], p)).count() >= 2)
            });
            if in_overlap {
                let e = join_all(&curves).expect_err("refused");
                assert_eq!(e.code, code::CROSSING_CURVES, "{}", e.message);
                refused += 1;
                continue;
            }
            let regions = match join_all(&curves) {
                Ok(r) => r,
                Err(e) => {
                    assert_eq!(e.code, code::CROSSING_CURVES, "{}", e.message);
                    refused += 1;
                    continue;
                }
            };
            joined += 1;
            let area: f64 = regions.iter().map(region_area).sum();
            let groups = joined_of(&refs);
            let (n, cell) = (300usize, 24.0 / 300.0);
            let mut count = 0usize;
            for i in 0..n {
                for j in 0..n {
                    let p = Vec2::new((i as f64 + 0.5) * cell - 2.0, (j as f64 + 0.5) * cell - 2.0);
                    let covering = groups
                        .iter()
                        .filter(|g| {
                            g.iter()
                                .any(|&k| curves.get(k).is_some_and(|c| inside(c, p)))
                        })
                        .count();
                    count += covering % 2;
                }
            }
            let grid = count as f64 * cell * cell;
            // Only cells the curves pass through can count wrong, each by at most its area:
            // fewer than twice the perimeter over the cell.
            let perimeter: f64 = curves
                .iter()
                .flat_map(|c| segs(&ring_of(c)))
                .map(|s| seg_len(&s))
                .sum();
            assert!(
                (area - grid).abs() < 2.0 * perimeter * cell,
                "{area} against {grid}: {curves:?}"
            );
        }
        assert!(
            joined > 20 && refused < 20,
            "{joined} joined, {refused} refused"
        );
    }

    /// Every group, singletons included, by curve index.
    fn joined_of(loops: &[&Polyline]) -> Vec<Vec<usize>> {
        let rings: Vec<Ring> = loops.iter().map(|c| ring_of(c)).collect();
        groups(&rings, "/op").expect("groups").0
    }

    /// Regions come in the order of the lowest curve index in their outer boundary, and the
    /// selection by curves joins only the chosen curves.
    #[test]
    fn regions_are_ordered_by_their_lowest_curve() {
        let curves = vec![
            rect(50.0, 0.0, 60.0, 10.0), // 0: alone
            rect(0.0, 0.0, 10.0, 10.0),  // 1
            rect(5.0, 5.0, 15.0, 15.0),  // 2: joins 1
        ];
        let r = order_free(&curves).expect("joined");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].outer, curves[0]);
        assert!((region_area(&r[1]) - 175.0).abs() < 1e-9);
        let only = regions_with(
            &curves,
            &Selection::Curves(vec![2, 0]),
            Overlaps::Join,
            "/op",
        )
        .expect("read");
        assert_eq!(only.len(), 2);
    }

    /// Every order of `items` (Heap's algorithm), for at most a handful of items.
    fn orders<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
        fn go<T: Clone>(k: usize, v: &mut Vec<T>, out: &mut Vec<Vec<T>>) {
            if k <= 1 {
                out.push(v.clone());
                return;
            }
            for i in 0..k {
                go(k - 1, v, out);
                let j = if k.is_multiple_of(2) { i } else { 0 };
                v.swap(j, k - 1);
            }
        }
        let mut out = Vec::new();
        go(items.len(), &mut items.to_vec(), &mut out);
        out
    }

    /// The reading does not depend on the curves' order in the file: every order gives the
    /// same outcome, the same number of regions and the same areas, within the perimeter times
    /// the touch tolerance (snapping moves the later curve onto the earlier). Returns the
    /// reading in the given order.
    fn order_free(curves: &[Polyline]) -> Result<Vec<RegionRef>, Error> {
        let summary = |r: &Result<Vec<RegionRef>, Error>| -> Result<Vec<f64>, &'static str> {
            match r {
                Ok(v) => {
                    let mut a: Vec<f64> = v.iter().map(region_area).collect();
                    a.sort_by(f64::total_cmp);
                    Ok(a)
                }
                Err(e) => Err(e.code),
            }
        };
        let perimeter: f64 = curves
            .iter()
            .flat_map(|c| segs(&ring_of(c)))
            .map(|s| seg_len(&s))
            .sum();
        let slack = (perimeter * CURVE_TOUCH_MM).max(1e-9);
        let first = join_all(curves);
        let want = summary(&first);
        for o in orders(curves) {
            let got = summary(&join_all(&o));
            match (&want, &got) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a.len(), b.len(), "{a:?} against {b:?} in {o:?}");
                    for (x, y) in a.iter().zip(b) {
                        assert!((x - y).abs() <= slack, "{a:?} against {b:?} in {o:?}");
                    }
                }
                (a, b) => assert_eq!(a, b, "in {o:?}"),
            }
        }
        first
    }

    /// Two squares meeting at one corner: two regions in every order. Each union loop may
    /// start at the shared corner, so nesting probes a point of the loop no other loop holds.
    #[test]
    fn squares_meeting_at_a_corner_stay_two_regions() {
        let a = poly(&[
            (10.0, 10.0, 0.0),
            (0.0, 10.0, 0.0),
            (0.0, 0.0, 0.0),
            (10.0, 0.0, 0.0),
        ]);
        let b = poly(&[
            (10.0, 10.0, 0.0),
            (20.0, 10.0, 0.0),
            (20.0, 20.0, 0.0),
            (10.0, 20.0, 0.0),
        ]);
        let r = order_free(&[a, b]).expect("read");
        assert_eq!(r.len(), 2, "{r:?}");
        for x in &r {
            assert!(x.holes.is_empty());
            assert!((region_area(x) - 100.0).abs() < 1e-9);
        }
    }

    /// A line tangent to an arc at one point: two regions in every order, also when the gap is
    /// under the touch tolerance (the snapped contact is a point).
    #[test]
    fn a_line_tangent_to_an_arc_keeps_two_regions() {
        let disc = 25.0 * m::PI;
        for (curves, areas) in [
            (
                vec![rect(0.0, 0.0, 10.0, 10.0), round(15.0, 5.0, 5.0)],
                [disc, 100.0],
            ),
            (
                vec![round(0.0, 0.0, 5.0), rect(5.0, -1.0, 7.0, 1.0)],
                [4.0, disc],
            ),
            (
                vec![rect(0.0, 0.0, 10.0, 10.0), round(15.001, 5.0, 5.0)],
                [disc, 100.0],
            ),
        ] {
            let r = order_free(&curves).expect("read");
            assert_eq!(r.len(), 2, "{curves:?}: {r:?}");
            let mut a: Vec<f64> = r.iter().map(region_area).collect();
            a.sort_by(f64::total_cmp);
            for (x, y) in a.iter().zip(areas) {
                assert!((x - y).abs() < 0.1, "{a:?}");
            }
        }
    }

    /// A crossing at an angle is not moved: a nearly straight arc (bulge 1e-6 over 100 mm, a
    /// radius of 25 km) crossed by a rectangle 1 mm from its end keeps the crossing there.
    #[test]
    fn a_crossing_near_a_flat_arcs_end_stays_put() {
        let a = poly(&[
            (0.0, 0.0, 0.0),
            (100.0, 0.0, 0.0),
            (100.0, 100.0, 1e-6),
            (0.0, 100.0, 0.0),
        ]);
        let b = rect(99.0, 50.0, 101.0, 150.0);
        // 100 × 100 plus the rectangle's 150 mm² outside it; the arc's sliver (2/3 of the
        // chord times its 5e-5 mm sagitta) is under 0.01.
        let r = order_free(&[a, b]).expect("read");
        assert_eq!(r.len(), 1);
        assert!(
            (region_area(&r[0]) - 10150.0).abs() < 0.01,
            "{}",
            region_area(&r[0])
        );
    }

    /// A circle tangent to a side of a square, at any angle: two regions, in both orders. Over
    /// rotations of the square, the turn at the tangent point is decided a short way along the
    /// edges, where the circle has left the side, so rounding of the directions cannot merge
    /// them. A 1e-6 mm gap (closed to a point) stays two; a 1e-6 mm overlap is one region.
    #[test]
    fn a_circle_tangent_to_a_rotated_square_stays_apart() {
        let (r, h) = (3.7, 5.0);
        let shape = |th: f64, off: f64| {
            let (c, s) = (m::cos(th), m::sin(th));
            let at = |x: f64, y: f64| (c * x - s * y, s * x + c * y, 0.0);
            let sq = poly(&[at(-h, -h), at(h, -h), at(h, h), at(-h, h)]);
            // Tangent outside the side x = h, its centre on the side's normal.
            let (cx, cy, _) = at(h + r - off, 0.0);
            let circle = poly(&[(cx, cy - r, 1.0), (cx, cy + r, 1.0)]);
            (sq, circle)
        };
        for k in 0..40 {
            let th = 0.0731 * k as f64;
            for off in [0.0, 1e-6, -1e-6] {
                let (sq, circle) = shape(th, off);
                for curves in [vec![sq.clone(), circle.clone()], vec![circle, sq]] {
                    let got = join_all(&curves).expect("read");
                    let want = if off > 0.0 { 1 } else { 2 };
                    assert_eq!(got.len(), want, "θ {th}, overlap {off}: {got:?}");
                }
            }
        }
    }

    /// A disc inside a concave notch, touching it only at the notch's bottom (internal
    /// tangency): two regions in every order, at two radii close to the notch's.
    #[test]
    fn a_disc_tangent_inside_a_notch_stays_apart() {
        let outline = poly(&[
            (-20.0, -20.0, 0.0),
            (20.0, -20.0, 0.0),
            (20.0, 0.0, 0.0),
            (10.0, 0.0, -1.0),
            (-10.0, 0.0, 0.0),
            (-20.0, 0.0, 0.0),
        ]);
        for r in [9.99, 9.997] {
            let c = -10.0 + r;
            let disc = poly(&[(0.0, -10.0, 1.0), (0.0, c + r, 1.0)]);
            let got = order_free(&[outline.clone(), disc]).expect("read");
            assert_eq!(got.len(), 2, "r {r}: {got:?}");
            let total: f64 = got.iter().map(region_area).sum();
            let want = 800.0 - 50.0 * m::PI + m::PI * r * r;
            assert!((total - want).abs() < 0.01, "r {r}: {total} against {want}");
        }
    }

    /// A square whose side has a short edge at the point where a circle touches it: an edge
    /// shorter than the touch tolerance is point contact (two regions), a longer one along
    /// which the circle stays within the tolerance is edge contact (one region); in every
    /// order, for a small and a large circle.
    #[test]
    fn a_short_edge_at_a_tangent_point() {
        for r in [5.0, 1000.0] {
            for (l, want) in [(1e-8, 2), (1e-6, 2), (1e-4, 2), (3e-3, 1)] {
                let sq = poly(&[
                    (0.0, 0.0, 0.0),
                    (10.0, 0.0, 0.0),
                    (10.0, 5.0, 0.0),
                    (10.0, 5.0 + l, 0.0),
                    (10.0, 10.0, 0.0),
                    (0.0, 10.0, 0.0),
                ]);
                let circle = poly(&[(10.0 + r, 5.0 - r, 1.0), (10.0 + r, 5.0 + r, 1.0)]);
                let got = order_free(&[sq, circle]).expect("read");
                assert_eq!(got.len(), want, "r {r}, L {l}: {got:?}");
                let total: f64 = got.iter().map(region_area).sum();
                let full = 100.0 + m::PI * r * r;
                assert!((total - full).abs() < 1e-3 * full, "r {r}, L {l}: {total}");
            }
        }
    }

    /// A curve within the touch tolerance is refused in every order, before any snapping; a
    /// slightly larger one crossing an edge reads alike in every order. A lens overlap far
    /// below the tolerance (a circle of radius 0.05 crossing an edge 1e-4 long and 2.5e-8
    /// deep) is point contact: two regions in every order.
    #[test]
    fn tiny_curves_read_alike_in_every_order() {
        for r in [0.0005, 0.001] {
            for curves in orders(&[rect(0.0, 0.0, 10.0, 10.0), round(10.0, 5.0, r)]) {
                let e = join_all(&curves).expect_err("refused");
                assert_eq!(e.code, code::INVALID_VALUE, "r {r}: {}", e.message);
                assert!(e.message.contains("within 0.002 mm"), "{}", e.message);
            }
        }
        for r in [0.0011, 0.0015, 0.003] {
            let got = order_free(&[rect(0.0, 0.0, 10.0, 10.0), round(10.0, 5.0, r)]);
            assert!(got.is_ok(), "r {r}: {got:?}");
        }
        let c = 10.05 - (0.05f64 * 0.05 - 5e-5 * 5e-5).sqrt();
        let got = order_free(&[rect(0.0, 0.0, 10.0, 10.0), round(c + 0.05, 5.0, 0.05)]);
        assert_eq!(got.expect("read").len(), 2);
    }

    /// D99 (a): a curve in no group inside the overlap of two curves of one group is
    /// `crossing_curves`, naming it, in every order; inside only one curve of the group it is a
    /// hole of the union.
    #[test]
    fn a_curve_inside_a_joined_overlap_is_refused() {
        let a = rect(0.0, 0.0, 20.0, 20.0);
        let b = rect(10.0, 0.0, 30.0, 20.0);
        let e = rect(14.0, 8.0, 16.0, 12.0);
        for curves in orders(&[a.clone(), b.clone(), e]) {
            let err = join_all(&curves).expect_err("refused");
            assert_eq!(err.code, code::CROSSING_CURVES, "{}", err.message);
            assert!(
                err.message.contains("lies inside where contours"),
                "{}",
                err.message
            );
        }
        let e = rect(4.0, 8.0, 6.0, 12.0);
        let r = order_free(&[a, b, e]).expect("read");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].holes.len(), 1);
        assert!((region_area(&r[0]) - (600.0 - 8.0)).abs() < 1e-9);
    }

    /// D99 (b): a counter touching its outline, by an internal tangency or at a corner, is
    /// `crossing_curves`, naming both and the contact point, in every order; 0.003 mm away,
    /// beyond the touch tolerance, it stays a hole.
    #[test]
    fn a_counter_touching_its_outline_is_refused() {
        let outline = round(0.0, 0.0, 10.0);
        let tangent = round(5.0, 0.0, 5.0);
        let square = rect(0.0, 0.0, 10.0, 10.0);
        let diamond = |x: f64| {
            poly(&[
                (x, 5.0, 0.0),
                (x + 2.0, 3.0, 0.0),
                (x + 4.0, 5.0, 0.0),
                (x + 2.0, 7.0, 0.0),
            ])
        };
        for pair in [[outline.clone(), tangent], [square.clone(), diamond(0.0)]] {
            for curves in orders(&pair) {
                let err = join_all(&curves).expect_err("refused");
                assert_eq!(err.code, code::CROSSING_CURVES, "{}", err.message);
                assert!(
                    err.message.contains("lies inside contour"),
                    "{}",
                    err.message
                );
            }
        }
        for pair in [[outline, round(4.997, 0.0, 5.0)], [square, diamond(0.003)]] {
            let r = order_free(&pair).expect("read");
            assert_eq!(r.len(), 1, "{r:?}");
            assert_eq!(r[0].holes.len(), 1, "{r:?}");
        }
    }

    /// D99 (b) is decided from the pair's union, not from sample points: a square crossed by a
    /// narrow notch of its outline (the two cross, neither inside the other) reads, and a circle
    /// inscribed in a square (touching all four sides, every vertex and arc middle on the
    /// square when split at 0° or 90°) is refused wherever it is split; in every order.
    #[test]
    fn a_counter_is_judged_by_the_union_not_by_samples() {
        let notched = poly(&[
            (0.0, 0.0, 0.0),
            (20.0, 0.0, 0.0),
            (20.0, 20.0, 0.0),
            (8.5, 20.0, 0.0),
            (8.0, 9.0, 0.0),
            (7.5, 20.0, 0.0),
            (0.0, 20.0, 0.0),
        ]);
        let r = order_free(&[notched, rect(5.0, 5.0, 15.0, 10.0)]).expect("read");
        assert_eq!(r.len(), 1, "{r:?}");
        let square = rect(0.0, 0.0, 10.0, 10.0);
        for deg in [0.0, 45.0, 90.0] {
            let t = m::deg_to_rad(deg);
            let (dx, dy) = (5.0 * m::cos(t), 5.0 * m::sin(t));
            let circle = poly(&[(5.0 - dx, 5.0 - dy, 1.0), (5.0 + dx, 5.0 + dy, 1.0)]);
            for curves in orders(&[square.clone(), circle]) {
                let err = join_all(&curves).expect_err("refused");
                assert_eq!(err.code, code::CROSSING_CURVES, "{deg}°: {}", err.message);
                assert!(
                    err.message.contains("lies inside contour"),
                    "{}",
                    err.message
                );
            }
        }
    }

    /// The inscribed circle at 64 split angles and at angles putting its vertices 0.003, 0.01
    /// and 0.1 mm from each tangent point, both orders: always refused. Snapping a vertex just
    /// inside a side bends the arc out of the square by far less than the tolerance; that
    /// sliver does not make the circle cross the square.
    #[test]
    fn an_inscribed_circle_is_refused_at_every_split() {
        let square = rect(0.0, 0.0, 10.0, 10.0);
        let mut angles: Vec<f64> = (0..64).map(|k| 2.0 * m::PI * k as f64 / 64.0).collect();
        for q in 0..4 {
            for off in [0.003, 0.01, 0.1] {
                for sign in [1.0, -1.0] {
                    angles.push(q as f64 * m::PI / 2.0 + sign * off / 5.0);
                }
            }
        }
        angles.push(m::PI / 2.0 + 0.002);
        angles.push(m::PI / 2.0 - 0.002);
        for t in angles {
            let (dx, dy) = (5.0 * m::cos(t), 5.0 * m::sin(t));
            let circle = poly(&[(5.0 - dx, 5.0 - dy, 1.0), (5.0 + dx, 5.0 + dy, 1.0)]);
            for curves in [
                vec![square.clone(), circle.clone()],
                vec![circle, square.clone()],
            ] {
                let got = join_all(&curves);
                assert!(
                    got.as_ref().is_err_and(|e| e.code == code::CROSSING_CURVES),
                    "φ {t}: {got:?}"
                );
            }
        }
    }

    /// A circle through two corners of a square, tangent to its top and bottom edges there:
    /// one region, the square and the half disc outside it (100 + 12.5π), in every order.
    #[test]
    fn a_circle_through_two_corners_of_a_square_joins_it() {
        let r = order_free(&[round(10.0, 5.0, 5.0), rect(0.0, 0.0, 10.0, 10.0)]).expect("read");
        assert_eq!(r.len(), 1, "{r:?}");
        assert!((region_area(&r[0]) - (100.0 + 12.5 * m::PI)).abs() < 1e-9);
    }

    /// A curve whose two sides come within the touch tolerance of each other (a slit 0.001 mm
    /// wide) touches itself: `crossing_curves`. A slit just over the tolerance is read.
    #[test]
    fn a_curve_touching_itself_within_the_tolerance_is_refused() {
        let slit = |w: f64| {
            let (lo, hi) = (5.0 - w / 2.0, 5.0 + w / 2.0);
            poly(&[
                (0.0, 0.0, 0.0),
                (10.0, 0.0, 0.0),
                (10.0, lo, 0.0),
                (2.0, lo, 0.0),
                (2.0, hi, 0.0),
                (10.0, hi, 0.0),
                (10.0, 10.0, 0.0),
                (0.0, 10.0, 0.0),
            ])
        };
        let e = order_free(&[slit(0.001)]).expect_err("refused");
        assert_eq!(e.code, code::CROSSING_CURVES);
        assert!(
            e.message.contains("contour 1 crosses or touches itself"),
            "{}",
            e.message
        );
        let r = order_free(&[slit(0.0021)]).expect("read");
        assert!((region_area(&r[0]) - (100.0 - 8.0 * 0.0021)).abs() < 1e-9);
        // A finely divided bend is no touch: a circle of 2000 chords 0.0016 mm long.
        let fine = poly(
            &(0..2000)
                .map(|i| {
                    let t = 2.0 * m::PI * i as f64 / 2000.0;
                    (0.5 * m::cos(t), 0.5 * m::sin(t), 0.0)
                })
                .collect::<Vec<_>>(),
        );
        assert!(order_free(&[fine]).is_ok());
    }

    /// Three squares in a row, each within the tolerance of the next, the outer two far apart:
    /// one group by transitive touch, one region, in every order.
    #[test]
    fn a_group_formed_by_transitive_touch_is_one_region() {
        let curves = vec![
            rect(0.0, 0.0, 10.0, 10.0),
            rect(10.001, 0.0, 20.0, 10.0),
            rect(20.001, 0.0, 30.0, 10.0),
        ];
        let r = order_free(&curves).expect("read");
        assert_eq!(r.len(), 1, "{r:?}");
        assert!((region_area(&r[0]) - 300.0).abs() < 0.1);
        let g = crate::select::joined_groups(&curves, &Selection::All, "/op").expect("read");
        assert_eq!(g, vec![vec![0, 1, 2]]);
    }

    /// `regions` numbers the regions under `join` by the lowest curve index in their outer
    /// boundary.
    #[test]
    fn regions_are_numbered_under_join() {
        let curves = vec![
            rect(50.0, 0.0, 60.0, 10.0), // 0: alone, region 0
            rect(0.0, 0.0, 10.0, 10.0),  // 1
            rect(5.0, 5.0, 15.0, 15.0),  // 2: joins 1, region 1
        ];
        let pick = |i: u32| {
            regions_with(&curves, &Selection::Regions(vec![i]), Overlaps::Join, "/op")
                .expect("read")
        };
        assert_eq!(pick(0)[0].outer, curves[0]);
        assert!((region_area(&pick(1)[0]) - 175.0).abs() < 1e-9);
        assert!(
            regions_with(&curves, &Selection::Regions(vec![2]), Overlaps::Join, "/op").is_err()
        );
    }

    /// A gap along the inside of an arc closes: a half disc of radius 5 and a half ring from
    /// 5.001 to 8 read as one half disc of radius 8, in every order.
    #[test]
    fn a_gap_along_an_arc_closes() {
        let half_disc = poly(&[(5.0, 0.0, 1.0), (-5.0, 0.0, 0.0)]);
        let half_ring = poly(&[
            (5.001, 0.0, 0.0),
            (8.0, 0.0, 1.0),
            (-8.0, 0.0, 0.0),
            (-5.001, 0.0, -1.0),
        ]);
        let r = order_free(&[half_disc, half_ring]).expect("read");
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].holes.is_empty(), "{r:?}");
        assert!(
            (region_area(&r[0]) - 32.0 * m::PI).abs() < 0.05,
            "{}",
            region_area(&r[0])
        );
    }

    /// The caps are errors, never a partial reading: more segments than `MAX_SEGMENTS`, more
    /// box pairs than the cap, and boundary edges that do not close into loops.
    #[test]
    fn the_caps_and_an_open_boundary_are_errors() {
        let many = poly(
            &(0..=MAX_SEGMENTS)
                .map(|i| {
                    let t = 2.0 * m::PI * i as f64 / (MAX_SEGMENTS + 1) as f64;
                    (100.0 * m::cos(t), 100.0 * m::sin(t), 0.0)
                })
                .collect::<Vec<_>>(),
        );
        assert_eq!(
            join_all(&[many]).expect_err("too large").code,
            code::TOO_LARGE
        );
        let boxes = vec![[0.0, 0.0, 1.0, 1.0]; 10];
        assert_eq!(box_pairs(&boxes, 45).expect("45 pairs").len(), 45);
        assert!(box_pairs(&boxes, 44).is_err());
        let mut nodes = Nodes::default();
        let (a, b) = (nodes.id(Vec2::new(0.0, 0.0)), nodes.id(Vec2::new(1.0, 0.0)));
        let open = [Edge {
            a,
            b,
            bulge: 0.0,
            curve: 0,
            sole: None,
        }];
        let e = link(&open, &nodes).expect_err("open");
        assert!(e.contains("does not close"), "{e}");
    }
}
