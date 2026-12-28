//! V-carving: a V-bit follows the medial axis of 2D regions at the depth where it is as wide as
//! the region, so its flanks cut the drawn outline at the top and sloped walls below it.
//!
//! Source: the medial axis transform, H. Blum, "A transformation for extracting new descriptors
//! of shape", in W. Wathen-Dunn (ed.), "Models for the Perception of Speech and Visual Form",
//! MIT Press 1967: a region is the union of its maximal inscribed discs, whose centres are the
//! medial axis and whose radii are the clearance r along it (`geom::medial_axis`, M5.6). The
//! depth is elementary geometry of the cone (`pathcraft_tool`, module docs): a cone of half
//! angle θ with a tip flat of radius a, its tip h below the top, cuts the disc of radius
//! a + h·tan θ out of the top plane. It cuts exactly the maximal disc of radius r at
//!
//! ```text
//! h(r) = (r − a) / tan θ
//! ```
//!
//! and no deeper tip keeps both walls. The cone at an axis point lies inside the cones of the
//! discs around it, so the tool moving along the axis at h(r) carves the surface whose depth at
//! a point p of the region is d(p) / tan θ, d being the distance to the outline (and no more
//! than h(r) within a of the axis, where the tip flat cuts): walls at the bit's angle from the
//! outline down, meeting along the axis. In a convex corner r falls to 0 and the tool rises to
//! the top, which is what keeps the corner sharp.
//!
//! # The start depth
//!
//! With a start depth S (`Vcarve::start_depth`) the walls meet the outline S below the top:
//!
//! ```text
//! h(r) = S + (r − a) / tan θ
//! ```
//!
//! The cone with its tip there is r + (S − z)·tan θ wide at a depth z above its tip. Each
//! maximal disc of the region is grown by the same (S − z)·tan θ, and the union of the discs
//! grown by δ is the region grown by δ (a dilation distributes over the union), so the carving
//! at z < S is the region grown by (S − z)·tan θ and at z > S the region shrunk by
//! (z − S)·tan θ: its depth at a point at the signed distance d from the outline (negative
//! outside) is S + d / tan θ, down to the limits. The limits and a flat floor stay where they
//! are, measured from the stock top. In a convex corner of the region the tool no longer rises
//! to the top but to S − a / tan θ, and the grown region's corner is rounded with the radius
//! (S − z)·tan θ about the drawn corner; a reflex corner of the region stays sharp as it grows.
//!
//! An inlay's plug (D79) is such a carving of the background around the mirrored design, the
//! design's shapes its islands: the material standing at z < S is the design shrunk by
//! ρ = (S − z)·tan θ, which is the pocket (the design carved from the top) at the depth S − z.
//! Shrinking keeps a convex corner sharp (a corner rounded with a radius below ρ, too, comes
//! out sharp: its rounding offsets to nothing) and rounds a concave one with ρ about the drawn
//! corner, on the plug as in the pocket at the matching depth: turned over with its face S
//! deep, the plug meets the pocket's walls and corners everywhere, the glue gap stays under its
//! face. The wall margin keeps each part on its own side of the drawing, so with both the plug
//! stands up to 2·[`margin`] / tan θ higher. A tip flat of radius a cuts a grown disc only
//! down to where it is a wide, so where r < a the walls do not reach the outline at S (an
//! `unreachable` warning): the pocket's convex corners are rounded with a at every depth
//! while the plug's stay sharp, and the plug's concave corners keep material where ρ < a, so
//! the two meet at the corners first.
//!
//! # The path
//!
//! Each selected region's axis is a graph of edges whose points carry r, with r linear between
//! two points within the axis tolerance ([`AXIS_TOL`], in position and radius). The edges are
//! joined into trails (walks that use every edge once: from a node with an odd number of unused
//! edges, a corner first, along the unused edge of lowest index until none is left), so an
//! axis whose nodes with an odd number of edges (corners and junctions of three) number n is
//! cut in n/2 chains, the fewest there are. A disc's axis is one node: a single plunge.
//!
//! - **Wall margin.** The clearance is taken [`margin`] smaller than it is, which makes up for
//!   the post rounding coordinates to 0.001 mm (as `WALL_MARGIN` for the end mills; a rounded
//!   height moves a flank sideways by tan θ times as much). The tool therefore leaves the top
//!   that much before a corner. At the axis's listed points the flanks then stay off the
//!   walls. Between two points of a curved branch the path is a chord within [`AXIS_TOL`] of
//!   the axis in position and in clearance, so a flank may pass a wall by up to about
//!   2·[`AXIS_TOL`] less the margin there: a bound of 0.002 mm, a fifth of the oracle's gouge
//!   tolerance. Branches between two lines are straight and exact.
//! - **The top.** The carving counts from the stock top (the start depth moves only its
//!   walls). A `heights.top` anywhere else is `unsupported`: below it the bit would be buried in material this plan cannot know to be
//!   gone (the depth limits and the cut's width count from the surface that stands), above it
//!   the walls would be narrower than drawn.
//! - **Corner branches of a nearly straight vertex.** A polyline that stands for a curve has a
//!   branch into every vertex. Leaving out the branch into a corner of turn ε, from the node of
//!   clearance r it leaves, leaves a sliver r·(1/cos(ε/2) − 1) wide at the vertex; branches
//!   whose sliver is below [`SLIVER`] are not cut. An edge from one corner to another (the
//!   centre line of a lens or a half disc) is no branch and is always cut.
//! - **Depth limits.** The tip never goes below the bit's cutting depth (the height of its
//!   cone, where the body begins, at most the flute length) nor below `heights.bottom` (the
//!   operation's maximum depth, when given). Where h(r) is more, the tool follows the axis at
//!   the limit: an info (`depth_limited`) names the limit and the deepest place, and since the
//!   bit is then narrower than the region, the strips along both walls stay uncut: an
//!   `unreachable` warning with the widest strip and the wall point beside it.
//! - **A tip flat** wider than the region (r < a, every sharp corner of a region when a > 0)
//!   cuts nothing there, or with a start depth nothing down to the outline: an `unreachable`
//!   warning with the length of axis and the first place.
//!   A region that gets no chain at all is an `unreachable` warning of its own.
//! - **Passes.** With `heights.step_down` the carving is cut in levels spread evenly down to
//!   its deepest point: pass k follows the axis at min(h, level k) wherever h is below level
//!   k − 1, so no pass repeats what the one before finished.
//! - **A flat bottom** (`flat_bottom`): `heights.bottom` is the carving's floor instead of a
//!   limit. The bit follows the axis only where it fits above the floor, and the outline's
//!   offset curves (by a + (F − S)·tan θ) with its tip on the floor, which cuts the walls down
//!   to it; end mills clear the floor in the operations before, the bit's tip carves what they
//!   left in its corners, and the floor material no tool reached is reported (`flat`).
//! - **Descent.** A move that descends steeper than the tool's ramp limit is an error naming
//!   it; the path is never flattened to fit.
//!
//! # Entering and leaving
//!
//! The oracle sweeps a rapid as the cylinder of the bit's body from its tip (oracle.md §2), and
//! that cylinder does not fit the groove the cone cut. So every chain is entered by a plunge
//! onto its first point (no depth at a corner unless there is a start depth) with the stock
//! top as the material under the tool, and a chain that ends below the stock top ends with a move straight up to it, which
//! linking feeds like a plunge: no rapid starts or ends inside a groove.

mod flat;
mod join;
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
use pathcraft_geom::GeomError;
use pathcraft_geom::MedialAxis;
use pathcraft_geom::MedialAxisError;
use pathcraft_geom::MedialNodeKind;
use pathcraft_geom::MedialOptions;
use pathcraft_geom::MedialPoint;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_geom::medial_axis_cancellable;
use pathcraft_job::Vcarve;
use pathcraft_tool::Cutter;

/// How far (mm) the path's straight moves may be from the medial axis, in position and in
/// clearance radius (`geom::MedialOptions::tolerance`).
pub const AXIS_TOL: f64 = 1e-3;
/// A corner branch is left out when the sliver it would cut at its vertex is narrower than
/// this (mm), far below the oracle's leftover tolerance (module docs).
pub const SLIVER: f64 = 1e-3;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = 10_000;
pub const MAX_POINTS: usize = 5_000_000;

/// Depths closer than this (mm) are equal.
const EPS: f64 = 1e-9;

/// How much (mm) smaller than it is the clearance is taken for a cone of flank slope `t`
/// (tan θ): the post's rounding moves the path sideways by up to 0.0007 mm and its height by
/// 0.0005 mm, which moves a flank sideways by `t` times that.
pub fn margin(t: f64) -> f64 {
    WALL_MARGIN * (1.0 + t)
}

/// The V-bit as the carving needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bit {
    /// Radius of the tip flat (mm).
    a: f64,
    /// tan θ of the half angle.
    t: f64,
    /// The deepest the tip may cut (mm): the cone's height, at most the flute length.
    reach: f64,
    /// Whether `reach` is the flute length (else the cone's height).
    by_flutes: bool,
    /// The start depth (mm below the stock top) where the walls meet the outline.
    s: f64,
}

impl Bit {
    fn of(ctx: &Context) -> Result<Bit, StrategyError> {
        let tool = &ctx.tool;
        let at = format!("{}/tool", ctx.op_pointer);
        let refuse = |what: String| Err(StrategyError::new(code::UNSUPPORTED, at.clone(), what));
        let (d, tip_d) = match tool.cutter {
            Cutter::Vbit { d, tip_d, .. } => (d, tip_d),
            Cutter::Flat { .. }
            | Cutter::Ball { .. }
            | Cutter::Bull { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::ThreadMill { .. }
            | Cutter::Drill { .. } => {
                return refuse(format!(
                    "vcarve cuts with V-bits only: tool T{} ({}) is a {} (cutter kind `{}`)",
                    tool.number,
                    tool.name,
                    tool.cutter.kind_name(),
                    tool.cutter.kind()
                ));
            }
        };
        if tool.measured_d.is_some() {
            // `Tool::validate` refuses it too: a cone's cut width comes from its angle and tip.
            return refuse(format!(
                "tool T{} ({}) has a measured diameter, which says nothing about a V-bit's \
                 angle or tip; remove `measured_d`",
                tool.number, tool.name
            ));
        }
        let cone = tool.cutter.cone_height().filter(|h| *h > 0.0);
        let (Some(cone), true) = (cone, tool.flute_length > 0.0) else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "tool T{} ({}) is no V-bit this operation can cut with: its angle, tip, \
                     diameter and flute length must give a cone of some height",
                    tool.number, tool.name
                ),
            ));
        };
        let a = tip_d / 2.0;
        // tan θ from the tool's own cone, so the depth is the inverse of `Cutter::radius_at`.
        let t = (d / 2.0 - a) / cone;
        let by_flutes = tool.flute_length < cone;
        Ok(Bit {
            a,
            t,
            reach: cone.min(tool.flute_length),
            by_flutes,
            s: 0.0,
        })
    }

    /// The depth h(r) at which the bit is as wide as a disc of clearance `r` at the start
    /// depth (module docs), with the wall margin; at most 0 where it cuts nothing.
    fn depth(&self, r: f64) -> f64 {
        self.s + (r - margin(self.t) - self.a) / self.t
    }
}

/// A point of a trail: where, the depth the walls ask for there (at most 0: not cut), the
/// clearance and a wall point at that distance.
#[derive(Debug, Clone, Copy)]
struct Want {
    p: Vec2,
    h: f64,
    r: f64,
    wall: Vec2,
}

/// The axis as trails (module docs): each a walk along edges, as points. Corner branches
/// narrower than [`SLIVER`] are left out. A node without edges is a trail of one point.
fn trails(axis: &MedialAxis, region: &Region) -> Result<Vec<Vec<MedialPoint>>, String> {
    let n = axis.nodes.len();
    let node = |i: u32| axis.nodes.get(i as usize);
    // An edge has its two nodes and at least two points (`geom::MedialEdge`); anything else is
    // no axis to cut along, and is never left out silently.
    if let Some(k) = axis
        .edges
        .iter()
        .position(|e| e.points.len() < 2 || node(e.a).is_none() || node(e.b).is_none())
    {
        return Err(format!(
            "edge {k} of its medial axis is malformed (fewer than two points, or a node that \
             does not exist)"
        ));
    }
    // The edges that are cut.
    let kept: Vec<bool> = axis
        .edges
        .iter()
        .map(|e| {
            let (Some(a), Some(b)) = (node(e.a), node(e.b)) else {
                return false;
            };
            let is_corner =
                |nd: &pathcraft_geom::MedialNode| matches!(nd.kind, MedialNodeKind::Corner { .. });
            // The sliver is measured from the node where the branch leaves the rest of the
            // axis. An edge between two corners (a lens, a half disc) is the region's whole
            // centre line, not a branch: it is always cut.
            if is_corner(a) && is_corner(b) {
                return true;
            }
            let sliver = |corner: &pathcraft_geom::MedialNode,
                          other: &pathcraft_geom::MedialNode| {
                match corner.kind {
                    MedialNodeKind::Corner { turn } => {
                        let c = m::cos(turn / 2.0);
                        // A turn of π or more has no sliver to measure: keep the branch.
                        (c > 0.0).then(|| other.r * (1.0 / c - 1.0))
                    }
                    MedialNodeKind::ArcCentre | MedialNodeKind::Inner => None,
                }
            };
            let narrow = |s: Option<f64>| s.is_some_and(|s| s < SLIVER);
            !narrow(sliver(a, b)) && !narrow(sliver(b, a))
        })
        .collect();
    // Each node's edges in index order; a loop edge is listed at both of its ends.
    let mut at_node: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, e) in axis.edges.iter().enumerate() {
        if kept.get(k) != Some(&true) {
            continue;
        }
        for end in [e.a, e.b] {
            if let Some(list) = at_node.get_mut(end as usize) {
                list.push(k);
            }
        }
    }
    let mut used = vec![false; axis.edges.len()];
    let unused_at = |i: usize, used: &[bool]| -> usize {
        at_node.get(i).map_or(0, |l| {
            // A loop edge is listed twice and counts twice, as a node's degree does.
            l.iter().filter(|&&k| used.get(k) == Some(&false)).count()
        })
    };
    let is_corner = |i: usize| {
        matches!(
            axis.nodes.get(i).map(|n| n.kind),
            Some(MedialNodeKind::Corner { .. })
        )
    };
    let mut out: Vec<Vec<MedialPoint>> = Vec::new();
    // Three passes over the nodes: the corners with an odd number of unused edges, then every
    // such node, then any node with edges left (closed walks). A walk from an odd node ends in
    // another odd node and makes both even, and changes no other node's parity, so no node
    // turns odd behind a pass: one pass over the nodes each is enough.
    for pass in 0..3 {
        for start in 0..n {
            loop {
                let left = unused_at(start, &used);
                let starts = match pass {
                    0 => left % 2 == 1 && is_corner(start),
                    1 => left % 2 == 1,
                    _ => left > 0,
                };
                if !starts {
                    break;
                }
                let mut trail: Vec<MedialPoint> = Vec::new();
                let mut here = start;
                while let Some(&k) = at_node
                    .get(here)
                    .and_then(|l| l.iter().find(|&&k| used.get(k) == Some(&false)))
                {
                    if let Some(u) = used.get_mut(k) {
                        *u = true;
                    }
                    let Some(e) = axis.edges.get(k) else { break };
                    let forward = e.a as usize == here;
                    let pts: Box<dyn Iterator<Item = &MedialPoint>> = if forward {
                        Box::new(e.points.iter())
                    } else {
                        Box::new(e.points.iter().rev())
                    };
                    for (i, q) in pts.enumerate() {
                        // The edge starts on the point the trail stands on.
                        if i == 0 && !trail.is_empty() {
                            continue;
                        }
                        // Walking an edge backwards swaps its sides.
                        trail.push(if forward {
                            *q
                        } else {
                            MedialPoint {
                                left: q.right,
                                right: q.left,
                                ..*q
                            }
                        });
                    }
                    here = if forward { e.b } else { e.a } as usize;
                }
                if trail.len() >= 2 {
                    out.push(trail);
                }
            }
        }
    }
    // Nodes without an edge that is cut, other than the corners whose branch was left out: a
    // disc's centre, or the centre of a polygon that stands for one. A single plunge, with a
    // wall point at its clearance: the foot of a branch that was left out, or for an axis
    // without edges (a disc) the vertex of the outline at that distance.
    for (i, nd) in axis.nodes.iter().enumerate() {
        let bare = at_node.get(i).is_none_or(Vec::is_empty);
        if !bare || is_corner(i) {
            continue;
        }
        let foot = axis.edges.iter().find_map(|e| {
            if e.a as usize == i {
                e.points.first().map(|q| q.left)
            } else if e.b as usize == i {
                e.points.last().map(|q| q.left)
            } else {
                None
            }
        });
        let on_outline = || {
            std::iter::once(region.outer())
                .chain(region.holes())
                .flat_map(|c| c.vertices())
                .map(|v| v.p)
                .min_by(|a, b| {
                    ((*a - nd.p).length() - nd.r)
                        .abs()
                        .total_cmp(&((*b - nd.p).length() - nd.r).abs())
                })
        };
        let wall = foot.or_else(on_outline).unwrap_or(nd.p);
        out.push(vec![MedialPoint {
            p: nd.p,
            r: nd.r,
            left: wall,
            right: wall,
        }]);
    }
    Ok(out)
}

/// The pieces of `trail` a pass cuts: where the wanted depth is more than `hi` (what the passes
/// before cut), at the depth min(wanted, `lo`). Each piece is a list of (point, depth) with at
/// least two different points; a trail of one point gives that point when it is deeper than
/// `hi`.
fn pass(trail: &[Want], hi: f64, lo: f64) -> Vec<Vec<(Vec2, f64)>> {
    let mut out: Vec<Vec<(Vec2, f64)>> = Vec::new();
    if let [only] = trail {
        if only.h > hi + EPS {
            out.push(vec![(only.p, only.h.min(lo))]);
        }
        return out;
    }
    let mut cur: Vec<(Vec2, f64)> = Vec::new();
    let flush = |cur: &mut Vec<(Vec2, f64)>, out: &mut Vec<Vec<(Vec2, f64)>>| {
        let moved = cur
            .first()
            .is_some_and(|f| cur.iter().any(|q| q.0 != f.0 || q.1 != f.1));
        if moved {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for w in trail.windows(2) {
        let (Some(&u), Some(&v)) = (w.first(), w.get(1)) else {
            continue;
        };
        // Where the wanted depth crosses `hi` and `lo` inside the move.
        let mut cuts = [0.0, 1.0, 1.0, 1.0];
        let mut n = 1;
        for level in [hi, lo] {
            let (du, dv) = (u.h - level, v.h - level);
            if (du < 0.0) != (dv < 0.0) && du != dv {
                let s = du / (du - dv);
                if s > 0.0
                    && s < 1.0
                    && let Some(c) = cuts.get_mut(n)
                {
                    *c = s;
                    n += 1;
                }
            }
        }
        let stops = cuts.get_mut(..=n).unwrap_or(&mut []);
        stops.sort_by(f64::total_cmp);
        let at = |s: f64| (u.p + (v.p - u.p) * s, u.h + (v.h - u.h) * s);
        for pair in stops.windows(2) {
            let (Some(&s0), Some(&s1)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            if s1 <= s0 {
                continue;
            }
            let (_, mid) = at(0.5 * (s0 + s1));
            if mid > hi + EPS {
                for s in [s0, s1] {
                    // The ends of the move are its own points, exactly.
                    let (p, h) = if s == 0.0 {
                        (u.p, u.h)
                    } else if s == 1.0 {
                        (v.p, v.h)
                    } else {
                        at(s)
                    };
                    let q = (p, h.clamp(hi, lo));
                    if cur.last() != Some(&q) {
                        cur.push(q);
                    }
                }
            } else {
                flush(&mut cur, &mut out);
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// What a region's trails leave uncut, for its diagnostics.
#[derive(Debug, Clone, Copy, Default)]
struct Left {
    /// Length of axis (mm) where the wanted depth is beyond the limit, the deepest wanted depth
    /// and its place (axis point, clearance, wall point).
    limited: f64,
    deepest: Option<Want>,
    /// Length of axis (mm) where the tip flat does not fit, and the first such place.
    flat: f64,
    flat_at: Option<Vec2>,
}

impl Left {
    /// Measures `trail` against the depth `limit` and the tip radius `a`.
    fn add(&mut self, trail: &[Want], limit: f64, a: f64) {
        // The length of the move u→v on which `f` (linear along it) is above `level`.
        let above = |fu: f64, fv: f64, level: f64, len: f64| -> f64 {
            let (du, dv) = (fu - level, fv - level);
            if du <= 0.0 && dv <= 0.0 {
                0.0
            } else if du >= 0.0 && dv >= 0.0 {
                len
            } else {
                len * du.max(dv) / (du.max(dv) - du.min(dv))
            }
        };
        for q in trail {
            if q.h > limit + EPS && self.deepest.is_none_or(|d| q.h > d.h) {
                self.deepest = Some(*q);
            }
        }
        if let [only] = trail
            && only.r < a
        {
            self.flat_at = self.flat_at.or(Some(only.p));
        }
        for w in trail.windows(2) {
            let (Some(u), Some(v)) = (w.first(), w.get(1)) else {
                continue;
            };
            let len = (v.p - u.p).length();
            self.limited += above(u.h, v.h, limit + EPS, len);
            // Below the tip radius: −r above −a.
            let short = above(-u.r, -v.r, -a, len);
            if short > 0.0 {
                self.flat += short;
                self.flat_at = self.flat_at.or(Some(if u.r < v.r { u.p } else { v.p }));
            }
        }
    }
}

impl Strategy for Vcarve {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        // An inlay's plug (D79) carves regions, a bit and depths it takes from its pocket: the
        // engine resolves the link into a plain carving before planning. One that reaches the
        // strategy unresolved is refused, never carved from its own (unset) values.
        if self.inlay.is_some() {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op}/kind/vcarve/inlay"),
                "an inlay's plug is planned through its link to the pocket (job.run); the \
                 strategy alone cannot resolve it",
            ));
        }
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let bit = Bit::of(ctx)?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let h = ctx.heights;
        for (name, v) in [
            ("allowance_xy", h.allowance_xy),
            ("allowance_z", h.allowance_z),
        ] {
            if v.is_some_and(|v| v != 0.0) {
                return err(
                    code::UNSUPPORTED,
                    &format!("/heights/{name}"),
                    "V-carving cuts the drawn outline with the bit's flanks; leaving an \
                     allowance is not implemented"
                        .to_owned(),
                );
            }
        }
        // The drawing is carved into the stock top: the depth limits, the width the bit cuts
        // at the surface and the body's clearance all count from the surface that stands.
        // What an earlier operation removed is not known here, so a top below the stock top
        // would bury the bit in material this plan takes for gone, and one above it would
        // carve narrower than drawn: both are refused, never cut.
        let stock_top = ctx.stock.max.z;
        let top = h.top.unwrap_or(stock_top);
        if !top.is_finite() || !stock_top.is_finite() {
            return err(
                code::INVALID_VALUE,
                "/heights/top",
                "must be finite".to_owned(),
            );
        }
        if (top - stock_top).abs() > EPS {
            return err(
                code::UNSUPPORTED,
                "/heights/top",
                format!(
                    "V-carving carves into the stock top ({stock_top}): a top of {top} is not \
                     implemented (carving a surface that an earlier operation lowered needs the \
                     material it left); remove `heights.top`"
                ),
            );
        }
        // The operation's maximum depth, when it gives one.
        let own = match h.bottom {
            Some(b) if !(b.is_finite() && b < top - EPS) => {
                return err(
                    code::INVALID_VALUE,
                    "/heights/bottom",
                    format!("{b} is not below the top {top}"),
                );
            }
            Some(b) => Some(top - b),
            None => None,
        };
        // Flat-bottom mode (`flat`): the bottom is the floor, which the bit must reach.
        let floor = match (self.flat_bottom, own) {
            (false, _) => None,
            (true, None) => {
                return err(
                    code::INVALID_VALUE,
                    "/heights/bottom",
                    "required with `flat_bottom`: the height of the carving's flat floor"
                        .to_owned(),
                );
            }
            (true, Some(f)) if f > bit.reach + EPS => {
                return err(
                    code::INVALID_VALUE,
                    "/heights/bottom",
                    format!(
                        "the flat floor lies {f:.3} mm below the top, deeper than tool T{} ({}) \
                         cuts ({:.3} mm, {}): its flank cannot cut the walls down to the floor; \
                         raise `heights.bottom` or take a larger bit",
                        ctx.tool.number,
                        ctx.tool.name,
                        bit.reach,
                        if bit.by_flutes {
                            "its flute length"
                        } else {
                            "the height of its cone"
                        }
                    ),
                );
            }
            (true, Some(f)) => Some(f),
        };
        if floor.is_some() && ctx.material.is_none() {
            return err(
                code::UNSUPPORTED,
                "/kind/vcarve/flat_bottom",
                "a flat-bottom carving reads the setup's in-process material (what the earlier \
                 operations left on its floor), which this planning does not have"
                    .to_owned(),
            );
        }
        let by_bottom = own.is_some_and(|o| o < bit.reach);
        let limit = own.map_or(bit.reach, |o| o.min(bit.reach));
        // The start depth moves the walls only: the floor and the limits stay where they are,
        // measured from the stock top, and the outline must lie above them.
        let start = self.start_depth;
        let at_start = "/kind/vcarve/start_depth";
        if !(start.is_finite() && start >= 0.0) {
            return err(
                code::INVALID_VALUE,
                at_start,
                format!("must not be negative, is {start}"),
            );
        }
        if start >= limit - EPS {
            let what = if floor.is_some() {
                "the flat floor (`heights.bottom`)".to_owned()
            } else if by_bottom {
                "the operation's maximum depth (`heights.bottom`)".to_owned()
            } else {
                format!(
                    "the cutting depth of tool T{} ({}, {})",
                    ctx.tool.number,
                    ctx.tool.name,
                    if bit.by_flutes {
                        "its flute length"
                    } else {
                        "the height of its cone"
                    }
                )
            };
            return err(
                code::INVALID_VALUE,
                at_start,
                format!(
                    "the walls would meet the outline {start} mm below the stock top, at or below \
                     {what}, {limit:.3} mm below it: nothing is left to carve; make \
                     `start_depth` smaller or the limit deeper"
                ),
            );
        }
        let bit = Bit { s: start, ..bit };
        if let Some(s) = h.step_down
            && !(s.is_finite() && s > 0.0)
        {
            return err(
                code::INVALID_VALUE,
                "/heights/step_down",
                format!("must be above 0 mm, is {s}"),
            );
        }

        // Every region's trails with the depth its walls ask for.
        let regions = planar::selected_regions(ctx, &ctx.select)?;
        let opts = MedialOptions {
            tolerance: AXIS_TOL,
            ..MedialOptions::default()
        };
        let mut diagnostics = Vec::new();
        let mut budget = MAX_POINTS;
        let mut wanted: Vec<Vec<Vec<Want>>> = Vec::with_capacity(regions.len());
        let mut deepest: f64 = 0.0;
        // With a floor: each region's paths in the floor's corners (`flat::cleanup`).
        let mut corners: Vec<Vec<flat::Loop>> = Vec::with_capacity(regions.len());
        let mut clean_budget = MAX_POINTS;
        for (ri, region) in regions.iter().enumerate() {
            ctx.checkpoint()?;
            let medial = medial_axis_cancellable(region, &opts, &ctx.cancel).map_err(|e| {
                let at = format!("{op}/geometry");
                match e {
                    MedialAxisError::Cancelled => crate::cancelled(op),
                    MedialAxisError::Geom(GeomError::TooComplex { .. }) => {
                        StrategyError::new(code::TOO_LARGE, at, format!("region {ri}: {e}"))
                    }
                    MedialAxisError::Geom(_)
                    | MedialAxisError::OutOfRange
                    | MedialAxisError::Unresolved { .. } => {
                        StrategyError::new(code::INVALID_VALUE, at, format!("region {ri}: {e}"))
                    }
                }
            })?;
            let mut left = Left::default();
            let mut of_region = Vec::new();
            let found = trails(&medial, region).map_err(|what| {
                StrategyError::new(
                    code::INVALID_VALUE,
                    format!("{op}/geometry"),
                    format!("region {ri}: {what}"),
                )
            })?;
            for trail in found {
                budget = budget.checked_sub(trail.len()).ok_or_else(|| {
                    StrategyError::new(
                        code::TOO_LARGE,
                        format!("{op}/geometry"),
                        format!("the centre lines have more than {MAX_POINTS} points"),
                    )
                })?;
                let trail: Vec<Want> = trail
                    .iter()
                    .map(|q| Want {
                        p: q.p,
                        h: bit.depth(q.r),
                        r: q.r,
                        wall: q.left,
                    })
                    .collect();
                if trail.iter().any(|q| !(q.h.is_finite() && q.p.is_finite())) {
                    return err(
                        code::INVALID_VALUE,
                        "/geometry",
                        format!("region {ri}: its centre line has a point that is not finite"),
                    );
                }
                // A floor is no limit to report: the walls are cut down to it.
                let stops = if floor.is_some() {
                    f64::INFINITY
                } else {
                    limit
                };
                left.add(&trail, stops, bit.a);
                deepest = trail.iter().fold(deepest, |d, q| d.max(q.h));
                of_region.push(trail);
            }
            report(&mut diagnostics, ctx, ri, &left, &bit, limit, by_bottom);
            wanted.push(of_region);
            if let Some(f) = floor {
                let kept = flat::floor_material(
                    ctx,
                    axis,
                    region,
                    ri,
                    top - f,
                    (f - bit.s) * bit.t,
                    &bit,
                )?;
                let at = flat::Floor {
                    depth: f,
                    top,
                    step: h.step_down.unwrap_or(f),
                };
                let (rings, carved) =
                    flat::cleanup(ctx, region, ri, &bit, at, &kept, &mut clean_budget)?;
                diagnostics.extend(flat::floor_left(ctx, ri, top - f, &kept, &carved)?);
                corners.push(rings);
            }
        }
        let depth = deepest.min(limit);
        if depth <= EPS {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no region among the selection is wide enough for the bit to carve".to_owned(),
            );
        }
        if top - depth < ctx.stock.min.z - EPS {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!(
                    "the carving would reach {:.3}, below the stock bottom {}: the regions are \
                     wider than the stock is thick for this bit; set `heights.bottom` to limit \
                     the depth",
                    top - depth,
                    ctx.stock.min.z
                ),
            );
        }

        // The levels of the passes: one at the limit, or evenly spread down to the deepest cut.
        // With a floor, at most half a step apart: each level's offset curve lies its depth
        // step · tan θ further in than the one before, where the cone before left the material
        // that much higher again, so the tip cuts twice the levels' spacing (`flat` module
        // docs) and a pass stays within `step_down`.
        let spacing = |step: f64| if floor.is_some() { step / 2.0 } else { step };
        let levels: Vec<f64> = match h.step_down {
            None => vec![limit],
            Some(step) => {
                let n = (depth / spacing(step) - EPS).ceil().max(1.0);
                if !(n.is_finite() && n <= MAX_LEVELS as f64) {
                    return err(
                        code::TOO_LARGE,
                        "/heights/step_down",
                        format!("more than {MAX_LEVELS} passes"),
                    );
                }
                let n = n as usize;
                (1..=n)
                    .map(|k| {
                        if k == n {
                            limit
                        } else {
                            depth * (k as f64 / n as f64)
                        }
                    })
                    .collect()
            }
        };

        let material_top = top;
        let ramp_limit = ctx.tool.ramp_limit();
        let mut chains = Vec::new();
        let mut budget = MAX_POINTS;
        let too_many = |what: &str| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/heights/step_down"),
                format!("the {what} have more than {MAX_POINTS} points"),
            )
        };
        // A cutting path as a chain, left by a feed move out of the groove (module docs).
        let chain = |mut points: Vec<Vec3>, mut bends: Vec<crate::Bend>, ri: usize| {
            crate::feed_out(&mut points, &mut bends, material_top);
            Chain {
                points,
                bends,
                material_top,
                enters_material: true,
                dwell: None,
                group: ri,
                entry_room: 0.0,
                waste: None,
                lead_room: [0.0, 0.0],
                line_room: [0.0, 0.0],
                feed_scale: Vec::new(),
                power: Vec::new(),
            }
        };
        for (ri, of_region) in wanted.iter().enumerate() {
            ctx.checkpoint()?;
            let before = chains.len();
            // A region the bit fits whole above the floor is carved as without the mode (`flat`
            // module docs): its centre line reaches the floor nowhere, no offset curve has room.
            let floor = floor.filter(|&f| {
                of_region
                    .iter()
                    .flatten()
                    .any(|w| w.h > f + flat::slack(bit.t) + EPS)
            });
            // Without a floor, the centre line's pieces of every level are joined through the
            // grooves already cut (`join`); a trail of one point stays a plunge of its own.
            if floor.is_none() {
                let lines: Vec<Vec<Want>> =
                    of_region.iter().filter(|t| t.len() >= 2).cloned().collect();
                let may_descend = |a: Vec3, b: Vec3| too_steep(&[a, b], ramp_limit).is_none();
                for points in join::chains(&lines, &levels, top, &may_descend) {
                    budget = budget
                        .checked_sub(points.len())
                        .ok_or_else(|| too_many("passes"))?;
                    check_descent(ctx, &points, ramp_limit)?;
                    chains.push(chain(points, Vec::new(), ri));
                }
            }
            let mut hi = 0.0;
            for &lo in &levels {
                // The level's pieces of the centre line, cut alone unless spliced into the
                // level's offset curves below.
                let mut strokes: Vec<Vec<Vec3>> = Vec::new();
                for trail in of_region {
                    // With a floor, a level cuts only where the bit fits at that level or
                    // above; the rest of the level is its offset curves (`flat`).
                    let parts = match floor {
                        Some(_) => flat::shallow(trail, lo, flat::slack(bit.t)),
                        None if trail.len() >= 2 => Vec::new(),
                        None => vec![trail.clone()],
                    };
                    for piece in parts.iter().flat_map(|part| pass(part, hi, lo)) {
                        budget = budget
                            .checked_sub(piece.len())
                            .ok_or_else(|| too_many("passes"))?;
                        let points: Vec<Vec3> = piece
                            .iter()
                            .map(|&(p, d)| Vec3::new(p.x, p.y, top - d))
                            .collect();
                        check_descent(ctx, &points, ramp_limit)?;
                        strokes.push(points);
                    }
                }
                if let (Some(_), Some(region)) = (floor, regions.get(ri)) {
                    let (loops, inner) = flat::contours(region, &bit, lo, top, &mut budget)
                        .map_err(|e| {
                            if budget == 0 {
                                too_many("offset curves")
                            } else {
                                StrategyError::new(
                                    code::INVALID_VALUE,
                                    format!("{op}/geometry"),
                                    format!("region {ri}: the walls' offset curves: {e}"),
                                )
                            }
                        })?;
                    // A corner branch ends on its loop's vertex: the loop cuts it on the way
                    // (`flat::splice`), without a retract of its own.
                    let (loops, alone) = flat::splice(loops, strokes, top - lo, &mut budget, |p| {
                        too_steep(p, ramp_limit).is_none()
                    })
                    .ok_or_else(|| too_many("passes"))?;
                    strokes = Vec::new();
                    for points in alone {
                        chains.push(chain(points, Vec::new(), ri));
                    }
                    for l in loops {
                        chains.push(chain(l.points, l.bends, ri));
                    }
                    // What the centre line and the offset curves leave between them, at the
                    // floor, is said with its place (never expected: [`flat::FIT`]).
                    if levels.last() == Some(&lo) {
                        let missed = flat::uncut(of_region, lo, flat::slack(bit.t), &inner);
                        if let Some(p) = missed.first() {
                            diagnostics.push(Diagnostic {
                                severity: Severity::Warning,
                                code: code::UNREACHABLE,
                                pointer: format!("{op}/geometry"),
                                message: format!(
                                    "region {ri}: {} of its centre line near ({:.3}, {:.3}) \
                                     carved neither along it nor along an offset curve of \
                                     the floor: left uncut",
                                    match missed.len() {
                                        1 => "a point".to_owned(),
                                        n => format!("{n} points, the first"),
                                    },
                                    p.x,
                                    p.y
                                ),
                                at: None,
                            });
                        }
                    }
                }
                for points in strokes {
                    chains.push(chain(points, Vec::new(), ri));
                }
                hi = lo;
            }
            // Last, with the walls cut down to the floor: the floor's corners.
            if let Some(rings) = corners.get_mut(ri) {
                for l in std::mem::take(rings) {
                    budget = budget
                        .checked_sub(l.points.len())
                        .ok_or_else(|| too_many("rings in the floor's corners"))?;
                    chains.push(chain(l.points, l.bends, ri));
                }
            }
            // A region without a chain is said so, whatever the reason.
            if chains.len() == before
                && let Some(region) = regions.get(ri)
            {
                let b = region.bbox();
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: code::UNREACHABLE,
                    pointer: format!("{op}/geometry"),
                    message: format!(
                        "region {ri} ({} to {}) is not carved at all: the bit fits nowhere in \
                         it",
                        b.min, b.max
                    ),
                    at: None,
                });
            }
        }
        if chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no region among the selection is wide enough for the bit to carve".to_owned(),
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

/// An error when a move of `points` descends steeper than the tool may ramp (`limit`, degrees
/// from the plane normal to the tool axis; 90: it can plunge).
fn check_descent(ctx: &Context, points: &[Vec3], limit: f64) -> Result<(), StrategyError> {
    match too_steep(points, limit) {
        None => Ok(()),
        Some((angle, at)) => Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/tool", ctx.op_pointer),
            format!(
                "the centre line descends at {angle:.1}° near {at}, steeper than tool T{} ({}) \
                 may ramp ({limit}°): V-carving needs a bit that cuts at its centre",
                ctx.tool.number, ctx.tool.name
            ),
        )),
    }
}

/// The first move of `points` that descends steeper than `limit` (as [`check_descent`]): its
/// angle and where it starts.
fn too_steep(points: &[Vec3], limit: f64) -> Option<(f64, Vec2)> {
    if limit >= 90.0 {
        return None;
    }
    for w in points.windows(2) {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
            continue;
        };
        let drop = a.z - b.z;
        if drop <= EPS {
            continue;
        }
        let angle = m::atan2(drop, (b.xy() - a.xy()).length()).to_degrees();
        if angle > limit + 1e-9 {
            return Some((angle, a.xy()));
        }
    }
    None
}

/// Region `ri`'s diagnostics for what its trails leave (module docs).
fn report(
    out: &mut Vec<Diagnostic>,
    ctx: &Context,
    ri: usize,
    left: &Left,
    bit: &Bit,
    limit: f64,
    by_bottom: bool,
) {
    let pointer = format!("{}/geometry", ctx.op_pointer);
    if let Some(d) = left.deepest {
        let which = if by_bottom {
            "the operation's maximum depth (`heights.bottom`)".to_owned()
        } else if bit.by_flutes {
            format!("the flute length of tool T{}", ctx.tool.number)
        } else {
            format!(
                "the cutting depth of tool T{} (the height of its cone)",
                ctx.tool.number
            )
        };
        out.push(Diagnostic {
            severity: Severity::Info,
            code: code::DEPTH_LIMITED,
            pointer: pointer.clone(),
            message: format!(
                "region {ri}: carving to its walls would take the bit {:.3} mm deep at {}, \
                 where the region is {:.3} mm wide; the depth is limited to {limit:.3} mm by \
                 {which}, {}",
                d.h,
                d.p,
                2.0 * d.r,
                if left.limited > EPS {
                    format!("along {:.3} mm of the centre lines", left.limited)
                } else {
                    "at the plunge in its centre".to_owned()
                }
            ),
            at: None,
        });
        // At the limit the bit is this much narrower than the region, on each side.
        let strip = (d.h - limit) * bit.t;
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: pointer.clone(),
            message: format!(
                "region {ri}: at the limited depth the bit does not reach the walls: a strip \
                 up to {strip:.3} mm wide is left uncut along them{}, the widest at the wall \
                 near {} (the tool passes at {})",
                if left.limited > EPS {
                    ""
                } else {
                    ", all around the plunge"
                },
                d.wall,
                d.p
            ),
            at: None,
        });
    }
    if let Some(p) = left.flat_at {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer,
            message: if left.flat > EPS && bit.s > 0.0 {
                // With a start depth the bit still cuts there, above the start depth.
                format!(
                    "region {ri}: narrower than the bit's tip flat ({} mm) along {:.3} mm of \
                     its centre lines, first near {p}; the walls do not reach the outline at the \
                     start depth there (a tip flat leaves every sharp corner so)",
                    2.0 * bit.a,
                    left.flat
                )
            } else if left.flat > EPS {
                format!(
                    "region {ri}: narrower than the bit's tip flat ({} mm) along {:.3} mm of \
                     its centre lines, first near {p}; it is not carved there (a tip flat \
                     leaves every sharp corner so)",
                    2.0 * bit.a,
                    left.flat
                )
            } else {
                // A single plunge (a disc, or a polygon that stands for one) has no length.
                format!(
                    "region {ri}: narrower than the bit's tip flat ({} mm) at the plunge in \
                     its centre, {p}; {}",
                    2.0 * bit.a,
                    if bit.s > 0.0 {
                        "the walls do not reach the outline at the start depth there"
                    } else {
                        "it is not carved there"
                    }
                )
            },
            at: None,
        });
    }
}
