//! Intersections and distances between line and arc segments, and a grid index over them.
//!
//! Source: elementary analytic geometry. Line–line by the cross-product parameter formula;
//! line–circle by projecting the centre onto the line; circle–circle by the radical line
//! (e.g. Bourke, "Intersection of two circles", 1997; any analytic geometry text). A point lies
//! on an arc when its angle from the start, measured in the arc's turning direction, is within
//! the sweep. Collinear and co-circular overlaps report the endpoints of each segment that lie
//! on the other, which is what splitting needs.

use std::collections::BTreeMap;

use crate::Aabb2;
use crate::Segment;
use crate::Vec2;
use crate::m;

/// Points closer than this (mm) are the same point.
pub const POINT_EPS: f64 = 1e-7;

/// A segment end this close (mm) to the other segment lies on it, and a crossing computed
/// this close to such an end is that end ([`intersections_touching`]): near tangency the
/// computed crossings move by up to about this much, and curves that run this close cross
/// back and forth at points no computation places reliably.
pub(crate) const END_SNAP: f64 = 1e-6;

/// A segment with its derived geometry, ready for repeated queries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Seg {
    pub a: Vec2,
    pub b: Vec2,
    pub bulge: f64,
    /// Arcs: centre, radius, start angle, signed sweep.
    pub arc: Option<(Vec2, f64, f64, f64)>,
}

impl Seg {
    pub fn new(s: Segment) -> Self {
        let arc = s.arc().map(|g| {
            let r0 = s.a - g.center;
            (g.center, g.radius, m::atan2(r0.y, r0.x), g.sweep)
        });
        Seg {
            a: s.a,
            b: s.b,
            bulge: s.bulge,
            arc,
        }
    }

    pub fn bbox(&self) -> Aabb2 {
        let mut bb = Aabb2 {
            min: self.a.min(self.b),
            max: self.a.max(self.b),
        };
        if let Some((c, r, _, _)) = self.arc {
            for dir in [
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(-1.0, 0.0),
                Vec2::new(0.0, -1.0),
            ] {
                let q = c + dir * r;
                if self.param_on_arc(q).is_some() {
                    bb.add(q);
                }
            }
        }
        bb
    }

    /// The fraction of the sweep at which the circle point `q` lies, if it is on the arc
    /// (within [`POINT_EPS`] of an end counts as the end).
    fn param_on_arc(&self, q: Vec2) -> Option<f64> {
        let (c, r, start, sweep) = self.arc?;
        if (q - self.a).length() <= POINT_EPS {
            return Some(0.0);
        }
        if (q - self.b).length() <= POINT_EPS {
            return Some(1.0);
        }
        let rq = q - c;
        let ang = m::atan2(rq.y, rq.x);
        let turn = 2.0 * m::PI;
        let along = if sweep > 0.0 {
            ang - start
        } else {
            start - ang
        };
        let along = along.rem_euclid(turn);
        let s = along / sweep.abs();
        let slack = POINT_EPS / r.max(POINT_EPS);
        if s <= 1.0 + slack {
            Some(s.min(1.0))
        } else if along >= turn - slack {
            Some(0.0)
        } else {
            None
        }
    }

    /// The parameter in [0, 1] of a point known to lie (nearly) on the segment.
    pub fn param(&self, q: Vec2) -> Option<f64> {
        match self.arc {
            Some(_) => self.param_on_arc(q),
            None => {
                let d = self.b - self.a;
                let t = (q - self.a).dot(d) / d.dot(d);
                let len = d.length();
                (t >= -POINT_EPS / len && t <= 1.0 + POINT_EPS / len).then_some(t.clamp(0.0, 1.0))
            }
        }
    }

    /// The point at parameter `t` in [0, 1].
    pub fn at(&self, t: f64) -> Vec2 {
        match self.arc {
            None => self.a + (self.b - self.a) * t,
            Some((c, r, start, sweep)) => {
                if t <= 0.0 {
                    self.a
                } else if t >= 1.0 {
                    self.b
                } else {
                    let ang = start + sweep * t;
                    c + Vec2::new(m::cos(ang), m::sin(ang)) * r
                }
            }
        }
    }

    /// The piece between parameters `t0 < t1`, with the given end points.
    pub fn sub(&self, t0: f64, t1: f64, p0: Vec2, p1: Vec2) -> Segment {
        let bulge = match self.arc {
            None => 0.0,
            Some((_, _, _, sweep)) => m::tan(sweep * (t1 - t0) / 4.0),
        };
        Segment {
            a: p0,
            b: p1,
            bulge,
        }
    }

    /// Unit tangent at the start and at the end, in the direction of travel.
    pub fn tangents(&self) -> (Vec2, Vec2) {
        match self.arc {
            None => {
                let d = self.b - self.a;
                let u = d * (1.0 / d.length());
                (u, u)
            }
            Some((c, r, _, sweep)) => {
                let s = if sweep > 0.0 { 1.0 } else { -1.0 };
                ((self.a - c).perp() * (s / r), (self.b - c).perp() * (s / r))
            }
        }
    }

    /// Shortest distance from `p` to the segment.
    pub fn distance(&self, p: Vec2) -> f64 {
        match self.arc {
            None => {
                let d = self.b - self.a;
                let t = ((p - self.a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
                (p - (self.a + d * t)).length()
            }
            Some((c, r, _, _)) => {
                let rp = p - c;
                let len = rp.length();
                if len > 0.0 && self.param_on_arc(c + rp * (r / len)).is_some() {
                    (len - r).abs()
                } else {
                    (p - self.a).length().min((p - self.b).length())
                }
            }
        }
    }
}

/// Every point where `s` and `t` meet, with its parameter on each.
pub(crate) fn intersections(s: &Seg, t: &Seg) -> Vec<(Vec2, f64, f64)> {
    meet(s, t, false)
}

/// [`intersections`], but a line and a circle, or two circles, within [`POINT_EPS`] of tangent
/// (from either side) touch at one point: on the line, the foot of the perpendicular from the
/// centre; for two circles, half-way between their points on the line of centres. Their two
/// crossings, when the curves overlap that little, are ill-conditioned (the rounding moves them
/// by its square root, a micrometre for radii of millimetres), and the curves between them are
/// one within the tolerance. For the same reason an end of either segment within
/// [`END_SNAP`] of the other is a meeting point, and a computed point within [`END_SNAP`]
/// of such an end is that end.
pub(crate) fn intersections_touching(s: &Seg, t: &Seg) -> Vec<(Vec2, f64, f64)> {
    meet(s, t, true)
}

fn meet(s: &Seg, t: &Seg, touch: bool) -> Vec<(Vec2, f64, f64)> {
    let mut pts: Vec<Vec2> = Vec::new();
    match (s.arc, t.arc) {
        (None, None) => line_line(s, t, &mut pts),
        (None, Some((c, r, _, _))) => line_circle(s, c, r, touch, &mut pts),
        (Some((c, r, _, _)), None) => line_circle(t, c, r, touch, &mut pts),
        (Some((c1, r1, _, _)), Some((c2, r2, _, _))) => {
            circle_circle(c1, r1, c2, r2, s, t, touch, &mut pts)
        }
    }
    let mut out: Vec<(Vec2, f64, f64)> = Vec::new();
    // An end of one segment on the other: where they meet, found by the distance, which the
    // rounding moves little, wherever the crossings computed nearby come out.
    let mut near = POINT_EPS;
    if touch {
        let ends = [(s.a, Some(0.0), t.param(s.a), t.distance(s.a))];
        let ends = ends.into_iter().chain([
            (s.b, Some(1.0), t.param(s.b), t.distance(s.b)),
            (t.a, s.param(t.a), Some(0.0), s.distance(t.a)),
            (t.b, s.param(t.b), Some(1.0), s.distance(t.b)),
        ]);
        for (p, u, v, dist) in ends {
            if dist <= END_SNAP
                && let (Some(u), Some(v)) = (u, v)
                && !out.iter().any(|q| (q.0 - p).length() <= POINT_EPS)
            {
                out.push((p, u, v));
            }
        }
        near = END_SNAP;
    }
    for p in pts {
        if let (Some(u), Some(v)) = (s.param(p), t.param(p))
            && !out.iter().any(|q| (q.0 - p).length() <= near)
        {
            out.push((p, u, v));
        }
    }
    out
}

fn line_line(s: &Seg, t: &Seg, pts: &mut Vec<Vec2>) {
    let d1 = s.b - s.a;
    let d2 = t.b - t.a;
    let den = d1.cross(d2);
    let w = t.a - s.a;
    let scale = d1.length() * d2.length();
    if den.abs() <= 1e-12 * scale {
        // Parallel: overlapping only when collinear; report the overlap's end points.
        if w.cross(d1).abs() <= POINT_EPS * d1.length() {
            pts.extend([s.a, s.b, t.a, t.b]);
        }
        return;
    }
    let u = w.cross(d2) / den;
    pts.push(s.a + d1 * u);
}

fn line_circle(l: &Seg, c: Vec2, r: f64, touch: bool, pts: &mut Vec<Vec2>) {
    let d = l.b - l.a;
    let dd = d.dot(d);
    let t0 = (c - l.a).dot(d) / dd;
    let foot = l.a + d * t0;
    let h2 = r * r - (foot - c).dot(foot - c);
    if h2 < -2.0 * r * POINT_EPS {
        return;
    }
    if touch && h2 <= 2.0 * r * POINT_EPS {
        pts.push(foot);
        return;
    }
    let h = h2.max(0.0).sqrt() / dd.sqrt();
    pts.push(l.a + d * (t0 - h));
    if h > 0.0 {
        pts.push(l.a + d * (t0 + h));
    }
}

#[allow(clippy::too_many_arguments)]
fn circle_circle(
    c1: Vec2,
    r1: f64,
    c2: Vec2,
    r2: f64,
    s: &Seg,
    t: &Seg,
    touch: bool,
    pts: &mut Vec<Vec2>,
) {
    let dc = c2 - c1;
    let d = dc.length();
    if d <= POINT_EPS {
        // Concentric: overlapping only on the same circle; report the overlap's end points.
        if (r1 - r2).abs() <= POINT_EPS {
            pts.extend([s.a, s.b, t.a, t.b]);
        }
        return;
    }
    if d > r1 + r2 + POINT_EPS || d < (r1 - r2).abs() - POINT_EPS {
        return;
    }
    if touch {
        // Signs of the radii along the line of centres to each circle's touching point.
        let sides = if d >= r1 + r2 - POINT_EPS {
            Some((1.0, -1.0))
        } else if d <= (r1 - r2).abs() + POINT_EPS {
            Some(if r1 >= r2 { (1.0, 1.0) } else { (-1.0, -1.0) })
        } else {
            None
        };
        if let Some((s1, s2)) = sides {
            let u = dc * (1.0 / d);
            pts.push((c1 + u * (s1 * r1) + c2 + u * (s2 * r2)) * 0.5);
            return;
        }
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let u = dc * (1.0 / d);
    let p = c1 + u * a;
    pts.push(p + u.perp() * h);
    if h > 0.0 {
        pts.push(p - u.perp() * h);
    }
}

/// A uniform grid of segment boxes for neighbourhood queries; deterministic (BTreeMap).
pub(crate) struct Grid {
    cell: f64,
    cells: BTreeMap<(i64, i64), Vec<u32>>,
}

impl Grid {
    /// `pad` widens every box (for distance queries); the cell size is at least `min_cell`.
    pub fn new(boxes: &[Aabb2], pad: f64, min_cell: f64) -> Self {
        // Cells about the size of an average box: few cells per box and few boxes per cell.
        let mean = if boxes.is_empty() {
            1.0
        } else {
            boxes
                .iter()
                .map(|b| {
                    let s = b.size();
                    s.x.max(s.y)
                })
                .sum::<f64>()
                / boxes.len() as f64
        };
        let mut cell = mean.max(min_cell).max(pad).max(POINT_EPS);
        // Coarsen until the registrations fit a budget linear in the input (long segments over
        // many cells would otherwise cost quadratic memory).
        let budget = 16usize.saturating_mul(boxes.len()).saturating_add(1 << 16);
        loop {
            let mut total = 0usize;
            for b in boxes {
                let (x0, y0) = Self::key(cell, b.min - Vec2::new(pad, pad));
                let (x1, y1) = Self::key(cell, b.max + Vec2::new(pad, pad));
                let n = (x1.saturating_sub(x0).saturating_add(1) as u64)
                    .saturating_mul(y1.saturating_sub(y0).saturating_add(1) as u64);
                total = total.saturating_add(usize::try_from(n).unwrap_or(usize::MAX));
            }
            if total <= budget || !cell.is_finite() {
                break;
            }
            cell *= 2.0;
        }
        let mut cells: BTreeMap<(i64, i64), Vec<u32>> = BTreeMap::new();
        for (i, b) in boxes.iter().enumerate() {
            let (x0, y0) = Self::key(cell, b.min - Vec2::new(pad, pad));
            let (x1, y1) = Self::key(cell, b.max + Vec2::new(pad, pad));
            for x in x0..=x1 {
                for y in y0..=y1 {
                    cells.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        Grid { cell, cells }
    }

    fn key(cell: f64, p: Vec2) -> (i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
    }

    /// Indices of boxes (as padded) touching the cells of `b`, sorted and unique.
    pub fn query(&self, b: Aabb2) -> Vec<u32> {
        let (x0, y0) = Self::key(self.cell, b.min);
        let (x1, y1) = Self::key(self.cell, b.max);
        let mut out = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.cells.get(&(x, y)) {
                    out.extend_from_slice(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: (f64, f64), b: (f64, f64)) -> Seg {
        Seg::new(Segment {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            bulge: 0.0,
        })
    }

    /// Half circle of radius 1 around the origin, counter-clockwise from (1, 0) to (−1, 0).
    fn upper() -> Seg {
        Seg::new(Segment {
            a: Vec2::new(1.0, 0.0),
            b: Vec2::new(-1.0, 0.0),
            bulge: 1.0,
        })
    }

    #[test]
    fn line_line_cases() {
        let x = intersections(&line((0.0, 0.0), (2.0, 2.0)), &line((0.0, 2.0), (2.0, 0.0)));
        assert_eq!(x.len(), 1);
        assert!((x[0].0 - Vec2::new(1.0, 1.0)).length() < 1e-15);
        assert_eq!((x[0].1, x[0].2), (0.5, 0.5));
        assert!(
            intersections(&line((0.0, 0.0), (1.0, 0.0)), &line((0.0, 1.0), (1.0, 1.0))).is_empty()
        );
        assert!(
            intersections(
                &line((0.0, 0.0), (1.0, 0.0)),
                &line((2.0, -1.0), (2.0, 1.0))
            )
            .is_empty()
        );
        // Collinear overlap: the overlap's ends.
        let o = intersections(&line((0.0, 0.0), (2.0, 0.0)), &line((1.0, 0.0), (3.0, 0.0)));
        let mut xs: Vec<f64> = o.iter().map(|p| p.0.x).collect();
        xs.sort_by(f64::total_cmp);
        assert_eq!(xs, [1.0, 2.0]);
    }

    #[test]
    fn arcs_meet_lines_and_arcs() {
        let x = intersections(&upper(), &line((0.0, -2.0), (0.0, 2.0)));
        assert_eq!(x.len(), 1);
        assert!((x[0].0 - Vec2::new(0.0, 1.0)).length() < 1e-15);
        assert!((x[0].1 - 0.5).abs() < 1e-15);
        // The lower half of the line misses the upper half circle.
        assert!(intersections(&upper(), &line((0.0, -2.0), (0.0, -0.5))).is_empty());
        // A tangent line touches once.
        assert_eq!(
            intersections(&upper(), &line((-2.0, 1.0), (2.0, 1.0))).len(),
            1
        );
        // Two unit circles 1 apart meet at x = 0.5.
        let other = Seg::new(Segment {
            a: Vec2::new(2.0, 0.0),
            b: Vec2::new(0.0, 0.0),
            bulge: 1.0,
        });
        let x = intersections(&upper(), &other);
        assert_eq!(x.len(), 1);
        assert!((x[0].0 - Vec2::new(0.5, 0.75f64.sqrt())).length() < 1e-14);
    }

    /// Curves within `POINT_EPS` of tangent touch at one point, from either side, wherever
    /// the rounding puts their crossings (`intersections_touching`); `intersections` reports
    /// the crossings of a curve dipping in.
    #[test]
    fn near_tangencies_touch_once() {
        for dip in [-0.9 * POINT_EPS, 0.0, 1e-12, 0.9 * POINT_EPS] {
            // A line dipping `dip` into the upper half circle.
            let l = line((-2.0, 1.0 - dip), (2.0, 1.0 - dip));
            let x = intersections_touching(&upper(), &l);
            assert_eq!(x.len(), 1, "{dip}");
            assert!((x[0].0 - Vec2::new(0.0, 1.0 - dip)).length() < 1e-15);
            assert_eq!(
                intersections(&upper(), &l).len(),
                if dip > 0.0 { 2 } else { 1 }
            );
            // The lower half of a circle of radius 1 around (0, 2 − dip), touching it from
            // outside, and the upper half of one of radius 3 around (0, −2 − dip), from inside.
            for (c, r, bulge) in [
                (Vec2::new(0.0, 2.0 - dip), 1.0, -1.0),
                (Vec2::new(0.0, -2.0 - dip), 3.0, 1.0),
            ] {
                let other = Seg::new(Segment {
                    a: c + Vec2::new(r, 0.0),
                    b: c - Vec2::new(r, 0.0),
                    bulge,
                });
                let x = intersections_touching(&upper(), &other);
                assert_eq!(x.len(), 1, "{dip} {r}");
                assert!(
                    (x[0].0 - Vec2::new(0.0, 1.0)).length() < POINT_EPS,
                    "{dip} {r}"
                );
            }
        }
        // Dipping deeper: two crossings.
        let l = line((-2.0, 1.0 - 1e-6), (2.0, 1.0 - 1e-6));
        assert_eq!(intersections_touching(&upper(), &l).len(), 2);
    }

    /// An arc ending on a circle nearly tangent to it (from adaptive clearing: radius 3 inside
    /// radius 4.5, their gap 2e-15 mm): the tangent point computed lies 0.12 µm from the arc's
    /// end, which is where they meet; the end is reported.
    #[test]
    fn an_end_on_a_nearly_tangent_circle_is_where_they_meet() {
        let s = Seg::new(Segment {
            a: Vec2::new(39.23655641691138, 35.13701031664549),
            b: Vec2::new(41.18386870353112, 37.44976820731533),
            bulge: -0.27036588339108086,
        });
        let t = Seg::new(Segment {
            a: Vec2::new(47.19671711717504, 33.21169203087217),
            b: Vec2::new(38.19671711717504, 33.21169203087217),
            bulge: 1.0,
        });
        for (x, flip) in [
            (intersections_touching(&s, &t), false),
            (intersections_touching(&t, &s), true),
        ] {
            assert_eq!(x.len(), 1, "{x:?}");
            assert_eq!(x[0].0, s.b);
            assert_eq!(if flip { x[0].2 } else { x[0].1 }, 1.0);
        }
    }

    #[test]
    fn distances_and_params() {
        let l = line((0.0, 0.0), (10.0, 0.0));
        assert_eq!(l.distance(Vec2::new(5.0, 3.0)), 3.0);
        assert_eq!(l.distance(Vec2::new(13.0, 4.0)), 5.0);
        let u = upper();
        assert!((u.distance(Vec2::new(0.0, 3.0)) - 2.0).abs() < 1e-15);
        assert!((u.distance(Vec2::new(0.0, 0.0)) - 1.0).abs() < 1e-15);
        // Below the arc the nearest point is an end.
        assert!((u.distance(Vec2::new(0.0, -3.0)) - 10f64.sqrt()).abs() < 1e-14);
        assert!((u.at(0.5) - Vec2::new(0.0, 1.0)).length() < 1e-15);
        assert_eq!(u.param(Vec2::new(0.0, -1.0)), None);
        let (t0, t1) = u.tangents();
        assert!((t0 - Vec2::new(0.0, 1.0)).length() < 1e-15);
        assert!((t1 - Vec2::new(0.0, -1.0)).length() < 1e-15);
        let b = u.bbox();
        assert_eq!((b.min, b.max), (Vec2::new(-1.0, 0.0), Vec2::new(1.0, 1.0)));
        // A sub-arc keeps the circle: the quarter from (1, 0) to (0, 1).
        let q = Seg::new(u.sub(0.0, 0.5, u.a, u.at(0.5)));
        assert!((q.arc.unwrap().3 - m::PI / 2.0).abs() < 1e-15);
    }

    #[test]
    fn grid_finds_neighbours() {
        let boxes = [
            Aabb2 {
                min: Vec2::new(0.0, 0.0),
                max: Vec2::new(1.0, 1.0),
            },
            Aabb2 {
                min: Vec2::new(50.0, 50.0),
                max: Vec2::new(51.0, 51.0),
            },
        ];
        let g = Grid::new(&boxes, 0.5, 0.0);
        assert_eq!(
            g.query(Aabb2 {
                min: Vec2::new(1.2, 1.2),
                max: Vec2::new(1.3, 1.3)
            }),
            [0]
        );
        assert_eq!(
            g.query(Aabb2 {
                min: Vec2::new(0.0, 0.0),
                max: Vec2::new(60.0, 60.0)
            }),
            [0, 1]
        );
    }
}
