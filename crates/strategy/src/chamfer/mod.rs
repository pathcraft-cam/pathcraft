//! Chamfer: bevel the top edges of 2D regions with the flank of a chamfer mill or V-bit.
//!
//! Source: elementary geometry of the cone (`pathcraft_tool`, module docs: tip radius a, half
//! angle θ, body radius R, flank radius ρ(h) = a + h·tan θ at height h above the tip) and
//! mathematical morphology (J. Serra, "Image Analysis and Mathematical Morphology", Academic
//! Press 1982, ch. II: dilation, erosion and their distance bounds), on the offset of
//! `geom::offset` (Liu et al. 2007) as `profile` uses it.
//!
//! The part is the set T of its regions, standing with vertical walls up to the edge height
//! `top`, the stock top: a `heights.top` other than it is `unsupported`, since above a lower
//! edge the cone widens into whatever stands higher beside it (a counterbore's wall around the
//! hole at its floor), which needs the in-process material. A tip below the stock's bottom is
//! an error at `width`. A bevel of width W is D = W / tan θ deep. The tip runs e (`tip_offset`) below the
//! bevel's lower end, at `top` − D − e, so the flank and not the tip cuts the edge; the cone is
//! then c = ρ(e) = a + e·tan θ wide at the bevel's lower end, and the tool centre runs on the
//! boundary of T grown by c (`outside`: every selected region grown together, so that
//! neighbours closer than the cone is wide merge; of the regions shrunk by c for `inside`,
//! where the material is around them). At the height w·D/W above the bevel's lower end the flank's
//! radius is c + w, so the tool takes everything nearer than c + w to its path.
//!
//! **No gouge.** The bevelled part is, at that height, T shrunk by w (its erosion T ⊖ w). A
//! point of T ⊖ w has the disc of radius w around it inside T, so it lies at least w further
//! from any point outside T than T itself does; the path lies c from T, hence c + w from
//! T ⊖ w, which the flank's radius never passes. Below the bevel the cone is narrower than c
//! and stays off the wall. So the offset by c alone keeps the whole cone out of the bevelled
//! part, around every corner and beside every neighbouring wall of T, and where the grown
//! regions close a gap or a corner the tool is simply not there.
//!
//! **What it leaves.** Along straight and convex edges the cut is the bevel (a convex corner
//! comes out mitred: the straight passes before and after it cut it). Where the cone's width c
//! does not fit, in gaps, holes and pockets narrower than 2c and inside corners tighter than
//! c, the centre cannot follow the edge at the distance c, and the flank does not reach the
//! bevel's full width there. Those stretches are found on the edge itself: every point of it
//! further than c from all paths lies on one. Each stretch longer than `MIN_STRETCH` is an
//! `unreachable` warning with its location and length; its edge keeps material. An inside
//! corner is rounded by the cone in any case.
//!
//! **Where bevels meet.** A wall narrower than the bevels cut into it loses its top: a rib
//! between two outside edges, a wall between two pockets (`inside`), a corner sharper than 30°.
//! Along each edge the material is measured along the edge's normal up to the first edge that
//! faces it (normals at least 150° apart); a wall w wide with both edges bevelled keeps its top
//! D · (1 − w / 2W) below the edge, with one edge bevelled (the tool does not reach the
//! other) D · (1 − w / W). Each such stretch longer than `MIN_STRETCH` is a `bevels_meet`
//! warning with its location, the wall's width and the drop. Only the selected regions bound
//! the material; unselected geometry beside them is not seen (as in `profile`).
//!
//! The path keeps `WALL_MARGIN` off the walls and the tip the same margin above its height, so
//! that no rounded coordinate cuts into the bevel (a tip 0.001 mm high narrows the flank by
//! 0.001·tan θ everywhere). With `heights.step_down` the bevel is cut in passes of growing
//! depth on the same path; a higher pass is the same cone further from the part. Loops, arcs
//! and lead-ins are `profile`'s (`track`).
//!
//! **Picked slopes (M2j.6).** On a 3D part the edges come from the chamfer faces picked on it
//! (`faces`), at the stock top or below it once what stood above is gone (D136): each band's
//! lower loop is an edge as above, and the band, not the tool, sets where
//! the cut lies: its top at the band's top, its lower end at the band's lower loop (or at the
//! operation's narrower `width` below its top), the centre where the flank stays on the band's
//! free side whatever the tool's angle. The faces give the side, the width and the angle of the
//! tool that fits them; an operation value that would put the tool into the part is an error,
//! one that only leaves material a warning (D132; `faces` has the rules). The faces already show
//! where bevels meet, so `bevels_meet` is a drawing's check.
//!
//! **Picked edges (M2j.16).** On a STEP part the edges may be picked B-rep edges (`edges`):
//! they chain into closed loops, each the edge of the region it bounds (the material for
//! `outside`, the cavity for `inside`, from the faces), bevelled as above at the loop's height,
//! within the scope the oracle's reference models; everything else is `unsupported`.
//!
//! **The way out.** A rapid is judged as the cylinder of the cutter's body radius from its tip
//! (oracle.md §2, "Rapids"), and a cone in its own cut has stock within that radius: it cannot
//! leave by a rapid. So every pass ends with a straight move up along the axis to the highest
//! material (the stock's top, or the edge's where that is higher), which linking feeds like a
//! plunge; the retract starts there. A lead-out has no place before that move, so the job's
//! validation refuses one.

mod edges;
#[cfg(test)]
mod edges_tests;
mod faces;
pub use faces::ANGLE_TOL_DEG;
#[cfg(test)]
mod faces_tests;
#[cfg(test)]
mod tests;

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::Strategy;
use crate::StrategyError;
use crate::Toolpath;
use crate::WALL_MARGIN;
use crate::code;
use crate::fixed_axis;
use crate::planar;
use crate::profile::LINEARIZE_TOL;
use crate::profile::MAX_POINTS;
use crate::profile::traced;
use crate::profile::track_rooms;
use crate::track::Traced;
use crate::track::Track;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::difference;
use pathcraft_geom::m;
use pathcraft_geom::offset_regions;
use pathcraft_job::Chamfer;
use pathcraft_job::ChamferSide;
use pathcraft_job::CutDirection;
use pathcraft_job::Selection;
use pathcraft_tool::Cutter;
use std::collections::BTreeSet;

/// At most this many passes (AGENTS.md rule 3).
pub const MAX_PASSES: usize = 10_000;

/// At most this many places the tool does not fit are reported one by one; the rest are
/// counted.
const MAX_REPORTED: usize = 20;
/// At most this many places, grid entries or distances to a path edge are measured for a short
/// stretch (the limit of the face chamfer's corner pairs, `faces::MAX_PAIRS`).
const MAX_STRETCH_WORK: usize = faces::MAX_PAIRS;

/// The stretches the path `edges` keeps farther from than their own distance (plus `extra`),
/// by more than the path's linearisation tolerance (`profile::LINEARIZE_TOL`): for each, the
/// place along it (every [`EDGE_STEP`], [`places_along`]) where the path keeps farthest beyond its distance, and by
/// how much. An end shared with another stretch needs the larger of the two distances. Stretches at the cut's farthest distance `farthest` set the path and are not measured.
fn short_stretches(
    stretches: &[Stretch],
    edges: &[(Vec2, Vec2)],
    farthest: f64,
    extra: f64,
    ctx: &Context,
) -> Result<Vec<(Vec2, f64)>, StrategyError> {
    // Every EDGE_STEP along every measured stretch, ends included: anything beside it (a
    // neighbour at a corner, another band's stretch or hull) may push the path out anywhere.
    // Each place asks a grid of the path's edges for its nearest one.
    let reach = (farthest + extra).max(EDGE_STEP);
    let too_large = |what: &str, n: usize| {
        StrategyError::new(
            code::TOO_LARGE,
            format!("{}/geometry", ctx.op_pointer),
            format!(
                "the chamfer's stretches and path are too long to check against each other \
                 ({n} {what}, at most {MAX_STRETCH_WORK})"
            ),
        )
    };
    let count = stretches
        .iter()
        .filter(|s| farthest - s.centre > crate::picked::FLAT_TOL)
        .map(|s| places_along((s.b - s.a).length()).len())
        .fold(0usize, usize::saturating_add);
    if count > MAX_STRETCH_WORK {
        return Err(too_large("places", count));
    }
    let grid = EdgeGrid::new(edges, reach).map_err(|n| too_large("grid entries", n))?;
    let mut work = 0usize;
    // The largest distance of the stretches at each end point.
    let key = |p: Vec2| [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits()];
    let mut ends: std::collections::BTreeMap<[u64; 2], f64> = std::collections::BTreeMap::new();
    for s in stretches {
        for e in [s.a, s.b] {
            let c = ends.entry(key(e)).or_insert(s.centre);
            *c = c.max(s.centre);
        }
    }
    let mut short = Vec::new();
    for s in stretches {
        ctx.checkpoint()?;
        if farthest - s.centre <= crate::picked::FLAT_TOL {
            continue;
        }
        let along = places_along((s.b - s.a).length());
        let len = (s.b - s.a).length();
        // An end the stretch shares with another belongs to both: it needs the larger of
        // their distances.
        let at_end = |e: Vec2| {
            ends.get(&key(e))
                .copied()
                .map_or(s.centre, |c| c.max(s.centre))
        };
        let (need_a, need_b) = (at_end(s.a), at_end(s.b));
        let mut worst: Option<(Vec2, f64)> = None;
        for &x in &along {
            let p = if len > 0.0 {
                s.a + (s.b - s.a) * (x / len)
            } else {
                s.a
            };
            let need = if x <= 0.0 {
                need_a
            } else if x >= len {
                need_b
            } else {
                s.centre
            };
            let (d, used) = grid.nearest(p);
            work = work.saturating_add(used);
            if work > MAX_STRETCH_WORK {
                return Err(too_large("distances", work));
            }
            let left = d - (need + extra);
            // The path is measured on its linearisation, which lies up to LINEARIZE_TOL off
            // its arcs: less than that is no shortfall.
            if d.is_finite() && left > LINEARIZE_TOL && worst.is_none_or(|(_, w)| left > w) {
                worst = Some((p, left));
            }
        }
        // A corner two stretches share is reported once.
        if let Some(w) = worst
            && !short.iter().any(|(p, _): &(Vec2, f64)| *p == w.0)
        {
            short.push(w);
        }
    }
    Ok(short)
}

/// The places (mm from the start) where a stretch `len` long is measured: every
/// [`EDGE_STEP`], its ends included.
fn places_along(len: f64) -> Vec<f64> {
    if !(len.is_finite() && len > 0.0) {
        return vec![0.0];
    }
    let n = ((len / EDGE_STEP).ceil() as usize).max(1);
    (0..=n).map(|k| len * k as f64 / n as f64).collect()
}

/// The path's edges in square cells `cell` wide, each edge in every cell its box covers: the
/// nearest edge to a place is found ring by ring outwards from its cell.
struct EdgeGrid<'a> {
    edges: &'a [(Vec2, Vec2)],
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl<'a> EdgeGrid<'a> {
    /// The grid of `edges` in cells at least `cell` wide: wider where the edges' box would
    /// need more cells than there are edges (any width finds the same nearest edge, only more
    /// slowly), so the cells never outnumber the edges. `Err` with the count of entries when the
    /// edges would fill more than [`MAX_STRETCH_WORK`] (the caller's `too_large`).
    fn new(edges: &'a [(Vec2, Vec2)], cell: f64) -> Result<Self, usize> {
        let mut min = Vec2::new(f64::INFINITY, f64::INFINITY);
        let mut max = Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &(a, b) in edges {
            for p in [a, b] {
                min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
                max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
            }
        }
        if !(min.x.is_finite() && min.y.is_finite() && max.x.is_finite() && max.y.is_finite()) {
            min = Vec2::new(0.0, 0.0);
            max = min;
        }
        let budget = edges.len().max(1) as f64;
        let (w, h) = ((max.x - min.x).max(0.0), (max.y - min.y).max(0.0));
        let span = |d: f64, c: f64| (d / c).floor() + 1.0;
        let mut cell = if cell.is_finite() && cell > 0.0 {
            cell
        } else {
            1.0
        };
        // Grow the cell until the cells fit the budget: each doubling quarters their count.
        while span(w, cell) * span(h, cell) > budget {
            cell *= 2.0;
            if !cell.is_finite() {
                return Err(usize::MAX);
            }
        }
        // Both counts are at most `budget`, so they fit a usize.
        let (nx, ny) = (span(w, cell) as usize, span(h, cell) as usize);
        let mut cells = vec![Vec::new(); nx.saturating_mul(ny)];
        let mut refs = 0usize;
        for (i, &(a, b)) in edges.iter().enumerate() {
            let ix = |x: f64| (((x - min.x) / cell).floor().max(0.0) as usize).min(nx - 1);
            let iy = |y: f64| (((y - min.y) / cell).floor().max(0.0) as usize).min(ny - 1);
            let Ok(i) = u32::try_from(i) else {
                return Err(edges.len());
            };
            for y in iy(a.y.min(b.y))..=iy(a.y.max(b.y)) {
                for x in ix(a.x.min(b.x))..=ix(a.x.max(b.x)) {
                    refs = refs.saturating_add(1);
                    if refs > MAX_STRETCH_WORK {
                        return Err(refs);
                    }
                    if let Some(c) = cells.get_mut(y * nx + x) {
                        c.push(i);
                    }
                }
            }
        }
        Ok(EdgeGrid {
            edges,
            min,
            cell,
            nx,
            ny,
            cells,
        })
    }

    /// The distance from `p` to its nearest edge (infinite without edges) and the work it took:
    /// the cells visited and the edge distances. The rings start from `p`'s cell clamped into
    /// the grid, and each walks only its perimeter cells inside the grid. A ring k cells out
    /// holds only edges at least (k − 1)·cell from the clamped cell, and so from `p` (the grid's
    /// box is convex, so `p` is at least as far from any point of it as its projection onto it
    /// is), and the search stops once the nearest found is within that.
    fn nearest(&self, p: Vec2) -> (f64, usize) {
        let clamp = |v: f64, n: usize| -> usize {
            if v.is_finite() && v > 0.0 {
                (v as usize).min(n - 1)
            } else {
                0
            }
        };
        let cx = clamp(((p.x - self.min.x) / self.cell).floor(), self.nx);
        let cy = clamp(((p.y - self.min.y) / self.cell).floor(), self.ny);
        let mut best = f64::INFINITY;
        let mut used = 0usize;
        let visit = |x: usize, y: usize, best: &mut f64, used: &mut usize| {
            *used += 1;
            if let Some(cell) = self.cells.get(y * self.nx + x) {
                for &i in cell {
                    if let Some(&(a, b)) = self.edges.get(i as usize) {
                        *used += 1;
                        *best = best.min(point_segment(p, a, b));
                    }
                }
            }
        };
        let rings = self.nx.max(self.ny);
        for k in 0..=rings {
            if best <= (k as f64 - 1.0) * self.cell {
                break;
            }
            // The ring's rows and columns, clipped to the grid.
            let (x0, x1) = (cx.saturating_sub(k), (cx + k).min(self.nx - 1));
            let (y0, y1) = (cy.saturating_sub(k), (cy + k).min(self.ny - 1));
            if k == 0 {
                visit(cx, cy, &mut best, &mut used);
                continue;
            }
            // The top and bottom rows where they lie k away, and the side columns between.
            if cy >= k {
                for x in x0..=x1 {
                    visit(x, cy - k, &mut best, &mut used);
                }
            }
            if cy + k < self.ny {
                for x in x0..=x1 {
                    visit(x, cy + k, &mut best, &mut used);
                }
            }
            let (ya, yb) = (
                if cy >= k { y0 + 1 } else { y0 },
                if cy + k < self.ny {
                    y1.saturating_sub(1)
                } else {
                    y1
                },
            );
            if ya <= yb {
                for y in ya..=yb {
                    if cx >= k {
                        visit(cx - k, y, &mut best, &mut used);
                    }
                    if cx + k < self.nx {
                        visit(cx + k, y, &mut best, &mut used);
                    }
                }
            }
        }
        (best, used)
    }
}

/// The distance across the axis from `p` to the segment `a`–`b`.
fn point_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 0.0 {
        ((p - a).dot(d) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// Distance (mm) between the points of an edge that are checked for the tool's reach.
const EDGE_STEP: f64 = 0.1;
/// Edges are not checked further apart than this (mm): beyond it the check is `too_large`.
const MAX_EDGE_STEP: f64 = 1.0;
/// At most this many distances are computed by the check.
const MAX_CHECKS: usize = 20_000_000;
/// An edge point is reached when a path passes within the centre's offset and this (mm): the
/// paths are measured on their linearisation, within `LINEARIZE_TOL` of their arcs.
const REACH_TOL: f64 = 0.005;
/// Unreached stretches of edge up to this long (mm) are not reported.
const MIN_STRETCH: f64 = 0.25;

/// Heights closer than this are equal.
const EPS: f64 = 1e-9;

/// A wall is narrower than its two bevels when it is narrower than twice the width by more
/// than this (mm).
const MEET_TOL: f64 = 0.01;
/// Two edges face each other across a wall when their normals are at least 150° apart (the
/// cosine of 150°): the sides of a rib or of a wall between pockets, and corners sharper
/// than 30°. A convex corner of a larger angle is a mitre, not a wall.
const OPPOSITE: f64 = -0.866_025_403_784_438_6;

/// The cone of the operation's tool: tip radius `a`, tan of the half angle `t`, body radius
/// `big_r` and the height `h` where the flank meets the body.
#[derive(Debug, Clone, Copy)]
struct Cone {
    a: f64,
    t: f64,
    big_r: f64,
    h: f64,
}

/// The cone of a chamfer mill or V-bit, or `unsupported` at the operation's `tool` for every
/// other cutter (`plan` refuses them first; this keeps a direct call from bevelling with one).
fn cone(ctx: &Context) -> Result<Cone, StrategyError> {
    let tool = &ctx.tool;
    let at = format!("{}/tool", ctx.op_pointer);
    match tool.cutter {
        Cutter::Chamfer { .. } | Cutter::Vbit { .. } => {}
        Cutter::Flat { .. }
        | Cutter::Ball { .. }
        | Cutter::Bull { .. }
        | Cutter::Engraver { .. }
        | Cutter::ThreadMill { .. }
        | Cutter::Drill { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "chamfer cuts with the flank of a chamfer mill or V-bit: tool T{} ({}) is of \
                     cutter kind `{}` ({})",
                    tool.number,
                    tool.name,
                    tool.cutter.kind(),
                    tool.cutter.kind_name()
                ),
            ));
        }
    }
    let shape = || {
        let h = tool.cutter.cone_height()?;
        let a = tool.cutter.tip_diameter()? / 2.0;
        let big_r = tool.cutter.diameter() / 2.0;
        let t = (big_r - a) / h;
        (h.is_finite() && h > 0.0 && t.is_finite() && t > 0.0 && a >= 0.0).then_some(Cone {
            a,
            t,
            big_r,
            h,
        })
    };
    shape().ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "tool T{} ({}) is no cone: its angle, tip and diameter give no flank",
                tool.number, tool.name
            ),
        )
    })
}

/// The tip heights of the passes, the last the full bevel: `depth` below `top` in equal parts
/// of at most `step`, each `under` further down; `None` for more than [`MAX_PASSES`].
fn passes(top: f64, depth: f64, step: Option<f64>, under: f64) -> Option<Vec<f64>> {
    let n = match step {
        Some(s) => (depth / s - EPS).ceil().max(1.0),
        None => 1.0,
    };
    if !(n.is_finite() && n <= MAX_PASSES as f64) {
        return None;
    }
    let n = n as usize;
    Some(
        (1..=n)
            .map(|k| {
                let d = if k == n {
                    depth
                } else {
                    depth * (k as f64 / n as f64)
                };
                top - d - under
            })
            .collect(),
    )
}

/// Why [`unbevelled`] gave no answer.
enum Unchecked {
    Cancelled,
    TooLarge(String),
}

/// The stretches of the regions' edges the tool does not bevel in full, each with the point in
/// its middle and its length (mm): the edge points further than `off` (and [`REACH_TOL`]) from
/// every path, where the flank that cuts the bevel's full width never comes. Edges are sampled
/// every [`EDGE_STEP`] (further apart on long edges, to stay within [`MAX_CHECKS`]); stretches
/// up to [`MIN_STRETCH`] are left out.
/// The regions' boundaries, linearised and closed (the first point repeated at the end), each
/// with its length, and their whole length. A boundary has its region on the left.
type Loops = (Vec<(Vec<Vec2>, f64)>, f64);

/// What one operation may spend, over all its edges (AGENTS.md rule 3): points of linearised
/// paths and edges ([`MAX_POINTS`]) and distances computed by the checks ([`MAX_CHECKS`]).
#[derive(Debug, Clone, Copy)]
struct Budget {
    points: usize,
    checks: usize,
}

impl Budget {
    fn new() -> Self {
        Budget {
            points: MAX_POINTS,
            checks: MAX_CHECKS,
        }
    }
}

fn edge_loops(regions: &[Region], budget: &mut Budget) -> Result<Loops, Unchecked> {
    let too_large = |e: pathcraft_geom::GeomError| Unchecked::TooLarge(e.to_string());
    let mut loops: Vec<(Vec<Vec2>, f64)> = Vec::new();
    let mut perimeter = 0.0;
    for r in regions {
        for b in std::iter::once(r.outer()).chain(r.holes()) {
            let mut pts = b
                .linearize(LINEARIZE_TOL, budget.points)
                .map_err(too_large)?;
            budget.points = budget.points.saturating_sub(pts.len());
            if let Some(&first) = pts.first() {
                pts.push(first);
            }
            let length: f64 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
            if length.is_finite() && length > 0.0 {
                perimeter += length;
                loops.push((pts, length));
            }
        }
    }
    Ok((loops, perimeter))
}

/// The sampling step along `perimeter` mm of edges when each sample is measured against
/// `against` segments: [`EDGE_STEP`], or further apart to stay within what is left of the
/// operation's checks, which it takes; `too_large` beyond [`MAX_EDGE_STEP`].
fn sample_step(
    perimeter: f64,
    against: usize,
    what: &str,
    budget: &mut Budget,
) -> Result<f64, Unchecked> {
    let step = EDGE_STEP.max(perimeter * against as f64 / budget.checks as f64);
    if step.is_nan() || step > MAX_EDGE_STEP {
        return Err(Unchecked::TooLarge(format!(
            "{perimeter:.0} mm of edges against {against} segments are too many to check {what}"
        )));
    }
    let spent = ((perimeter / step).ceil() + 1.0) * against as f64;
    budget.checks = budget
        .checks
        .saturating_sub(spent.min(usize::MAX as f64) as usize);
    Ok(step)
}

/// The points `each` apart along a closed loop (the k-th (k + ½)·`each` from its start), with
/// the unit direction of the segment each lies on.
fn samples(pts: &[Vec2], length: f64, step: f64) -> (Vec<(Vec2, Vec2)>, f64) {
    let n = (length / step).ceil().max(1.0) as usize;
    let each = length / n as f64;
    let mut out = Vec::with_capacity(n);
    let mut walked = 0.0;
    let mut k = 0;
    for w in pts.windows(2) {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
            continue;
        };
        let len = (b - a).length();
        let dir = if len > 0.0 {
            (b - a) * (1.0 / len)
        } else {
            Vec2::ZERO
        };
        while k < n && (k as f64 + 0.5) * each <= walked + len {
            let t = if len > 0.0 {
                (((k as f64 + 0.5) * each - walked) / len).clamp(0.0, 1.0)
            } else {
                0.0
            };
            out.push((a + (b - a) * t, dir));
            k += 1;
        }
        walked += len;
    }
    (out, each)
}

fn unbevelled(
    regions: &[Region],
    paths: &[Traced],
    off: f64,
    cancel: &pathcraft_geom::Cancel,
    budget: &mut Budget,
) -> Result<Vec<(Vec2, f64)>, Unchecked> {
    let edges: Vec<(Vec2, Vec2)> = paths.iter().flat_map(Traced::edges).collect();
    let (loops, perimeter) = edge_loops(regions, budget)?;
    // One distance per sample and path edge.
    let step = sample_step(perimeter, edges.len(), "where the tool fits", budget)?;
    let reach = off + REACH_TOL;
    let reached = |p: Vec2| near(&edges, p, reach);
    let mut out = Vec::new();
    for (pts, length) in &loops {
        cancel.check().map_err(|_| Unchecked::Cancelled)?;
        let (along, each) = samples(pts, *length, step);
        let samples: Vec<(Vec2, bool)> = along.iter().map(|&(p, _)| (p, reached(p))).collect();
        let n = samples.len();
        let Some(start) = samples.iter().position(|s| s.1) else {
            // The whole loop: a hole or a pocket the tool does not fit in.
            if let Some(&(p, _)) = samples.first() {
                out.push((p, *length));
            }
            continue;
        };
        // From a reached sample once around: every run of unreached ones.
        let mut run: Vec<Vec2> = Vec::new();
        for i in 1..=n {
            let Some(&(p, ok)) = samples.get((start + i) % n) else {
                continue;
            };
            if !ok {
                run.push(p);
                continue;
            }
            let long = run.len() as f64 * each;
            if let Some(&mid) = run.get(run.len() / 2)
                && long > MIN_STRETCH
            {
                out.push((mid, long));
            }
            run.clear();
        }
    }
    Ok(out)
}

/// Whether `p` lies within `reach` of one of the path segments `edges`.
fn near(edges: &[(Vec2, Vec2)], p: Vec2, reach: f64) -> bool {
    edges.iter().any(|&(a, b)| {
        let d = b - a;
        let dd = d.dot(d);
        let t = if dd > 0.0 {
            ((p - a).dot(d) / dd).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p - (a + d * t)).length() <= reach
    })
}

/// A stretch of edge whose wall loses its top: its middle, its length (mm), the wall's width
/// where the edge drops most, that drop (mm) and the stretch's sample points.
struct Met {
    at: Vec2,
    length: f64,
    width: f64,
    drop: f64,
    points: Vec<Vec2>,
}

/// Where the bevels cut a wall's top away: the stretches of the regions' edges whose material,
/// measured along the edge's normal into it up to the first edge facing it ([`OPPOSITE`]), is
/// narrower than the bevels cut into it by more than [`MEET_TOL`]: the bevel's `width` for each
/// of its two edges the tool reaches (an edge further than `off` from every path in `edges`
/// keeps its material). The bevels fall `depth` over `width`, so a wall w wide with both edges
/// bevelled keeps its top `depth` · (1 − w / (2 · `width`)) below the edge, with one
/// `depth` · (1 − w / `width`). The material is the regions (`outside`) or
/// what is around them (`inside`), as far as the selected regions bound it. Stretches up to
/// [`MIN_STRETCH`] are left out; a wall is seen from both its sides.
#[allow(clippy::too_many_arguments)]
fn meeting(
    regions: &[Region],
    outside: bool,
    width: f64,
    depth: f64,
    edges: &[(Vec2, Vec2)],
    off: f64,
    cancel: &pathcraft_geom::Cancel,
    budget: &mut Budget,
) -> Result<Vec<Met>, Unchecked> {
    let (loops, perimeter) = edge_loops(regions, budget)?;
    // Each segment with the unit normal pointing into the material: boundaries have their
    // region on the left.
    let into = |d: Vec2| if outside { d.perp() } else { -d.perp() };
    let segs: Vec<(Vec2, Vec2, Vec2)> = loops
        .iter()
        .flat_map(|(pts, _)| pts.windows(2))
        .filter_map(|w| {
            let (&a, &b) = (w.first()?, w.get(1)?);
            let len = (b - a).length();
            (len > 0.0).then(|| (a, b, into((b - a) * (1.0 / len))))
        })
        .collect();
    let against = segs.len().saturating_add(edges.len());
    let step = sample_step(perimeter, against, "where the bevels meet", budget)?;
    let reach = off + REACH_TOL;
    // The wall's width from `p` along `n` and how far its top drops, when it drops.
    let narrow = |p: Vec2, n: Vec2| -> Option<(f64, f64)> {
        let mut first: Option<(f64, Vec2)> = None;
        for &(a, b, n2) in &segs {
            let e = b - a;
            let den = n.cross(e);
            if den.abs() < 1e-12 {
                continue;
            }
            let t = (a - p).cross(e) / den;
            let s = (a - p).cross(n) / den;
            if t > 1e-6 && (-1e-9..=1.0 + 1e-9).contains(&s) && first.is_none_or(|f| t < f.0) {
                first = Some((t, n2));
            }
        }
        let (t, n2) = first?;
        if t >= 2.0 * width - MEET_TOL || n.dot(n2) > OPPOSITE {
            return None;
        }
        // The bevels on the wall's two sides, where the tool reaches them.
        let sides = [p, p + n * t]
            .iter()
            .filter(|&&q| near(edges, q, reach))
            .count();
        let cut = sides as f64 * width;
        (t < cut - MEET_TOL).then(|| (t, depth * (1.0 - t / cut)))
    };
    let mut out = Vec::new();
    let mut flush = |run: &mut Vec<(Vec2, f64, f64)>, long: f64| {
        if let Some(&(at, _, _)) = run.get(run.len() / 2)
            && long > MIN_STRETCH
        {
            let (width, drop) = run.iter().fold((0.0, f64::NEG_INFINITY), |m, r| {
                if r.2 > m.1 { (r.1, r.2) } else { m }
            });
            out.push(Met {
                at,
                length: long,
                width,
                drop,
                points: run.iter().map(|r| r.0).collect(),
            });
        }
        run.clear();
    };
    for (pts, length) in &loops {
        cancel.check().map_err(|_| Unchecked::Cancelled)?;
        let (along, each) = samples(pts, *length, step);
        let walls: Vec<(Vec2, Option<(f64, f64)>)> = along
            .iter()
            .map(|&(p, d)| (p, (d != Vec2::ZERO).then(|| narrow(p, into(d))).flatten()))
            .collect();
        let n = walls.len();
        let mut run: Vec<(Vec2, f64, f64)> = Vec::new();
        let Some(start) = walls.iter().position(|s| s.1.is_none()) else {
            // The whole loop: a ring narrower than its bevels.
            run.extend(walls.iter().filter_map(|&(p, w)| w.map(|(w, d)| (p, w, d))));
            flush(&mut run, *length);
            continue;
        };
        // From a sample on a wide enough stretch once around: every run of narrow ones.
        for i in 1..=n {
            let Some(&(p, w)) = walls.get((start + i) % n) else {
                continue;
            };
            match w {
                Some((w, d)) => run.push((p, w, d)),
                None => {
                    let long = run.len() as f64 * each;
                    flush(&mut run, long);
                }
            }
        }
    }
    Ok(out)
}

impl Strategy for Chamfer {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let cone = cone(ctx)?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let (width, under) = (self.width, self.tip_offset);
        if !(width.is_finite() && width > 0.0) {
            return err(
                code::INVALID_VALUE,
                "/kind/chamfer/width",
                format!("must be above 0, is {width}"),
            );
        }
        if !(under.is_finite() && under >= 0.0) {
            return err(
                code::INVALID_VALUE,
                "/kind/chamfer/tip_offset",
                format!("must not be negative, is {under}"),
            );
        }
        let h = ctx.heights;
        let allowance = |v: Option<f64>, field: &str| match v {
            Some(a) if !(a.is_finite() && a >= 0.0) => Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}{field}"),
                format!("must not be negative, is {a}"),
            )),
            other => Ok(other.unwrap_or(0.0)),
        };
        let allow_xy = allowance(h.allowance_xy, "/heights/allowance_xy")?;
        let allow_z = allowance(h.allowance_z, "/heights/allowance_z")?;
        let depth = width / cone.t;
        // The flank must reach from the tip up to the top of the bevel.
        let reach = depth + under;
        let widest = cone.big_r - cone.a - under * cone.t;
        let flank = ctx.tool.flute_length.min(cone.h);
        // Picked slopes check their own cut (`faces`).
        let picked = matches!(ctx.select, Selection::Faces(_));
        if !picked && !(reach.is_finite() && reach <= flank * (1.0 + 1e-12)) {
            let tool = format!("tool T{} ({})", ctx.tool.number, ctx.tool.name);
            return if widest > 0.0 && cone.h <= ctx.tool.flute_length {
                err(
                    code::INVALID_VALUE,
                    "/kind/chamfer/width",
                    format!(
                        "a bevel {width} mm wide with the tip {under} mm below it needs {reach:.3} \
                         mm of flank, and the flank of {tool} is {:.3} mm high; with this tip \
                         offset it bevels at most {widest:.3} mm",
                        cone.h
                    ),
                )
            } else if cone.h <= ctx.tool.flute_length {
                err(
                    code::INVALID_VALUE,
                    "/kind/chamfer/tip_offset",
                    format!(
                        "the flank of {tool} is {:.3} mm high: with the tip {under} mm below the \
                         bevel none of it is left to cut with",
                        cone.h
                    ),
                )
            } else {
                err(
                    code::INVALID_VALUE,
                    "/kind/chamfer/width",
                    format!(
                        "a bevel {width} mm wide with the tip {under} mm below it needs {reach:.3} \
                         mm of flank, more than the flute length {} mm of {tool}",
                        ctx.tool.flute_length
                    ),
                )
            };
        }
        let stock_top = ctx.stock.max.z;
        if let Some(t) = h.top
            && !t.is_finite()
        {
            return err(
                code::INVALID_VALUE,
                "/heights/top",
                format!("must be finite, is {t}"),
            );
        }
        if let Some(t) = h.top
            && (t - stock_top).abs() > EPS
        {
            return err(
                code::UNSUPPORTED,
                "/heights/top",
                format!(
                    "chamfer bevels the edges at the stock top ({stock_top}): edges at {t} are \
                     not implemented (above a lower edge the cone widens into whatever material \
                     stands higher beside it, which needs the material an earlier operation \
                     left); remove `heights.top`"
                ),
            );
        }
        if let Some(s) = h.step_down
            && !(s.is_finite() && s > 0.0)
        {
            return err(
                code::INVALID_VALUE,
                "/heights/step_down",
                format!("must be above 0, is {s}"),
            );
        }
        let mut diagnostics = Vec::new();
        // The edges and how each is cut: a drawing's and picked edges' (`edges`) at their
        // top, picked slopes' from their bands (`faces`).
        let flat = |regions: Vec<Region>, top: f64| Cut {
            regions,
            top,
            depth,
            under,
            centre: cone.a + under * cone.t,
            meet: true,
            upper: Vec::new(),
            upper_width: 0.0,
            stretches: Vec::new(),
            hulls: Vec::new(),
        };
        let cuts: Vec<Cut> = if picked {
            faces::cuts(self, ctx, &cone, &mut diagnostics)?
        } else if matches!(ctx.select, Selection::Edges(_)) {
            edges::edges(self, ctx, &cone, depth)?
                .into_iter()
                // The loop's own height, within `faces::TOP_TOL` of the stock top: the bevel
                // follows the part's edge, not the stock's.
                .map(|e| flat(e.regions, e.low + depth))
                .collect()
        } else {
            vec![flat(planar::selected_regions(ctx, &ctx.select)?, stock_top)]
        };
        let params = Params {
            cone,
            width,
            // Raised by the allowance and by the margin against rounding (module docs).
            lift: allow_z + WALL_MARGIN,
            allow_xy,
        };
        let mut chains = Vec::new();
        let mut budget = Budget::new();
        for cut in &cuts {
            ctx.checkpoint()?;
            bevel(
                self,
                ctx,
                &params,
                cut,
                &mut budget,
                &mut chains,
                &mut diagnostics,
            )?;
        }
        if chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no edges to bevel among the selection: chamfer follows closed curves the tool \
                 fits beside"
                    .to_owned(),
            );
        }
        Ok(Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: true,
                links: Vec::new(),
            },
            diagnostics,
        })
    }
}

/// What every edge of one operation is bevelled with: the cone, the bevel's width, the lift of
/// the tip (allowance and margin) and the allowance across the axis.
#[derive(Debug, Clone, Copy)]
struct Params {
    cone: Cone,
    width: f64,
    lift: f64,
    allow_xy: f64,
}

/// How the edges of `regions` are cut: the bevel's top at `top`, its lowest pass `depth` below
/// it with the tip `under` further down, the tool's centre `centre` from the edge (before the
/// allowance and the margin); `meet` checks where the bevels cut a wall's top away (a drawing's
/// edges; the faces of a 3D part already show it).
#[derive(Debug, Clone)]
pub(super) struct Cut {
    pub regions: Vec<Region>,
    pub top: f64,
    pub depth: f64,
    pub under: f64,
    pub centre: f64,
    pub meet: bool,
    /// A picked band's upper loops, `upper_width` from its lower ones: where the centre runs
    /// over the band (a narrower cut), the cut is checked for reach at them (`bevel`).
    pub upper: Vec<Polyline>,
    pub upper_width: f64,
    /// A picked band whose faces place the tool at different distances (a cone's chords
    /// beside planar strips): each segment of its lower loop with its own centre distance, no
    /// more than `centre`. Empty: every segment takes `centre`.
    pub stretches: Vec<Stretch>,
    /// The edges of a band's curved faces, each with the flank's width at its two ends: the
    /// tool centre stays out of the hull of the two discs (plus the allowance and the margin).
    pub hulls: Vec<TaperedEdge>,
}

/// An edge of a curved face's facet and the flank's width at each end (mm).
#[derive(Debug, Clone, Copy)]
pub(super) struct TaperedEdge {
    pub a: Vec2,
    pub ra: f64,
    pub b: Vec2,
    pub rb: f64,
}

/// A segment of a band's lower loop and the centre distance its own facets need.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stretch {
    pub a: Vec2,
    pub b: Vec2,
    pub centre: f64,
}

/// The tool-centre areas of a cut whose stretches need different centre distances (module
/// docs): the regions offset by the nearest stretch's distance `near`, then kept clear of
/// every stretch that needs more by the capsule round it, as wide as its own distance
/// (`extra` added to each). Outside, the capsules join the grown regions (taken away from their
/// complement in a box round them); inside, they are taken away from the shrunk ones.
fn stretched_sets(
    regions: &[Region],
    stretches: &[Stretch],
    hulls: &[TaperedEdge],
    near: f64,
    extra: f64,
    outside: bool,
    ctx: &Context,
) -> Result<Vec<Region>, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let geo = |e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry"),
            format!("the chamfer's tool-centre path by stretches: {e}"),
        )
    };
    let limits = OffsetLimits::default();
    let mut caps: Vec<Region> = Vec::new();
    for s in stretches {
        let r = s.centre + extra;
        if s.centre - (near - extra) > crate::picked::FLAT_TOL && r > 0.0 {
            caps.extend(capsule(s.a, s.b, r).map_err(geo)?);
        }
    }
    // Each curved facet's edges, only where they may reach beyond the nearest distance
    // (`hull_within`): the others add nothing to the area.
    let mut boundary: Vec<(Vec2, Vec2)> = Vec::new();
    for r in regions {
        for l in std::iter::once(r.outer()).chain(r.holes()) {
            let pts = l.linearize(LINEARIZE_TOL, MAX_POINTS).map_err(geo)?;
            boundary.extend(
                pts.windows(2)
                    .filter_map(|w| Some((*w.first()?, *w.get(1)?))),
            );
            if let (Some(&a), Some(&b)) = (pts.last(), pts.first()) {
                boundary.push((a, b));
            }
        }
    }
    let work = hulls.len().saturating_mul(2).saturating_mul(boundary.len());
    if work > MAX_STRETCH_WORK {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/geometry"),
            format!(
                "the chamfer's curved faces are too finely divided to place the tool round \
                 ({work} distances, at most {MAX_STRETCH_WORK})"
            ),
        ));
    }
    let mut seen: BTreeSet<([u64; 2], [u64; 2])> = BTreeSet::new();
    for h in hulls {
        ctx.checkpoint()?;
        let k = |p: Vec2| [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits()];
        let key = if k(h.a) <= k(h.b) {
            (k(h.a), k(h.b))
        } else {
            (k(h.b), k(h.a))
        };
        if !seen.insert(key) {
            continue;
        }
        let (ra, rb) = (h.ra + extra, h.rb + extra);
        if hull_within(regions, &boundary, outside, (h.a, ra), (h.b, rb), near) {
            continue;
        }
        caps.extend(tapered(h.a, ra, h.b, rb).map_err(geo)?);
    }
    let base = if outside {
        offset_regions(regions, near, limits).map_err(geo)?
    } else {
        let mut v = Vec::new();
        for r in regions {
            v.extend(r.offset(-near, limits).map_err(geo)?);
        }
        v
    };
    if caps.is_empty() {
        return Ok(base);
    }
    if outside {
        let mut bb = base
            .iter()
            .chain(caps.iter())
            .map(Region::bbox)
            .reduce(pathcraft_geom::Aabb2::union)
            .ok_or_else(|| geo(pathcraft_geom::GeomError::TooFewVertices))?;
        let pad = Vec2::new(1.0, 1.0);
        bb.min = bb.min - pad;
        bb.max = bb.max + pad;
        let frame = rect(bb.min, bb.max).map_err(geo)?;
        let mut free = difference(std::slice::from_ref(&frame), &base, limits).map_err(geo)?;
        for c in &caps {
            ctx.checkpoint()?;
            free = difference(&free, std::slice::from_ref(c), limits).map_err(geo)?;
        }
        difference(std::slice::from_ref(&frame), &free, limits).map_err(geo)
    } else {
        let mut sets = base;
        for c in &caps {
            ctx.checkpoint()?;
            sets = difference(&sets, std::slice::from_ref(c), limits).map_err(geo)?;
        }
        Ok(sets)
    }
}

/// The points within `r` of the segment `a`–`b`: two straight sides and a half circle round
/// each end, counter-clockwise; a segment of no length is the disc.
fn capsule(a: Vec2, b: Vec2, r: f64) -> Result<Option<Region>, pathcraft_geom::GeomError> {
    let d = b - a;
    let len = d.length();
    let ring = if len <= pathcraft_geom::MIN_SEGMENT {
        let e = Vec2::new(r, 0.0);
        vec![
            pathcraft_geom::Vertex::arc(a + e, 1.0),
            pathcraft_geom::Vertex::arc(a - e, 1.0),
        ]
    } else {
        let u = d * (1.0 / len);
        // The left normal.
        let n = Vec2::new(-u.y, u.x) * r;
        vec![
            pathcraft_geom::Vertex::line(a - n),
            pathcraft_geom::Vertex::arc(b - n, 1.0),
            pathcraft_geom::Vertex::line(b + n),
            pathcraft_geom::Vertex::arc(a + n, 1.0),
        ]
    };
    Ok(Some(Region::new(Polyline::new(ring, true)?, Vec::new())?))
}

/// Whether the hull of the discs `a.1` round `a.0` and `b.1` round `b.0` certainly lies within
/// the regions grown by `near` (outside) or outside them shrunk by `near` (inside), so that it
/// adds nothing to the tool-centre area. Both ends must lie on the regions' side (inside them
/// for `outside`, outside for an inside cut), their depth being their distance to the boundary
/// less the linearisation tolerance. Along the edge the radius is affine and the depth
/// 1-Lipschitz, so depth(t) ≥ max(da − tL, db − (1 − t)L): the hull is within when r(t) ≤
/// near + that bound for every t, a piecewise linear condition checked at t = 0, 1 and where
/// the two bounds cross.
fn hull_within(
    regions: &[Region],
    boundary: &[(Vec2, Vec2)],
    outside: bool,
    a: (Vec2, f64),
    b: (Vec2, f64),
    near: f64,
) -> bool {
    let ((pa, ra), (pb, rb)) = (a, b);
    let on_side = |p: Vec2| regions.iter().any(|r| r.contains(p)) == outside;
    if !(on_side(pa) && on_side(pb)) {
        return false;
    }
    let depth = |p: Vec2| {
        boundary
            .iter()
            .map(|&(u, v)| point_segment(p, u, v))
            .fold(f64::INFINITY, f64::min)
            - LINEARIZE_TOL
    };
    let (da, db) = (depth(pa), depth(pb));
    let l = (pb - pa).length();
    if !(da.is_finite() && db.is_finite() && l.is_finite()) {
        return false;
    }
    let slack = |t: f64| {
        let r = ra + (rb - ra) * t;
        let d = (da - t * l).max(db - (1.0 - t) * l);
        near + d - r
    };
    let cross = if l > 0.0 {
        ((da - db + l) / (2.0 * l)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    [0.0, 1.0, cross].into_iter().all(|t| slack(t) >= 0.0)
}

/// The hull of the disc of radius `ra` round `a` and that of `rb` round `b`, counter-clockwise:
/// the larger disc alone where it holds the other.
fn tapered(
    a: Vec2,
    ra: f64,
    b: Vec2,
    rb: f64,
) -> Result<Option<Region>, pathcraft_geom::GeomError> {
    if !(ra > 0.0 || rb > 0.0) {
        return Ok(None);
    }
    let d = (b - a).length();
    if d <= pathcraft_geom::MIN_SEGMENT || d <= (ra - rb).abs() {
        let (c, r) = if ra >= rb { (a, ra) } else { (b, rb) };
        return capsule(c, c, r);
    }
    let u = (b - a) * (1.0 / d);
    let w = Vec2::new(-u.y, u.x);
    // The outer tangents touch both circles where the normal makes ψ with u, cos ψ = (ra − rb)/d.
    let cos_psi = ((ra - rb) / d).clamp(-1.0, 1.0);
    let sin_psi = (1.0 - cos_psi * cos_psi).max(0.0).sqrt();
    let n_plus = u * cos_psi + w * sin_psi;
    let n_minus = u * cos_psi - w * sin_psi;
    let psi = m::acos(cos_psi);
    // Counter-clockwise: along the right tangent, round b through +u, back along the left one,
    // round a through −u.
    let ring = vec![
        pathcraft_geom::Vertex::line(a + n_minus * ra),
        pathcraft_geom::Vertex::arc(b + n_minus * rb, m::tan(psi / 2.0)),
        pathcraft_geom::Vertex::line(b + n_plus * rb),
        pathcraft_geom::Vertex::arc(a + n_plus * ra, m::tan((m::PI - psi) / 2.0)),
    ];
    Ok(Some(Region::new(Polyline::new(ring, true)?, Vec::new())?))
}

/// The axis-aligned rectangle from `min` to `max`, counter-clockwise.
fn rect(min: Vec2, max: Vec2) -> Result<Region, pathcraft_geom::GeomError> {
    let v = |x: f64, y: f64| pathcraft_geom::Vertex::line(Vec2::new(x, y));
    Region::new(
        Polyline::new(
            vec![
                v(min.x, min.y),
                v(max.x, min.y),
                v(max.x, max.y),
                v(min.x, max.y),
            ],
            true,
        )?,
        Vec::new(),
    )
}

/// Bevels the edges of `cut` as `op` asks within the operation's `budget`: appends their
/// chains (each path's group after those already in `chains`) and warnings.
fn bevel(
    op_kind: &Chamfer,
    ctx: &Context,
    p: &Params,
    cut: &Cut,
    budget: &mut Budget,
    chains: &mut Vec<Chain>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), StrategyError> {
    let op = ctx.op_pointer.as_str();
    let err =
        |code, field: &str, msg: String| Err(StrategyError::new(code, format!("{op}{field}"), msg));
    let (cone, width, under, depth, top) = (p.cone, p.width, cut.under, cut.depth, cut.top);
    let regions = cut.regions.as_slice();
    let off = cut.centre + p.allow_xy + WALL_MARGIN;
    let h = ctx.heights;
    let Some(tips) = passes(top + p.lift, depth, h.step_down, under) else {
        return err(
            code::TOO_LARGE,
            "/heights/step_down",
            format!("more than {MAX_PASSES} passes"),
        );
    };
    let lowest = tips.last().copied().unwrap_or(top);
    if let Some(floor) = h.bottom
        && lowest < floor - EPS
    {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!(
                "the tip runs at {lowest:.3} ({depth:.3} mm of bevel and {under} mm of tip \
                     offset below the edge at {top}), below the floor {floor}; use a narrower \
                     bevel or a smaller tip offset"
            ),
        );
    }
    let stock_bottom = ctx.stock.min.z;
    if lowest.is_nan() || lowest < stock_bottom - EPS {
        return err(
            code::INVALID_VALUE,
            "/kind/chamfer/width",
            format!(
                "the tip runs at {lowest:.3} ({depth:.3} mm of bevel and {under} mm of tip \
                     offset below the edge at {top}), below the stock's bottom {stock_bottom}; \
                     use a narrower bevel, a smaller tip offset or a tool of a wider angle"
            ),
        );
    }

    // How far the centre stays from the edge: the cone's width where a drawing's bevel ends.
    let c = cut.centre;
    let outside = op_kind.side == ChamferSide::Outside;
    let climb = op_kind.direction == CutDirection::Climb;
    // Climb keeps the remaining material on the right of the travel, conventional on the left.
    let keep = Some(if climb { Side::Right } else { Side::Left });
    let geo = |ri: usize, e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry"),
            format!("region {ri}: {e}"),
        )
    };
    let too_many = |m: String| StrategyError::new(code::TOO_LARGE, format!("{op}/geometry"), m);
    let mut paths: Vec<Traced> = Vec::new();
    // The tool-centre areas the paths bound (for measuring room for leads).
    let mut sets: Vec<Region> = Vec::new();
    let all = |e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry"),
            format!("the selected regions grown by {off:.3} mm: {e}"),
        )
    };
    // The areas whose boundaries the centre follows.
    if !cut.stretches.is_empty() {
        // Each stretch at its own distance (module docs): from the nearest, kept clear of the
        // farther ones.
        let extra = p.allow_xy + WALL_MARGIN;
        let near = cut.stretches.iter().map(|s| s.centre).fold(c, f64::min) + extra;
        sets = stretched_sets(
            regions,
            &cut.stretches,
            &cut.hulls,
            near,
            extra,
            outside,
            ctx,
        )?;
    } else if outside {
        // Grown together: where two regions stand closer than the cone is wide, their
        // grown areas merge, and the centre stays out of the gap between them.
        sets = offset_regions(regions, off, OffsetLimits::default()).map_err(all)?;
    } else {
        for (ri, r) in regions.iter().enumerate() {
            ctx.checkpoint()?;
            sets.extend(
                r.offset(-off, OffsetLimits::default())
                    .map_err(|e| geo(ri, e))?,
            );
        }
    }
    // Boundaries have their area on the left. Climb keeps the remaining material on the
    // right: for `outside` that is the regions (reverse), for `inside` it is the material
    // around them (keep).
    let reverse = outside == climb;
    for g in &sets {
        for b in std::iter::once(g.outer()).chain(g.holes()) {
            paths.push(traced(b, reverse, keep, &mut budget.points).map_err(too_many)?);
        }
    }

    // Where the cone's width does not fit beside the edge (module docs).
    ctx.checkpoint()?;
    // A picked band's cut is checked for reach at the band's upper loops, the top of the cut,
    // whatever the centre's side of the edge (a narrower cut runs it over the band): a straight
    // run passes them `off` + the band's width away (a signed distance from the edge), and
    // wherever the path keeps further from them, round a reflex corner, the cone leaves the
    // cut's corner standing. A drawing's edge is its own target.
    let (checked, reach): (Vec<Region>, f64) = if cut.upper.is_empty() {
        (regions.to_vec(), off)
    } else {
        let mut upper = Vec::with_capacity(cut.upper.len());
        for l in &cut.upper {
            let ccw = match l.signed_area() {
                Some(a) if a < 0.0 => l.reversed(),
                _ => l.clone(),
            };
            upper.push(Region::new(ccw, Vec::new()).map_err(|e| geo(0, e))?);
        }
        (upper, (off + cut.upper_width).max(0.0))
    };
    let unreached =
        unbevelled(&checked, &paths, reach, &ctx.cancel, budget).map_err(|e| match e {
            Unchecked::Cancelled => crate::cancelled(op),
            Unchecked::TooLarge(m) => too_many(m),
        })?;
    for (at, length) in unreached.iter().take(MAX_REPORTED) {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the tool, {:.3} mm wide at its tip offset, does not fit beside {length:.1} mm \
                     of edge near {} (an inside corner, a gap, a hole or a pocket tighter than \
                     that); the edge there is not bevelled, or only in part",
                2.0 * c,
                crate::place(*at)
            ),
            at: None,
        });
    }
    if unreached.len() > MAX_REPORTED {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: format!("{op}/geometry"),
            message: format!(
                "{} more places where the tool does not fit beside the edge",
                unreached.len() - MAX_REPORTED
            ),
            at: None,
        });
    }

    // A stretch the path keeps farther from than its own distance (next to one that needs
    // more): the bevel there is cut short by the difference, a warning with the amount.
    if !cut.stretches.is_empty() {
        let extra = p.allow_xy + WALL_MARGIN;
        let edges: Vec<(Vec2, Vec2)> = paths.iter().flat_map(Traced::edges).collect();
        let short = short_stretches(&cut.stretches, &edges, c, extra, ctx)?;
        for (at, left) in short.iter().take(MAX_REPORTED) {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::UNREACHABLE,
                pointer: format!("{op}/geometry"),
                message: format!(
                    "near {at} the tool keeps {left:.3} mm farther from the edge than the bevel \
                     needs (beside faces that need more room, or where facets meet at an angle \
                     the round flank cannot fill): up to that much of the bevel is left along \
                     its lower edge there"
                ),
                at: Some(pathcraft_geom::Vec3::new(at.x, at.y, top - depth)),
            });
        }
        if short.len() > MAX_REPORTED {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::UNREACHABLE,
                pointer: format!("{op}/geometry"),
                message: format!(
                    "{} more places where the bevel is left short along its lower edge",
                    short.len() - MAX_REPORTED
                ),
                at: short
                    .get(MAX_REPORTED)
                    .map(|(p, _)| pathcraft_geom::Vec3::new(p.x, p.y, top - depth)),
            });
        }
    }

    // Where the bevels cut a wall's top away (module docs).
    ctx.checkpoint()?;
    let path_edges: Vec<(Vec2, Vec2)> = paths.iter().flat_map(Traced::edges).collect();
    let met = if cut.meet {
        meeting(
            regions,
            outside,
            width,
            depth,
            &path_edges,
            off,
            &ctx.cancel,
            budget,
        )
        .map_err(|e| match e {
            Unchecked::Cancelled => crate::cancelled(op),
            Unchecked::TooLarge(m) => too_many(m),
        })?
    } else {
        Vec::new()
    };
    // A wall is met from both its sides: a stretch beside one already reported is the
    // same wall.
    let mut shown: Vec<&Met> = Vec::new();
    let mut more = 0usize;
    for m in &met {
        let same = |e: &&Met| e.points.iter().any(|&q| (q - m.at).length() <= 2.0 * width);
        if shown.iter().any(same) {
            continue;
        }
        if shown.len() == MAX_REPORTED {
            more += 1;
            continue;
        }
        shown.push(m);
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::BEVELS_MEET,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the bevels cut away the top of the material along {:.1} mm of edge near \
                     {}: it is {:.3} mm wide there, narrower than the bevels {width} mm wide cut \
                     into it from its edges, so the edge drops by up to {:.3} mm",
                m.length,
                crate::place(m.at),
                m.width,
                m.drop
            ),
            at: None,
        });
    }
    if more > 0 {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::BEVELS_MEET,
            pointer: format!("{op}/geometry"),
            message: format!("{more} more places where the bevels cut a wall's top away"),
            at: None,
        });
    }

    // Room for leads, measured only when the operation asks for them.
    let waste = Some(if climb { Side::Left } else { Side::Right });
    let edges: Vec<(Vec2, Vec2)> = if ctx.wants_leads { path_edges } else { vec![] };
    let allowed = |p: Vec2| {
        let inside = sets.iter().any(|r| r.contains(p));
        if outside { !inside } else { inside }
    };
    // Whether the cone, as wide as it is at the stock's top, meets the stock box when it
    // comes down at `p` to the tip height `z`: only then the entry lowers it into material.
    let stock = ctx.stock;
    let enters = |p: Vec2, z: f64| {
        if z >= stock.max.z {
            return false;
        }
        let rho = (cone.a + (stock.max.z - z) * cone.t).min(cone.big_r);
        let dx = (stock.min.x - p.x).max(p.x - stock.max.x).max(0.0);
        let dy = (stock.min.y - p.y).max(p.y - stock.max.y).max(0.0);
        Vec2::new(dx, dy).length() < rho
    };
    // The way out goes up to the highest material: the stock's top, or the bevel's where
    // that is higher.
    let material_top = top.max(stock.max.z);
    let first_group = chains.iter().map(|c| c.group + 1).max().unwrap_or(0);
    for (gi, path) in paths.iter().enumerate() {
        let whole: Track = path.whole();
        let (lead_room, line_room) = track_rooms(&whole, waste, &edges, &allowed);
        let start = whole.first();
        for &z in &tips {
            let (mut points, mut bends) = whole.lift(z);
            // The way out (module docs): straight up to the material's top.
            crate::feed_out(&mut points, &mut bends, material_top);
            chains.push(Chain {
                points,
                bends,
                material_top,
                enters_material: start.is_none_or(|p| enters(p, z)),
                dwell: None,
                group: first_group + gi,
                entry_room: 0.0,
                waste,
                lead_room,
                line_room,
                feed_scale: Vec::new(),
                power: Vec::new(),
            });
        }
    }
    Ok(())
}
