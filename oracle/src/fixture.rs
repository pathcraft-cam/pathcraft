//! Fixture contact (docs/oracle.md §2 step 3, "Fixtures"): whether the tool touches a `KeepOut`
//! box, decided exactly, without the heightmap grid.
//!
//! The tool is modelled from above as the cutter (radius `R` from the tip up to the flute
//! length `L`) and, above it, a column of the shank radius that reaches up without end, because
//! the holder above the shank is not known: so any part of a fixture above the tip that the
//! column overlaps in XY is contact, whatever the fixture's bottom. A feed move from `a` to `b`
//! touches a box of top `z_top` if, for some `t` with tip height `z(t) < z_top` (cutter) or
//! `z(t) + L < z_top` (shank), the XY distance from the tip to the box's rectangle is at most the
//! radius. `z` is linear in `t`, so each condition holds on one sub-segment; the distance from a
//! segment to a rectangle is exact (zero when they meet, else the least of the end-point and
//! corner distances). A rapid is swept over its dog-leg box at the lower tip height (§2 step 3,
//! "Rapids"), so there the distance is the one between two rectangles.
//!
//! Source: point, segment and rectangle distances in the plane (elementary geometry; C. Ericson,
//! "Real-Time Collision Detection" (2005), §5.1.2 and §5.1.9); segment intersection by
//! orientation tests (T. H. Cormen et al., "Introduction to Algorithms" (3rd ed., 2009), §33.1);
//! the convex hull by Andrew's monotone chain (A. M. Andrew, "Another efficient algorithm for
//! convex hulls in two dimensions", Information Processing Letters 9(5), 1979).
//!
//! On a rotary setup (M6.8) a workpiece-frame fixture turns with the part, so in the frame where
//! the tool axis is +Z it is a turned box: [`column_over_polytope`] judges a rapid against it as
//! the table does, the tool's column over the whole footprint of the box the rapid spans, from
//! its lowest tip height up (review of #604, B1).

use pathcraft_geom::Vec3;

/// The frame a fixture is given in (architecture §3, setups).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureFrame {
    /// The workpiece frame (the WCS): the fixture turns with the part.
    Workpiece,
    /// Machine coordinates: located through `Limits::wcs_origin` (rotary motion: M6).
    Machine,
}

/// A region the tool must never enter: a clamp, a vice jaw, a screw head.
#[derive(Debug, Clone, PartialEq)]
pub struct KeepOut {
    pub name: String,
    /// Axis-aligned box (mm) in `frame`.
    pub min: Vec3,
    pub max: Vec3,
    pub frame: FixtureFrame,
}

/// A fixture box in the WCS.
#[derive(Debug, Clone, PartialEq)]
pub struct Obstacle {
    pub index: usize,
    pub name: String,
    pub min: Vec3,
    pub max: Vec3,
}

/// The deepest contact with one fixture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixtureHit {
    /// How far the tool reaches below the fixture top where it overlaps it (mm).
    pub depth: f64,
    /// The tool tip there (WCS).
    pub at: Vec3,
    /// `true` when the shank (above the flutes) touches, not the cutter.
    pub shank: bool,
}

/// The tool as the fixture check sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolColumn {
    pub radius: f64,
    pub flute_length: f64,
    pub shank_radius: f64,
}

fn dist_point_rect(x: f64, y: f64, o: &Obstacle) -> f64 {
    let dx = (o.min.x - x).max(x - o.max.x).max(0.0);
    let dy = (o.min.y - y).max(y - o.max.y).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

fn dist_point_segment(px: f64, py: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let ll = ex * ex + ey * ey;
    let t = if ll > 0.0 {
        (((px - a.0) * ex + (py - a.1) * ey) / ll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (a.0 + ex * t - px, a.1 + ey * t - py);
    (dx * dx + dy * dy).sqrt()
}

fn orient(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn on_segment(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> bool {
    p.0 >= a.0.min(b.0) && p.0 <= a.0.max(b.0) && p.1 >= a.1.min(b.1) && p.1 <= a.1.max(b.1)
}

fn segments_meet(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0))
        && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0))
    {
        return true;
    }
    (o1 == 0.0 && on_segment(a, b, c))
        || (o2 == 0.0 && on_segment(a, b, d))
        || (o3 == 0.0 && on_segment(c, d, a))
        || (o4 == 0.0 && on_segment(c, d, b))
}

/// Exact XY distance from the segment `a`–`b` to the rectangle of `o`, and the segment point
/// that attains it (as a parameter in `[0, 1]`).
fn dist_segment_rect(a: (f64, f64), b: (f64, f64), o: &Obstacle) -> (f64, f64) {
    let corners = [
        (o.min.x, o.min.y),
        (o.max.x, o.min.y),
        (o.max.x, o.max.y),
        (o.min.x, o.max.y),
    ];
    let da = dist_point_rect(a.0, a.1, o);
    if da == 0.0 {
        return (0.0, 0.0);
    }
    let db = dist_point_rect(b.0, b.1, o);
    if db == 0.0 {
        return (0.0, 1.0);
    }
    for i in 0..4 {
        let (Some(&c), Some(&d)) = (corners.get(i), corners.get((i + 1) % 4)) else {
            continue;
        };
        if segments_meet(a, b, c, d) {
            // Where the segment crosses this edge: the nearer end of the overlap is enough for
            // the location; the distance is 0.
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let den = ex * (d.1 - c.1) - ey * (d.0 - c.0);
            let t = if den != 0.0 {
                (((c.0 - a.0) * (d.1 - c.1) - (c.1 - a.1) * (d.0 - c.0)) / den).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return (0.0, t);
        }
    }
    let mut best = if da <= db { (da, 0.0) } else { (db, 1.0) };
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let ll = ex * ex + ey * ey;
    for c in corners {
        let d = dist_point_segment(c.0, c.1, a, b);
        if d < best.0 {
            let t = if ll > 0.0 {
                (((c.0 - a.0) * ex + (c.1 - a.1) * ey) / ll).clamp(0.0, 1.0)
            } else {
                0.0
            };
            best = (d, t);
        }
    }
    best
}

/// XY distance between the rectangle `[x0, x1] × [y0, y1]` and the rectangle of `o`.
fn dist_rect_rect(x0: f64, x1: f64, y0: f64, y1: f64, o: &Obstacle) -> f64 {
    let dx = (o.min.x - x1).max(x0 - o.max.x).max(0.0);
    let dy = (o.min.y - y1).max(y0 - o.max.y).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// The part of the segment `[a, b]` whose tip height is at most `z` (a parameter interval).
fn below(a: Vec3, b: Vec3, z: f64) -> Option<(f64, f64)> {
    match (a.z < z, b.z < z) {
        (true, true) => Some((0.0, 1.0)),
        (false, false) => None,
        _ => {
            let t = ((z - a.z) / (b.z - a.z)).clamp(0.0, 1.0);
            Some(if a.z < z { (0.0, t) } else { (t, 1.0) })
        }
    }
}

impl Obstacle {
    /// Contact of a feed move (tip from `a` to `b`) with this box, if any.
    pub fn feed_contact(&self, tool: &ToolColumn, a: Vec3, b: Vec3) -> Option<FixtureHit> {
        let mut best: Option<FixtureHit> = None;
        for (shank, r, lift) in [
            (false, tool.radius, 0.0),
            (true, tool.shank_radius, tool.flute_length),
        ] {
            let top = self.max.z - lift;
            let Some((t0, t1)) = below(a, b, top) else {
                continue;
            };
            let p0 = a + (b - a) * t0;
            let p1 = a + (b - a) * t1;
            let (d, t) = dist_segment_rect((p0.x, p0.y), (p1.x, p1.y), self);
            if d <= r {
                let at = p0 + (p1 - p0) * t;
                let depth = top - p0.z.min(p1.z);
                if best.is_none_or(|h| depth > h.depth) {
                    best = Some(FixtureHit { depth, at, shank });
                }
            }
        }
        best
    }

    /// Contact of a rapid, swept over its dog-leg box at the lower tip height.
    pub fn rapid_contact(&self, tool: &ToolColumn, a: Vec3, b: Vec3) -> Option<FixtureHit> {
        let zl = a.z.min(b.z);
        let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
        let d = dist_rect_rect(x0, x1, y0, y1, self);
        let mut best: Option<FixtureHit> = None;
        for (shank, r, lift) in [
            (false, tool.radius, 0.0),
            (true, tool.shank_radius, tool.flute_length),
        ] {
            let top = self.max.z - lift;
            if zl < top && d <= r {
                let depth = top - zl;
                if best.is_none_or(|h| depth > h.depth) {
                    // The point of the dog-leg box nearest the fixture's centre.
                    let at = Vec3::new(
                        (0.5 * (self.min.x + self.max.x)).clamp(x0, x1),
                        (0.5 * (self.min.y + self.max.y)).clamp(y0, y1),
                        zl,
                    );
                    best = Some(FixtureHit { depth, at, shank });
                }
            }
        }
        best
    }
}

/// The convex hull of `pts` in the plane, counter-clockwise, without repeated points (Andrew's
/// monotone chain); fewer than three points for a degenerate hull.
fn hull2(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    pts.retain(|p| p[0].is_finite() && p[1].is_finite());
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut h: Vec<[f64; 2]> = Vec::with_capacity(2 * pts.len());
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &[f64; 2]>> = if pass == 0 {
            Box::new(pts.iter())
        } else {
            Box::new(pts.iter().rev())
        };
        for &p in it {
            while h.len() >= start + 2 {
                let (Some(&a), Some(&b)) = (h.get(h.len() - 2), h.last()) else {
                    break;
                };
                if cross(a, b, p) <= 0.0 {
                    h.pop();
                } else {
                    break;
                }
            }
            h.push(p);
        }
        h.pop();
    }
    h
}

fn dist_point_seg2(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (qx * qx + qy * qy).sqrt()
}

/// Whether the segments `a b` and `c d` meet (orientation tests, touching included).
fn segs_meet(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let o = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let on = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        r[0] >= p[0].min(q[0])
            && r[0] <= p[0].max(q[0])
            && r[1] >= p[1].min(q[1])
            && r[1] <= p[1].max(q[1])
    };
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    (d1 == 0.0 && on(c, d, a))
        || (d2 == 0.0 && on(c, d, b))
        || (d3 == 0.0 && on(a, b, c))
        || (d4 == 0.0 && on(a, b, d))
}

/// Whether `p` lies in the counter-clockwise convex polygon `h` (three or more points).
fn inside_hull(h: &[[f64; 2]], p: [f64; 2]) -> bool {
    h.len() >= 3
        && (0..h.len()).all(|i| {
            let (Some(&a), Some(&b)) = (h.get(i), h.get((i + 1) % h.len())) else {
                return false;
            };
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= 0.0
        })
}

/// The edges of a hull: its sides, or the one segment or point of a degenerate hull.
fn hull_edges(h: &[[f64; 2]]) -> Vec<([f64; 2], [f64; 2])> {
    match h.len() {
        0 => Vec::new(),
        1 => h.first().map(|&p| vec![(p, p)]).unwrap_or_default(),
        2 => match (h.first(), h.get(1)) {
            (Some(&a), Some(&b)) => vec![(a, b)],
            _ => Vec::new(),
        },
        n => (0..n)
            .filter_map(|i| Some((*h.get(i)?, *h.get((i + 1) % n)?)))
            .collect(),
    }
}

/// The distance between two convex polygons in the plane (hulls), 0 when they meet;
/// infinite when either is empty.
fn hull_distance(a: &[[f64; 2]], b: &[[f64; 2]]) -> f64 {
    let (ea, eb) = (hull_edges(a), hull_edges(b));
    if ea.is_empty() || eb.is_empty() {
        return f64::INFINITY;
    }
    if a.iter().any(|&p| inside_hull(b, p)) || b.iter().any(|&p| inside_hull(a, p)) {
        return 0.0;
    }
    let mut d = f64::INFINITY;
    for &(p, q) in &ea {
        for &(r, t) in &eb {
            if segs_meet(p, q, r, t) {
                return 0.0;
            }
            d = d
                .min(dist_point_seg2(p, r, t))
                .min(dist_point_seg2(q, r, t))
                .min(dist_point_seg2(r, p, q))
                .min(dist_point_seg2(t, p, q));
        }
    }
    d
}

/// The slice of the convex hull of `body` between the heights `lo` and `hi` (along z), as
/// points across z: the corners within the slab and where the segments between corners cross
/// its planes (every edge is among them; the rest lie inside the hull, so the slice is exact).
fn slab_section(body: &[Vec3], lo: f64, hi: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for (i, &p) in body.iter().enumerate() {
        if p.z >= lo && p.z <= hi {
            out.push([p.x, p.y]);
        }
        for &q in body.iter().skip(i + 1) {
            for h in [lo, hi] {
                if h.is_finite() && (p.z - h) * (q.z - h) < 0.0 {
                    let t = (h - p.z) / (q.z - p.z);
                    out.push([p.x + t * (q.x - p.x), p.y + t * (q.y - p.y)]);
                }
            }
        }
    }
    out
}

/// A rapid's tool column against a convex body (review of #604, B1), in the frame where the
/// tool axis is +Z, as the table's rapid sweep (§2 step 3, "Rapids"): the tool stands anywhere
/// over the footprint of `footprint` (the corners of the box the rapid spans) with its tip at
/// `zl`, the box's lowest height; the column is radius `r` from the tip up to `zl + fl`, and
/// `max(r, rs)` above it without end: over the box the tip stands anywhere from `zl` up, so
/// the cutter's radius reaches above the lowest tip's flutes too, as in the table's
/// `Obstacle::rapid_contact` (re-review of #604: a descent past a clamp, cutter wider than its
/// shank). The deepest the column reaches into the body
/// across its axis (its radius less the distance to the body's slice), `None` when it does not
/// reach it (0 mm: touching is contact).
pub fn column_over_polytope(
    footprint: &[Vec3],
    zl: f64,
    (r, fl, rs): (f64, f64, f64),
    body: &[Vec3],
) -> Option<f64> {
    let foot = hull2(footprint.iter().map(|p| [p.x, p.y]).collect());
    let mut best: Option<f64> = None;
    for (lo, hi, radius) in [(zl, zl + fl, r), (zl + fl, f64::INFINITY, r.max(rs))] {
        let slice = hull2(slab_section(body, lo, hi));
        let d = hull_distance(&foot, &slice);
        if d <= radius {
            let depth = radius - d;
            if best.is_none_or(|b| depth > b) {
                best = Some(depth);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A descent past a clamp with the cutter wider than its shank (re-review of #604): the
    /// clamp stands above the lowest tip's flutes, and the cutter reaches it on the way down.
    #[test]
    fn the_cutter_reaches_above_the_lowest_flutes() {
        let path = [Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, 30.0)];
        let clamp = bx(Vec3::new(4.0, -1.0, 20.0), Vec3::new(6.0, 1.0, 25.0));
        let d = column_over_polytope(&path, 5.0, (5.0, 10.0, 3.0), &clamp);
        assert!(d.is_some_and(|d| (d - 1.0).abs() < 1e-12), "{d:?}");
        // Just past the cutter: 5.001 mm away is clear, and the shank (3 mm) does not reach.
        let clear = bx(Vec3::new(5.001, -1.0, 20.0), Vec3::new(6.0, 1.0, 25.0));
        assert_eq!(
            column_over_polytope(&path, 5.0, (5.0, 10.0, 3.0), &clear),
            None
        );
        // A shank wider than the cutter keeps its own radius above the flutes.
        let wide = column_over_polytope(&path, 5.0, (2.0, 10.0, 5.0), &clamp);
        assert!(wide.is_some_and(|d| (d - 1.0).abs() < 1e-12), "{wide:?}");
    }

    fn bx(min: Vec3, max: Vec3) -> Vec<Vec3> {
        (0..8)
            .map(|m| {
                Vec3::new(
                    if m & 1 == 0 { min.x } else { max.x },
                    if m & 2 == 0 { min.y } else { max.y },
                    if m & 4 == 0 { min.z } else { max.z },
                )
            })
            .collect()
    }

    /// The column over a footprint meets a body inside the footprint, clear of its edges, and
    /// one beside it within the radius; not one beyond the radius, nor one below the tip.
    #[test]
    fn the_column_meets_a_body_inside_its_footprint() {
        let v = Vec3::new;
        // The footprint of a rapid's box: 40 × 4 mm, its tip at z = 5.
        let foot = [
            v(-20.0, 0.0, 5.0),
            v(20.0, 0.0, 5.0),
            v(20.0, 4.0, 5.0),
            v(-20.0, 4.0, 5.0),
        ];
        let tool = (3.0, 10.0, 3.0);
        // A clamp over the footprint's middle, 20 mm from its ends.
        let inside = bx(v(-1.0, 1.0, 10.0), v(1.0, 3.0, 20.0));
        assert_eq!(column_over_polytope(&foot, 5.0, tool, &inside), Some(3.0));
        let beside = bx(v(-1.0, 6.0, 10.0), v(1.0, 8.0, 20.0));
        let d = column_over_polytope(&foot, 5.0, tool, &beside).expect("2 mm off, radius 3");
        assert!((d - 1.0).abs() < 1e-12, "{d}");
        let far = bx(v(-1.0, 7.5, 10.0), v(1.0, 9.0, 20.0));
        assert_eq!(column_over_polytope(&foot, 5.0, tool, &far), None);
        let below = bx(v(-1.0, 1.0, 0.0), v(1.0, 3.0, 4.9));
        assert_eq!(column_over_polytope(&foot, 5.0, tool, &below), None);
    }

    #[test]
    fn hulls_and_distances() {
        let sq = hull2(vec![
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 2.0],
            [0.0, 2.0],
            [1.0, 1.0],
        ]);
        assert_eq!(sq.len(), 4);
        assert!(inside_hull(&sq, [1.0, 1.0]) && !inside_hull(&sq, [3.0, 1.0]));
        let far = hull2(vec![[5.0, 0.0], [6.0, 0.0], [6.0, 1.0]]);
        assert!((hull_distance(&sq, &far) - 3.0).abs() < 1e-12);
        let cross = hull2(vec![[1.0, -1.0], [1.0, 3.0]]);
        assert_eq!(hull_distance(&sq, &cross), 0.0);
        assert_eq!(hull_distance(&sq, &[]), f64::INFINITY);
    }
}
