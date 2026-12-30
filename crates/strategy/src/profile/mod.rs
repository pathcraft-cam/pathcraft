//! Profile: cut along the outline of 2D regions, outside or inside them, or on curves.
//!
//! Source: no published algorithm beyond the offset (`geom::offset`, Liu et al. 2007): the tool
//! centre runs on the regions offset by the tool radius plus `allowance_xy`, outwards for
//! `outside` and inwards for `inside`; with `on` it follows the curves themselves. Climb milling
//! with a clockwise spindle keeps the material that remains on the right of the travel
//! (machining handbooks, e.g. Oberg et al., "Machinery's Handbook", milling: climb versus
//! conventional). Levels are spread evenly from the top to the bottom, as in facing; tabs are
//! uncut spans of the lowest levels, spaced evenly along each loop and kept on the stretches
//! where the loop runs along a wall (`tabs`); a triangular tab's flanks are climbed and
//! descended at feed instead (D149).
//!
//! The loops keep their arcs (`track`): tab positions, a loop's start and the rooms for leads
//! are measured on the loop linearised within `LINEARIZE_TOL` (chords where the remaining
//! material is outside an arc, tangent polygons where it is inside), which is the loop the
//! reference rebuilds (D47); the cut follows the exact loop, arcs as arcs, and the linearised
//! one only from a tab's end or the loop's start to the nearest point on an arc's circle. A
//! loop's levels form one group (depth first), so linking orders the loops. Linking enters each
//! level at the loop's start (plunge, or a ramp along the loop; a helix has no room on the
//! wall).

mod isolation;
#[cfg(test)]
mod isolation_tests;
mod land;
#[cfg(test)]
mod tab_tests;
mod tabs;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod triangle_tests;
mod walls;
#[cfg(test)]
mod walls_tests;

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::Strategy;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::facing::DEFAULT_STEP_DOWN;
use crate::fixed_axis;
use crate::flat_end_mill;
use crate::planar;
use crate::rest;
use crate::track::Traced;
use crate::track::Track;
use pathcraft_geom::Aabb2;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_job::CutDirection;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
use pathcraft_job::TabShape;
use pathcraft_job::Tabs;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub use crate::track::LINEARIZE_TOL;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = 10_000;
pub const MAX_POINTS: usize = 2_000_000;

/// Heights closer than this are equal.
const EPS: f64 = 1e-9;

/// Levels from just below `top` down to `bottom`, at most `step` apart, the last on `bottom`,
/// plus `extra` (a tab top) when it lies strictly between.
pub(crate) fn levels(top: f64, bottom: f64, step: f64, extra: Option<f64>) -> Option<Vec<f64>> {
    let n = ((top - bottom) / step - EPS).ceil().max(1.0);
    if !(n.is_finite() && n <= MAX_LEVELS as f64) {
        return None;
    }
    let n = n as usize;
    let mut out: Vec<f64> = (1..=n)
        .map(|k| {
            if k == n {
                bottom
            } else {
                top - (top - bottom) * (k as f64 / n as f64)
            }
        })
        .collect();
    if let Some(z) = extra
        && z < top - EPS
        && z > bottom + EPS
        && !out.iter().any(|l| (l - z).abs() <= EPS)
    {
        out.push(z);
        out.sort_by(|a, b| b.total_cmp(a));
    }
    Some(out)
}

/// Largest radius (mm, up to 10 times the reach of any sane lead) of an arc on the `side` of
/// the direction `dir` at `p`, tangent there, whose whole disc stays where `allowed` holds and
/// clear of `edges`: the room for a lead arc. Found by bisection (deterministic).
pub(crate) fn lead_room(
    p: Vec2,
    dir: Vec2,
    side: Side,
    edges: &[(Vec2, Vec2)],
    allowed: &dyn Fn(Vec2) -> bool,
) -> f64 {
    let len = dir.length();
    if len <= EPS {
        return 0.0;
    }
    let left = dir.perp() * (1.0 / len);
    let n = if side == Side::Left { left } else { -left };
    let free = |rho: f64| {
        let c = p + n * rho;
        let clear = edges.iter().all(|&(a, b)| {
            let d = b - a;
            let dd = d.dot(d);
            let t = if dd > 0.0 {
                ((c - a).dot(d) / dd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (c - (a + d * t)).length() >= rho - 1e-6
        });
        clear && allowed(c)
    };
    let (mut lo, mut hi) = (0.0, LEAD_ROOM_MAX);
    if free(hi) {
        return hi;
    }
    for _ in 0..50 {
        let mid = 0.5 * (lo + hi);
        if free(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The room for an arc lead and for a line lead at both ends of a chain (`Chain::lead_room`,
/// `Chain::line_room`).
pub(crate) type Rooms = ([f64; 2], [f64; 2]);

/// Lead rooms are not measured beyond this (mm).
const LEAD_ROOM_MAX: f64 = 50.0;
/// Sampling step (mm) along a line lead's ray.
const LINE_STEP: f64 = 0.05;

/// Whether the segment `a b` crosses `c d` beyond `a`, inside `c d` (touching an end of `c d`,
/// a path vertex, is left to the side test).
fn meets_beyond_start(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let r = b - a;
    let s = d - c;
    let den = r.cross(s);
    if den.abs() <= EPS * r.length() * s.length() {
        return false; // parallel: running along a path is not leaving the waste side
    }
    let t = (c - a).cross(s) / den;
    let u = (c - a).cross(r) / den;
    t > 1e-9 && t <= 1.0 && u > 1e-9 && u < 1.0 - 1e-9
}

/// Longest straight lead (mm, up to `LEAD_ROOM_MAX`) from `p` in the direction `away`: the ray
/// may cross none of the tool paths `edges` beyond `p`, and every sample along it (every
/// `LINE_STEP`) lies where `allowed` holds or on a path. The room for a line lead.
pub(crate) fn line_room(
    p: Vec2,
    away: Vec2,
    edges: &[(Vec2, Vec2)],
    allowed: &dyn Fn(Vec2) -> bool,
) -> f64 {
    let len = away.length();
    if len <= EPS {
        return 0.0;
    }
    let u = away * (1.0 / len);
    let near_path = |c: Vec2| {
        edges.iter().any(|&(a, b)| {
            let d = b - a;
            let dd = d.dot(d);
            let t = if dd > 0.0 {
                ((c - a).dot(d) / dd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (c - (a + d * t)).length() <= 1e-6
        })
    };
    let steps = (LEAD_ROOM_MAX / LINE_STEP) as usize;
    let mut good = 0.0;
    for k in 1..=steps {
        let t = LINE_STEP * k as f64;
        let c = p + u * t;
        let crossed = edges.iter().any(|&(a, b)| meets_beyond_start(p, c, a, b));
        if crossed || !(allowed(c) || near_path(c)) {
            break;
        }
        good = t;
    }
    good
}

/// Room for an arc and for a line lead at both ends of track `t`, measured along the direction
/// of travel there (an arc's tangent), on the `waste` side; `edges` are the operation's
/// linearised tool paths (none: the operation asks for no leads) and `allowed` says where the
/// tool centre may be.
pub(crate) fn track_rooms(
    t: &Track,
    waste: Option<Side>,
    edges: &[(Vec2, Vec2)],
    allowed: &dyn Fn(Vec2) -> bool,
) -> Rooms {
    let (Some(side), Some(a), Some(z)) = (waste, t.first(), t.last()) else {
        return ([0.0, 0.0], [0.0, 0.0]);
    };
    if edges.is_empty() || t.pts.len() < 2 {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let (din, dout) = (t.start_direction(), t.end_direction());
    (
        // The lead-out leaves along the last move: measured looking back.
        [
            lead_room(a, din, side, edges, allowed),
            lead_room(z, dout, side, edges, allowed),
        ],
        [
            line_room(a, -din, edges, allowed),
            line_room(z, dout, edges, allowed),
        ],
    )
}

/// The tool-centre curve `p` in the direction of travel (reversed when asked), starting in the
/// middle of its longest linearised edge when closed. `avoid`: the side of travel where the
/// material that remains lies; arcs bending towards it are linearised outwards.
pub(crate) fn traced(
    p: &Polyline,
    reverse: bool,
    avoid: Option<Side>,
    budget: &mut usize,
) -> Result<Traced, String> {
    let pl = if reverse { p.reversed() } else { p.clone() };
    Traced::new(&pl, avoid, true, budget)
}

/// The area the centre of the tool of diameter `d` bounds on region `ri`: the region grown
/// (`outside`) or shrunk by the tool radius, `allowance_xy` and the wall margin. Its boundaries
/// are the paths of an inside profile; it is empty when the region is too narrow for the tool
/// inside it. An outside profile's are those of [`outside_area`].
pub(crate) fn centre_area(
    ctx: &Context,
    r: &Region,
    ri: usize,
    outside: bool,
    d: f64,
) -> Result<Vec<Region>, StrategyError> {
    let off = d / 2.0 + ctx.heights.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN;
    r.offset(if outside { off } else { -off }, OffsetLimits::default())
        .map_err(|e| {
            StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/geometry", ctx.op_pointer),
                format!("region {ri}: {e}"),
            )
        })
}

/// One area the centre of the tool stays out of in an outside profile, and the regions it was
/// grown from (positions in the distinct selection): several when they are closer together
/// than the tool.
#[derive(Debug, Clone)]
pub(crate) struct CentreArea {
    pub area: Region,
    pub parts: Vec<usize>,
}

/// The selected regions without repeats, each with its index in the selection: a region
/// selected twice is cut once (its two grown copies would be one area anyway).
pub(crate) fn distinct(regions: Vec<Region>) -> Vec<(usize, Region)> {
    // Candidates for equality share their first vertex and vertex count.
    let key = |r: &Region| {
        let v = r.outer().vertices();
        let p = v.first().map_or(Vec2::ZERO, |v| v.p);
        (p.x.to_bits(), p.y.to_bits(), v.len())
    };
    let mut seen: BTreeMap<(u64, u64, usize), Vec<usize>> = BTreeMap::new();
    let mut out: Vec<(usize, Region)> = Vec::with_capacity(regions.len());
    for (ri, r) in regions.into_iter().enumerate() {
        let bucket = seen.entry(key(&r)).or_default();
        if bucket
            .iter()
            .any(|&k| out.get(k).is_some_and(|(_, o)| *o == r))
        {
            continue;
        }
        bucket.push(out.len());
        out.push((ri, r));
    }
    out
}

/// The areas the centre of the tool of diameter `d` stays out of when it cuts around `parts`
/// (`distinct` regions): the union of the regions each grown by the tool radius,
/// `allowance_xy` and the wall margin (`rest::grow`). Their boundaries are the paths of an
/// outside profile, so no path runs closer than that to any region: regions closer together
/// than the tool are cut around together.
///
/// Every region lies in exactly one area of the union (a point of its outline is inside it by
/// the offset). An area holding one region is that region grown on its own, as
/// [`centre_area`] gives it; the areas come in the order of their first region.
pub(crate) fn outside_area(
    ctx: &Context,
    parts: &[(usize, Region)],
    d: f64,
) -> Result<Vec<CentreArea>, StrategyError> {
    let at = format!("{}/geometry", ctx.op_pointer);
    let off = d / 2.0 + ctx.heights.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN;
    let regions: Vec<Region> = parts.iter().map(|(_, r)| r.clone()).collect();
    let union = rest::grow(&regions, off).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            at.clone(),
            format!("growing the regions together by {off} mm: {e}"),
        )
    })?;
    let boxes: Vec<Aabb2> = union.iter().map(Region::bbox).collect();
    let mut held: Vec<Vec<usize>> = vec![Vec::new(); union.len()];
    for (k, (ri, r)) in parts.iter().enumerate() {
        let probe = r.outer().vertices().first().map_or(Vec2::ZERO, |v| v.p);
        let home = union.iter().zip(&boxes).position(|(u, b)| {
            probe.x >= b.min.x
                && probe.x <= b.max.x
                && probe.y >= b.min.y
                && probe.y <= b.max.y
                && u.contains(probe)
        });
        match home.and_then(|u| held.get_mut(u)) {
            Some(list) => list.push(k),
            None => {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    at,
                    format!("region {ri} is not within the regions grown together by {off} mm"),
                ));
            }
        }
    }
    let mut out = Vec::with_capacity(union.len());
    for (area, parts_in) in union.into_iter().zip(held) {
        let alone = match parts_in.as_slice() {
            [k] => parts.get(*k),
            _ => None,
        };
        let area = match alone {
            Some((ri, r)) => {
                let mut own = centre_area(ctx, r, *ri, true, d)?;
                match (own.pop(), own.is_empty()) {
                    (Some(g), true) => g,
                    _ => area,
                }
            }
            None => area,
        };
        out.push(CentreArea {
            area,
            parts: parts_in,
        });
    }
    out.sort_by_key(|a| a.parts.first().copied().unwrap_or(usize::MAX));
    Ok(out)
}

/// A piece of material that a profile with tabs must leave joined to the stock.
struct Piece {
    name: String,
    outline: Region,
    /// A selected region itself; else a piece the cut would drop (an inside profile's, a
    /// hole's, a closed curve's inside).
    part: bool,
}

/// The regions the profile runs round: the 3D part's (`walls`) or the drawing's selection.
fn selected_regions(
    ctx: &Context,
    from_part: Option<&walls::FromPart<'_>>,
) -> Result<Vec<Region>, StrategyError> {
    match from_part {
        Some(f) => Ok(f.regions.clone()),
        None => planar::selected_regions(ctx, &ctx.select),
    }
}

/// The curves a profile `on` them follows, with their indices: the boundaries of the 3D part's
/// regions, or the drawing's selected curves.
fn selected_curves<'a>(
    ctx: &'a Context,
    from_part: Option<&walls::FromPart<'_>>,
) -> Result<Vec<(usize, std::borrow::Cow<'a, Polyline>)>, StrategyError> {
    match from_part {
        Some(f) => Ok(f
            .regions
            .iter()
            .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
            .cloned()
            .map(std::borrow::Cow::Owned)
            .enumerate()
            .collect()),
        None => Ok(planar::selected_curves(ctx, &ctx.select)?
            .into_iter()
            .map(|(i, c)| (i, std::borrow::Cow::Borrowed(c)))
            .collect()),
    }
}

/// The regions that share a loop: each one's selection index and its outline's edges.
type Owners = Vec<(usize, Vec<(Vec2, Vec2)>)>;

impl Strategy for Profile {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let h = ctx.heights;
        let top = h.top.unwrap_or(ctx.stock.max.z);
        // A 3D part's picked walls or silhouette (M2j.5): the contours, and the bottom where
        // the operation sets none (D132, D134).
        let from_part = walls::read(ctx)?;
        let Some(bottom) = h.bottom.or(from_part.as_ref().map(|f| f.bottom)) else {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                "required: a 2D drawing has no depth of its own".to_owned(),
            );
        };
        let bottom = bottom + h.allowance_z.unwrap_or(0.0);
        if bottom >= top - EPS {
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!("{bottom} (with allowance_z) is not below the top {top}"),
            );
        }
        // Deeper than the flutes, a shank as wide as the cut would rub the wall it just cut.
        let flute_note =
            crate::flute_depth(ctx, "the profile", top - bottom, crate::Walls::Vertical)?;
        // A triangular tab is what a flat end mill leaves with its tip on the triangle (D149,
        // D150): the reference models no other cutter's.
        if self.tabs.is_some_and(|t| t.shape == TabShape::Triangle)
            && !matches!(ctx.tool.cutter, pathcraft_tool::Cutter::Flat { .. })
        {
            return err(
                code::UNSUPPORTED,
                "/kind/profile/tabs/shape",
                format!(
                    "triangular tabs are cut with a flat end mill only: tool T{} ({}) is a {}; \
                     use a flat end mill or rectangular tabs",
                    ctx.tool.number,
                    ctx.tool.name,
                    ctx.tool.cutter.kind_name()
                ),
            );
        }
        // The cut's width: a flat end mill's diameter, or with isolation passes (M5.9) the
        // tool's width at the depth, which is also a V-bit's or an engraver's.
        let isolation = isolation::Passes::of(
            self,
            ctx,
            &isolation::Depth {
                top,
                depth: top - bottom,
            },
        )?;
        let d = match &isolation {
            Some(p) => p.width,
            None => flat_end_mill(ctx, "profile")?,
        };
        // A cone in its own cut has stock within its body's radius: each chain leaves it
        // straight up at feed (`feed_out`), and the next level starts from the top.
        let lift_out = isolation.as_ref().is_some_and(|p| p.lift_out);
        // Isolation cuts through the copper in one level unless `step_down` says otherwise, as
        // an engraving does: a fraction of a V-bit's width would be many levels for nothing.
        let step = h.step_down.unwrap_or(match &isolation {
            Some(_) => top - bottom,
            None => DEFAULT_STEP_DOWN * d,
        });
        if step > ctx.tool.flute_length + EPS {
            return err(
                code::INVALID_VALUE,
                "/heights/step_down",
                format!(
                    "{step} is more than the flute length {}",
                    ctx.tool.flute_length
                ),
            );
        }
        // Tabs thinner than asked for, because the stock ends above the profile's bottom.
        let mut thin_tabs: Option<String> = None;
        let tab_top = match self.tabs {
            Some(Tabs { height, .. }) => {
                let z = bottom + height;
                if z >= top - EPS {
                    return err(
                        code::INVALID_VALUE,
                        "/kind/profile/tabs/height",
                        format!("tabs {height} mm high leave nothing to cut above them"),
                    );
                }
                // No stock, no tab: the stock's underside is the tabs' as well.
                let under = ctx.stock.min.z;
                if z <= under + EPS {
                    return err(
                        code::INVALID_VALUE,
                        "/kind/profile/tabs/height",
                        format!(
                            "the tabs' top ({z}) is not above the stock's underside ({under}): \
                             the profile cuts {} mm below the stock, and tabs {height} mm high \
                             have no material; the parts would come free",
                            under - bottom
                        ),
                    );
                }
                if bottom < under - EPS {
                    thin_tabs = Some(format!(
                        "the tabs are {} mm thick, not {height} mm: the stock's underside \
                         ({under}) is above the profile's bottom ({bottom})",
                        z - under
                    ));
                }
                Some(z)
            }
            None => None,
        };
        let triangle = self.tabs.is_some_and(|t| t.shape == TabShape::Triangle);
        let levels = levels(top, bottom, step, tab_top).ok_or_else(|| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/heights/step_down"),
                format!("more than {MAX_LEVELS} levels"),
            )
        })?;

        // The paths of the tool centre, oriented for the cut direction.
        let mut diagnostics = Vec::new();
        if let Some(f) = &from_part {
            diagnostics.extend(f.differences(self, h.bottom, op));
            // The tool reaches its diameter and the allowance beyond the walls.
            let reach = d + h.allowance_xy.unwrap_or(0.0).max(0.0) + crate::WALL_MARGIN;
            f.check_beside(self.side, bottom, reach, ctx)?;
        }
        diagnostics.extend(flute_note);
        if let Some(p) = &isolation {
            diagnostics.push(p.diagnostic(ctx, top - bottom));
        }
        if let Some(message) = thin_tabs {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::TAB_NOT_BRIDGED,
                pointer: format!("{op}/kind/profile/tabs/height"),
                message,
                at: None,
            });
        }
        let mut budget = MAX_POINTS;
        let too_many = |m: String| StrategyError::new(code::TOO_LARGE, format!("{op}/geometry"), m);
        let mut paths: Vec<Traced> = Vec::new();
        // The tool-centre areas the paths bound (for measuring room for leads).
        let mut sets: Vec<Region> = Vec::new();
        // Outside: the distinct selected regions, and for every path the regions (positions
        // among them) whose shared loop it is; empty for a loop around one region.
        let mut outside_parts: Vec<(usize, Region)> = Vec::new();
        let mut shared: Vec<Vec<usize>> = Vec::new();
        // For every path, the area it bounds (outside) and what its tabs hold, for messages.
        let mut area_of: Vec<usize> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        // What must stay joined to the stock when there are tabs: each piece's name, its
        // outline, how far inside the outline its material begins beyond the cut's edge, and
        // whether it is a part (the rest are pieces the cut would drop).
        let mut pieces: Vec<Piece> = Vec::new();
        let climb = self.direction == CutDirection::Climb;
        // Climb keeps the remaining material on the right of the travel, conventional on the left.
        let keep = Some(if climb { Side::Right } else { Side::Left });
        match self.side {
            ProfileSide::Outside => {
                outside_parts = distinct(selected_regions(ctx, from_part.as_ref())?);
                let areas = outside_area(ctx, &outside_parts, d)?;
                // What the round tool leaves when it works around the regions: their inside
                // corners, the holes it does not fit into and the gaps between regions it
                // cannot pass. The tool centre stays out of the areas, so the tool, which
                // reaches the radius and the wall margin from its path, leaves them shrunk by
                // those (the closing of the regions together, `rest`): the leftover is that
                // less the regions (with their allowance). It is taken from the very areas the
                // paths bound, so what no path passes is reported.
                let leftover = || -> Result<Vec<(Vec2, f64)>, rest::ExactError> {
                    let regions: Vec<Region> =
                        outside_parts.iter().map(|(_, r)| r.clone()).collect();
                    let a = h.allowance_xy.unwrap_or(0.0);
                    let target = if a > 0.0 {
                        rest::grow(&regions, a)?
                    } else {
                        regions
                    };
                    let mut closed = Vec::new();
                    for g in &areas {
                        closed.extend(
                            g.area
                                .offset(-(d / 2.0 + crate::WALL_MARGIN), OffsetLimits::default())?,
                        );
                    }
                    rest::exact_pieces(&closed, &target, &ctx.cancel)
                };
                match leftover() {
                    Ok(left) => diagnostics.extend(rest::report(
                        &left,
                        bottom,
                        &format!("{op}/geometry"),
                        "of material the tool cannot reach, left on the part",
                    )),
                    Err(rest::ExactError::Cancelled) => return Err(crate::cancelled(op)),
                    // The paths stand without it; never silently (rule 2).
                    Err(rest::ExactError::Geom(e)) => diagnostics.push(Diagnostic {
                        severity: Severity::Warning,
                        code: code::UNREACHABLE,
                        pointer: format!("{op}/geometry"),
                        message: format!(
                            "the material the tool cannot reach around the regions (inside \
                             corners, holes and gaps narrower than the tool) could not be \
                             located ({e}); the verification reports what stays"
                        ),
                        at: None,
                    }),
                }
                // Boundaries have the area on their left. Climb keeps the remaining material
                // (the regions) on the right: reverse.
                if self.tabs.is_some() {
                    for (ri, r) in &outside_parts {
                        pieces.push(Piece {
                            name: format!("region {ri}"),
                            outline: r.clone(),
                            part: true,
                        });
                        // What the cut inside a hole of the part would drop.
                        for hole in r.holes() {
                            if let Ok(slug) = Region::new(hole.reversed(), vec![]) {
                                pieces.push(Piece {
                                    name: format!("the piece inside a hole of region {ri}"),
                                    outline: slug,
                                    part: false,
                                });
                            }
                        }
                    }
                }
                for (ai, g) in areas.iter().enumerate() {
                    let alone = g.parts.first().and_then(|&k| outside_parts.get(k));
                    for b in std::iter::once(g.area.outer()).chain(g.area.holes()) {
                        paths.push(traced(b, climb, keep, &mut budget).map_err(too_many)?);
                        shared.push(if g.parts.len() > 1 {
                            g.parts.clone()
                        } else {
                            Vec::new()
                        });
                        area_of.push(ai);
                        names
                            .push(alone.map_or_else(String::new, |(ri, _)| format!("region {ri}")));
                    }
                }
                sets = areas.into_iter().map(|g| g.area).collect();
                // Isolation's further passes (M5.9): each loop `step` further out than the one
                // inside it, around the regions grown together by that much more.
                if let Some(p) = &isolation {
                    for k in 1..p.passes {
                        crate::checkpoint(&ctx.cancel, op)?;
                        let wider = d + 2.0 * f64::from(k) * p.step;
                        for g in outside_area(ctx, &outside_parts, wider)? {
                            for b in std::iter::once(g.area.outer()).chain(g.area.holes()) {
                                paths.push(traced(b, climb, keep, &mut budget).map_err(too_many)?);
                                shared.push(Vec::new());
                                area_of.push(sets.len());
                                names.push(format!("isolation pass {}", k + 1));
                            }
                            sets.push(g.area);
                        }
                    }
                }
            }
            ProfileSide::Inside => {
                let regions = selected_regions(ctx, from_part.as_ref())?;
                for (ri, r) in regions.iter().enumerate() {
                    let grown = centre_area(ctx, r, ri, false, d)?;
                    if grown.is_empty() {
                        let b = r.bbox();
                        diagnostics.push(Diagnostic {
                            severity: Severity::Warning,
                            code: code::UNREACHABLE,
                            pointer: format!("{op}/geometry"),
                            message: format!(
                                "region {ri} ({} to {}) is narrower than the tool ({d} mm) plus allowance; it is not cut",
                                b.min, b.max
                            ),
                            at: None,
                        });
                    }
                    // Corners the round tool cannot follow: the region's convex corners keep
                    // material.
                    let a = h.allowance_xy.unwrap_or(0.0);
                    let geo = |e: pathcraft_geom::GeomError| {
                        StrategyError::new(
                            code::INVALID_VALUE,
                            format!("{op}/geometry"),
                            format!("region {ri}: {e}"),
                        )
                    };
                    let target = if a > 0.0 {
                        r.offset(-a, OffsetLimits::default()).map_err(geo)?
                    } else {
                        vec![r.clone()]
                    };
                    let rad = d / 2.0;
                    let left = if grown.is_empty() {
                        vec![] // already reported as too narrow
                    } else {
                        let opened = rest::opening(&target, rad).map_err(geo)?;
                        rest::pieces(&target, &opened, rad, &ctx.cancel)
                            .map_err(|_| crate::cancelled(op))?
                    };
                    diagnostics.extend(rest::report(
                        &left,
                        bottom,
                        &format!("{op}/geometry"),
                        &format!(
                            "of material at region {ri} the tool cannot reach, left on the part"
                        ),
                    ));
                    if self.tabs.is_some() {
                        pieces.push(Piece {
                            name: format!("the piece cut out of region {ri}"),
                            outline: r.clone(),
                            part: false,
                        });
                    }
                    // Boundaries have the region on their left. Climb keeps the remaining
                    // material (around the region) on the right: keep the direction.
                    sets.extend(grown.iter().cloned());
                    for g in &grown {
                        for b in std::iter::once(g.outer()).chain(g.holes()) {
                            paths.push(traced(b, !climb, keep, &mut budget).map_err(too_many)?);
                            names.push(format!("region {ri}"));
                        }
                    }
                }
            }
            ProfileSide::On => {
                for (ci, c) in selected_curves(ctx, from_part.as_ref())? {
                    let c: &Polyline = &c;
                    if self.tabs.is_some() && !c.is_closed() {
                        return err(
                            code::UNSUPPORTED,
                            "/kind/profile/tabs",
                            format!(
                                "tabs need a closed curve to hold what it encloses: contour {no} \
                                 is open; profile the open curves in an operation without tabs",
                                no = crate::contour_number(ci)
                            ),
                        );
                    }
                    // Closed curves are cut as if the part were inside them (clockwise for
                    // climb); open ones in their drawn direction for climb.
                    let reverse = if c.is_closed() {
                        let ccw = c.signed_area().unwrap_or(0.0) > 0.0;
                        ccw == climb
                    } else {
                        !climb
                    };
                    // On the curve itself both sides are cut; chords are as good as tangents.
                    paths.push(traced(c, reverse, None, &mut budget).map_err(too_many)?);
                    names.push(format!("contour {no}", no = crate::contour_number(ci)));
                    if self.tabs.is_some() && c.is_closed() {
                        let ccw = c.signed_area().unwrap_or(0.0) > 0.0;
                        let outer = if ccw { c.clone() } else { c.reversed() };
                        if let Ok(inside) = Region::new(outer, vec![]) {
                            pieces.push(Piece {
                                name: format!(
                                    "the piece inside contour {no}",
                                    no = crate::contour_number(ci)
                                ),
                                outline: inside,
                                part: false,
                            });
                        }
                    }
                }
            }
        }
        if paths.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no curves to profile among the selection".to_owned(),
            );
        }

        // Room for leads, measured only when the operation asks for them.
        let waste = match self.side {
            ProfileSide::On => None,
            _ => Some(if climb { Side::Left } else { Side::Right }),
        };
        let edges: Vec<(Vec2, Vec2)> = if ctx.wants_leads && waste.is_some() {
            paths.iter().flat_map(Traced::edges).collect()
        } else {
            vec![]
        };
        let outside = self.side == ProfileSide::Outside;
        let allowed = |c: Vec2| {
            let inside = sets.iter().any(|r| r.contains(c));
            if outside { !inside } else { inside }
        };
        let rooms = |t: &Track| track_rooms(t, waste, &edges, &allowed);

        // The tabs of every closed path (`tabs`: placement and measure).
        let off = match self.side {
            ProfileSide::On => 0.0,
            _ => d / 2.0 + h.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN,
        };
        // The side of the wall a tab holds: the material that remains; `on` has it on both.
        let wall_side = match self.side {
            ProfileSide::On => None,
            _ => keep,
        };
        let mut all_spans: Vec<Vec<tabs::Span>> = Vec::with_capacity(paths.len());
        // Every tab on its own (tabs that meet share a span).
        let mut all_tabs: Vec<Vec<tabs::Span>> = Vec::with_capacity(paths.len());
        // Per path, the outlines of the regions that share it and their selection indices.
        let mut all_owners: Vec<Owners> = Vec::with_capacity(paths.len());
        // Outside: the regions (area, position) that have a tab or a loop of their own.
        let mut tabbed: BTreeSet<(usize, usize)> = Default::default();
        for (gi, path) in paths.iter().enumerate() {
            let (Some(t), true) = (&self.tabs, path.closed) else {
                all_spans.push(Vec::new());
                all_tabs.push(Vec::new());
                all_owners.push(Vec::new());
                continue;
            };
            let total = path.length();
            let sharing = shared.get(gi).map_or(&[][..], Vec::as_slice);
            // A loop around several regions: every region keeps its tabs, on its own
            // stretch of the loop, so none is cut free without one.
            let mut owners = Vec::with_capacity(sharing.len());
            for &k in sharing {
                let Some((ri, r)) = outside_parts.get(k) else {
                    continue;
                };
                let mut edges = Vec::new();
                for b in std::iter::once(r.outer()).chain(r.holes()) {
                    let pts = b
                        .linearize(LINEARIZE_TOL, MAX_POINTS)
                        .map_err(|e| too_many(format!("region {ri}: {e}")))?;
                    let n = pts.len();
                    edges.extend(
                        (0..n).filter_map(|i| Some((*pts.get(i)?, *pts.get((i + 1) % n)?))),
                    );
                }
                owners.push((*ri, edges));
            }
            let outlines: Vec<Vec<(Vec2, Vec2)>> = owners.iter().map(|o| o.1.clone()).collect();
            let who = |o: usize| match owners.get(o) {
                Some((ri, _)) => format!("region {ri}"),
                None => names.get(gi).cloned().unwrap_or_default(),
            };
            let placed = match tabs::place(path, t, d / 2.0, off, &outlines, &ctx.cancel) {
                Ok(p) => p,
                Err(tabs::TabError::Cancelled) => return Err(crate::cancelled(op)),
                Err(tabs::TabError::TooLarge) => {
                    return err(
                        code::TOO_LARGE,
                        "/kind/profile/tabs",
                        "the loop shared by regions closer together than the tool is too long \
                         to place their tabs"
                            .to_owned(),
                    );
                }
                Err(tabs::TabError::TooMany) => {
                    return err(
                        code::TOO_LARGE,
                        "/kind/profile/tabs/count",
                        format!("more than {} tabs on a loop", tabs::MAX_TABS),
                    );
                }
                Err(tabs::TabError::NoRoom { owner, length }) => {
                    let along = if owners.is_empty() {
                        format!("a loop {total:.3} mm long ({})", who(owner))
                    } else {
                        format!(
                            "the {length:.3} mm of the loop along {}, which shares the loop \
                             with regions closer than the tool",
                            who(owner)
                        )
                    };
                    return err(
                        code::INVALID_VALUE,
                        "/kind/profile/tabs/width",
                        format!("{} tabs {} mm wide do not fit on {along}", t.count, t.width),
                    );
                }
                Err(tabs::TabError::NoSeat { owner, longest }) => {
                    return err(
                        code::INVALID_VALUE,
                        "/kind/profile/tabs/width",
                        format!(
                            "{} tabs {} mm wide do not fit along the wall of {}: a tab holds \
                             only where the cut has a wall on both sides, not where the tool \
                             turns about a corner, and the longest such stretch left is \
                             {longest:.3} mm",
                            t.count,
                            t.width,
                            who(owner)
                        ),
                    );
                }
            };
            if let Some(&ai) = area_of.get(gi) {
                for (o, &k) in sharing.iter().enumerate() {
                    if !placed.absent.contains(&o) {
                        tabbed.insert((ai, k));
                    }
                }
            }
            all_spans.push(placed.spans);
            all_tabs.push(placed.tabs);
            all_owners.push(owners);
        }
        // A region that has none of the loops around its group gets no tab (rule 2: said).
        if self.tabs.is_some() {
            let mut seen: BTreeSet<(usize, usize)> = Default::default();
            for (gi, sharing) in shared.iter().enumerate() {
                let Some(&ai) = area_of.get(gi) else { continue };
                for &k in sharing {
                    if tabbed.contains(&(ai, k)) || !seen.insert((ai, k)) {
                        continue;
                    }
                    let Some((ri, r)) = outside_parts.get(k) else {
                        continue;
                    };
                    let b = r.bbox();
                    diagnostics.push(Diagnostic {
                        severity: Severity::Warning,
                        code: code::NO_TAB,
                        pointer: format!("{op}/kind/profile/tabs"),
                        message: format!(
                            "region {ri} ({} to {}) gets no tab: the regions around it are \
                             closer than the tool ({d} mm) on every side, so no path runs along \
                             it; only the uncut material between the regions holds it",
                            b.min, b.max
                        ),
                        at: None,
                    });
                }
            }
        }
        // What each tab keeps of the wall, against every stretch cut below the tab top.
        if let Some(t) = &self.tabs {
            let mut cuts: Vec<(Vec2, Vec2)> = Vec::new();
            for (path, spans) in paths.iter().zip(&all_spans) {
                let total = path.length();
                if spans.is_empty() {
                    cuts.extend(path.edges());
                }
                for (k, s) in spans.iter().enumerate() {
                    let Some(next) = spans.get((k + 1) % spans.len()) else {
                        continue;
                    };
                    // From this tab's end round to the next one's start (its own, alone).
                    let from = s.s1.rem_euclid(total);
                    let gap = (next.s0 - s.s1).rem_euclid(total);
                    let pts = tabs::lin_between(path, from, from + gap);
                    cuts.extend(
                        pts.windows(2)
                            .filter_map(|w| Some((*w.first()?, *w.get(1)?))),
                    );
                }
            }
            let Some(cuts) = tabs::Cuts::new(cuts, d) else {
                return err(
                    code::TOO_LARGE,
                    "/kind/profile/tabs",
                    "the paths are too long to measure what their tabs hold".to_owned(),
                );
            };
            let radius = d / 2.0;
            let need = tabs::MIN_HELD * t.width;
            let bridge = tabs::min_bridge(d);
            let reach = radius - tabs::probe(radius);
            let reach_out = h.allowance_xy.unwrap_or(0.0)
                + crate::WALL_MARGIN
                + tabs::probe(radius)
                + 2.0 * LINEARIZE_TOL;
            // The wall each tab holds: on the side of the material that remains; `on` has
            // material on both sides of the cut, and the lesser side counts.
            let walls = match wall_side {
                Some(Side::Left) => vec![reach],
                Some(Side::Right) => vec![-reach],
                None => vec![reach, -reach],
            };
            for (gi, (path, spans)) in paths.iter().zip(&all_tabs).enumerate() {
                let owners = all_owners.get(gi).map_or(&[][..], Vec::as_slice);
                for s in spans {
                    ctx.cancel.check().map_err(|_| crate::cancelled(op))?;
                    let mut least = f64::INFINITY;
                    for &offset in &walls {
                        // Every measure has the whole budget: a tab's cost does not depend
                        // on how many there are.
                        let mut work = tabs::MAX_WORK;
                        let hold = tabs::Hold {
                            path,
                            span: (s.s0, s.s1),
                            offset,
                            radius,
                            cuts: &cuts,
                            wall: owners.get(s.owner).map(|o| (o.1.as_slice(), reach_out)),
                            enough: need,
                        };
                        match tabs::held(&hold, &mut work) {
                            Ok(x) => least = least.min(x),
                            Err(tabs::TabError::Cancelled) => return Err(crate::cancelled(op)),
                            Err(_) => {
                                return err(
                                    code::TOO_LARGE,
                                    "/kind/profile/tabs",
                                    "the paths are too long to measure what their tabs hold"
                                        .to_owned(),
                                );
                            }
                        }
                    }
                    if least < need {
                        let who = match owners.get(s.owner) {
                            Some((ri, _)) => format!("region {ri}"),
                            None => names.get(gi).cloned().unwrap_or_default(),
                        };
                        let at = path.locate(0.5 * (s.s0 + s.s1)).p;
                        return err(
                            code::INVALID_VALUE,
                            "/kind/profile/tabs/width",
                            format!(
                                "a tab {} mm wide at ({:.3}, {:.3}) would keep only {least:.2} mm \
                                 of the wall of {who} (at least {need:.2} mm, a quarter of its \
                                 width): the {d} mm tool cuts the rest away at the tab's ends, \
                                 and the part could come free; use wider tabs",
                                t.width, at.x, at.y
                            ),
                        );
                    }
                }
            }
            // What is joined to the stock: the material at the tab top as a whole (`land`). A
            // tab that keeps its wall may still join the part to nothing: narrower than the
            // tool, facing another tab, or with another path cutting the stock behind it.
            let slots: Vec<(Vec2, Vec2)> = paths.iter().flat_map(Traced::edges).collect();
            let polygon = |name: &str, b: &Polyline| {
                b.linearize(LINEARIZE_TOL, MAX_POINTS)
                    .map_err(|e| too_many(format!("{name}: {e}")))
            };
            let mut shapes: Vec<land::Shape> = Vec::with_capacity(pieces.len());
            // The allowance left on a part is the part's, not the stock's.
            let mut skins: Vec<Vec<Vec2>> = Vec::new();
            let skin = h.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN;
            for piece in &pieces {
                let mut holes = Vec::new();
                if piece.part {
                    for hole in piece.outline.holes() {
                        holes.push(polygon(&piece.name, hole)?);
                    }
                }
                shapes.push(land::Shape {
                    outline: polygon(&piece.name, piece.outline.outer())?,
                    holes,
                    part: piece.part,
                });
                if piece.part && outside {
                    let grown = piece
                        .outline
                        .offset(skin, OffsetLimits::default())
                        .map_err(|e| {
                            StrategyError::new(
                                code::INVALID_VALUE,
                                format!("{op}/geometry"),
                                format!("{}: {e}", piece.name),
                            )
                        })?;
                    for g in &grown {
                        skins.push(polygon(&piece.name, g.outer())?);
                    }
                }
            }
            let stock = (ctx.stock.min.xy(), ctx.stock.max.xy());
            let cut = land::Cut {
                cuts: cuts.edges(),
                slots: &slots,
                pieces: &shapes,
                skins: &skins,
                stock,
                radius,
                bridge,
            };
            match land::judge(&cut, &ctx.cancel) {
                Err(land::LandError::Cancelled) => return Err(crate::cancelled(op)),
                // The paths stand without it; never silently (rule 2).
                Err(land::LandError::TooLarge) => diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: code::TAB_NOT_BRIDGED,
                    pointer: format!("{op}/kind/profile/tabs"),
                    message: format!(
                        "the cut is too large to check on a raster of {bridge} mm that its \
                         tabs join every part to the stock; tabs narrower than the tool do not"
                    ),
                    at: None,
                }),
                Ok(land) => {
                    let free: Vec<String> = pieces
                        .iter()
                        .zip(&land.held)
                        .filter_map(|(piece, held)| match held {
                            land::Held::Joined => None,
                            land::Held::Free => Some(piece.name.clone()),
                            land::Held::Thin => {
                                Some(format!("{} (narrower than {bridge} mm)", piece.name))
                            }
                        })
                        .collect();
                    if !free.is_empty() {
                        let count = free.len();
                        let shown: Vec<&str> = free.iter().take(5).map(String::as_str).collect();
                        let more = if count > shown.len() {
                            format!(" and {} more", count - shown.len())
                        } else {
                            String::new()
                        };
                        let message = if land.framed {
                            format!(
                                "not joined to the stock around the cut at the tab top by at \
                                 least {bridge} mm of material, and may come free: {}{more}. \
                                 `width` ({} mm) is the span of the path left uncut, and the \
                                 {d} mm tool cuts its radius into the tab from either end: a \
                                 width of at least {} mm bridges on a straight wall. A \
                                 tab also joins nothing where it faces another part's tab, \
                                 where another path cuts the stock behind it, or where what it \
                                 reaches is loose scrap (a web between parts, a strip at the \
                                 stock's edge) that is not attached to the stock around the \
                                 cut (checked on a {:.3} mm raster)",
                                shown.join(", "),
                                t.width,
                                d + 2.0 * bridge,
                                land.cell
                            )
                        } else {
                            format!(
                                "the cut leaves no stock around {}{more}: within the stock \
                                 ({} to {}) nothing stays outside the cut but what the tabs \
                                 leave, so the tabs join them to nothing and they may come \
                                 free",
                                shown.join(", "),
                                stock.0,
                                stock.1
                            )
                        };
                        diagnostics.push(Diagnostic {
                            severity: Severity::Warning,
                            code: code::TAB_NOT_BRIDGED,
                            pointer: format!("{op}/kind/profile/tabs/width"),
                            message,
                            at: None,
                        });
                    }
                }
            }
        }

        // Leads do not go with tabs: below the tab top every stretch begins and ends at a tab,
        // where a line lead would run along the path over the tab and an arc lead beside it
        // into the tab. Said here, by its cause, rather than by linking as a lead without room.
        if ctx.wants_leads && all_spans.iter().any(|s| !s.is_empty()) {
            return err(
                code::UNSUPPORTED,
                "/linking",
                "leads in or out do not fit on a profile with tabs: below the tab top every \
                 stretch of the cut begins and ends at a tab, and a lead there would cut into \
                 the tab; remove the leads or the tabs"
                    .to_owned(),
            );
        }
        // Triangular tabs (D149): the flanks of every loop's tabs, climbed and descended at
        // feed, so none steeper than the tool may ramp into material.
        let mut flanks: Vec<Option<tabs::Flanks>> = Vec::with_capacity(paths.len());
        if let (true, Some(t)) = (triangle, &self.tabs) {
            let mut shortest = f64::INFINITY;
            for (path, own) in paths.iter().zip(&all_tabs) {
                let mut own = own.clone();
                own.sort_by(|a, b| a.s0.total_cmp(&b.s0));
                let f = tabs::Flanks::new(path, &own);
                if let Some(f) = &f {
                    shortest = shortest.min(f.shortest());
                }
                flanks.push(f);
            }
            let angle = m::atan2(t.height, shortest).to_degrees();
            let limit = ctx.tool.ramp_limit();
            if shortest.is_finite() && angle > limit {
                return err(
                    code::INVALID_VALUE,
                    "/kind/profile/tabs/shape",
                    format!(
                        "triangular tabs {} mm wide and {} mm high have flanks of {angle:.3}°, \
                         steeper than the ramp limit of tool T{} ({limit}°: its \
                         max_ramp_angle, or 0° for a tool that does not cut at its centre); \
                         make the tabs wider or lower, or use rectangular tabs",
                        t.width, t.height, ctx.tool.number
                    ),
                );
            }
        }
        let mut chains = Vec::new();
        for (gi, path) in paths.iter().enumerate() {
            let total = path.length();
            let spans: Vec<(f64, f64)> = all_spans
                .get(gi)
                .map(|v| v.iter().map(|s| (s.s0, s.s1)).collect())
                .unwrap_or_default();
            let whole = path.whole();
            let whole_rooms = rooms(&whole);
            // The stretches between the tabs, each from one tab's end to the next one's start.
            let stretches: Vec<(Track, Rooms)> = (0..spans.len())
                .filter_map(|k| {
                    let (_, s0) = *spans.get(k)?;
                    let (next, _) = *spans.get((k + 1) % spans.len())?;
                    let s1 = if k + 1 == spans.len() {
                        next + total
                    } else {
                        next
                    };
                    let t = path.stretch(path.locate(s0), path.locate(s1));
                    // No room for a lead: a stretch begins and ends at a tab, and a lead
                    // back along the path or beside it would cut into the tab.
                    Some((t, ([0.0, 0.0], [0.0, 0.0])))
                })
                .collect();
            // Triangular tabs (D149): every level is one round of the loop from the first
            // tab's end, below the tab top over the tabs' flanks.
            let triangles = flanks.get(gi).and_then(Option::as_ref);
            let mut prev = ctx.stock.max.z.max(top);
            for &z in &levels {
                let below_tabs = tab_top.is_some_and(|t| z < t - EPS) && !spans.is_empty();
                if let (Some(triangles), Some(t_top)) = (triangles, tab_top) {
                    // Above the tab top the flanks lie below the level: one plain round.
                    let (points, bends) = if below_tabs {
                        triangles.level(z, bottom, t_top)
                    } else {
                        triangles.round(z)
                    };
                    chains.push(Chain {
                        points,
                        bends,
                        // The tool enters at a tab's foot, beside its flank.
                        material_top: if below_tabs { prev.max(t_top) } else { prev },
                        enters_material: true,
                        dwell: None,
                        group: gi,
                        entry_room: 0.0,
                        waste,
                        lead_room: [0.0, 0.0],
                        line_room: [0.0, 0.0],
                        feed_scale: Vec::new(),
                        power: Vec::new(),
                    });
                    prev = z;
                    continue;
                }
                // Below the tab top, each stretch is entered beside a tab, whose top is the
                // highest material under the tool there.
                let one = [(whole.clone(), whole_rooms)];
                let (tracks, material_top) = if below_tabs {
                    (&stretches[..], prev.max(tab_top.unwrap_or(prev)))
                } else {
                    (&one[..], prev)
                };
                for (track, (lead_room, line_room)) in tracks {
                    let (mut points, mut bends) = track.lift(z);
                    if lift_out {
                        crate::feed_out(&mut points, &mut bends, top);
                    }
                    chains.push(Chain {
                        points,
                        bends,
                        material_top,
                        enters_material: true,
                        dwell: None,
                        group: gi,
                        entry_room: 0.0,
                        waste,
                        lead_room: *lead_room,
                        line_room: *line_room,
                        feed_scale: Vec::new(),
                        power: Vec::new(),
                    });
                }
                // A cone left its line, and the stock beside it is at the top.
                if !lift_out {
                    prev = z;
                }
            }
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
