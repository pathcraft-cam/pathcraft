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
//! orientation tests (T. H. Cormen et al., "Introduction to Algorithms" (3rd ed., 2009), §33.1).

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
