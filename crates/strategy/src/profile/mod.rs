//! Profile: cut along the outline of 2D regions, outside or inside them, or on curves.
//!
//! Source: no published algorithm beyond the offset (`geom::offset`, Liu et al. 2007): the tool
//! centre runs on the regions offset by the tool radius plus `allowance_xy`, outwards for
//! `outside` and inwards for `inside`; with `on` it follows the curves themselves. Climb milling
//! with a clockwise spindle keeps the material that remains on the right of the travel
//! (machining handbooks, e.g. Oberg et al., "Machinery's Handbook", milling: climb versus
//! conventional). Levels are spread evenly from the top to the bottom, as in facing; tabs are
//! uncut spans of the lowest levels, spaced evenly along each loop and kept on the stretches
//! where the loop runs along a wall (`tabs`).
//!
//! The loops keep their arcs (`track`): tab positions, a loop's start and the rooms for leads
//! are measured on the loop linearised within `LINEARIZE_TOL` (chords where the remaining
//! material is outside an arc, tangent polygons where it is inside), which is the loop the
//! reference rebuilds (D47); the cut follows the exact loop, arcs as arcs, and the linearised
//! one only from a tab's end or the loop's start to the nearest point on an arc's circle. A
//! loop's levels form one group (depth first), so linking orders the loops. Linking enters each
//! level at the loop's start (plunge, or a ramp along the loop; a helix has no room on the
//! wall).

#[cfg(test)]
mod tab_tests;
mod tabs;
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
use pathcraft_job::CutDirection;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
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
fn levels(top: f64, bottom: f64, step: f64, extra: Option<f64>) -> Option<Vec<f64>> {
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
type Rooms = ([f64; 2], [f64; 2]);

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

/// The tool-centre curve `p` in the direction of travel (reversed when asked), starting in the
/// middle of its longest linearised edge when closed. `avoid`: the side of travel where the
/// material that remains lies; arcs bending towards it are linearised outwards.
fn traced(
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

/// The regions that share a loop: each one's selection index and its outline's edges.
type Owners = Vec<(usize, Vec<(Vec2, Vec2)>)>;

impl Strategy for Profile {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let d = flat_end_mill(ctx, "profile")?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let h = ctx.heights;
        let top = h.top.unwrap_or(ctx.stock.max.z);
        let Some(bottom) = h.bottom else {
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
        let step = h.step_down.unwrap_or(DEFAULT_STEP_DOWN * d);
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
        if top - bottom > ctx.tool.flute_length {
            // Deeper than the flutes, the shank would rub the wall it just cut.
            return err(
                code::INVALID_VALUE,
                "/heights/bottom",
                format!(
                    "the profile is {} mm deep, more than the flute length {} mm",
                    top - bottom,
                    ctx.tool.flute_length
                ),
            );
        }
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
                Some(z)
            }
            None => None,
        };
        let levels = levels(top, bottom, step, tab_top).ok_or_else(|| {
            StrategyError::new(
                code::TOO_LARGE,
                format!("{op}/heights/step_down"),
                format!("more than {MAX_LEVELS} levels"),
            )
        })?;

        // The paths of the tool centre, oriented for the cut direction.
        let mut diagnostics = Vec::new();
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
        let climb = self.direction == CutDirection::Climb;
        // Climb keeps the remaining material on the right of the travel, conventional on the left.
        let keep = Some(if climb { Side::Right } else { Side::Left });
        match self.side {
            ProfileSide::Outside => {
                outside_parts = distinct(planar::selected_regions(ctx, &ctx.select)?);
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
                    }),
                }
                // Boundaries have the area on their left. Climb keeps the remaining material
                // (the regions) on the right: reverse.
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
            }
            ProfileSide::Inside => {
                let regions = planar::selected_regions(ctx, &ctx.select)?;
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
                        &format!("{op}/geometry"),
                        &format!(
                            "of material at region {ri} the tool cannot reach, left on the part"
                        ),
                    ));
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
                for (ci, c) in planar::selected_curves(ctx, &ctx.select)? {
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
                    names.push(format!("curve {ci}"));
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
        // Room for an arc and for a line lead at both ends of a track, measured along the
        // direction of travel there (an arc's tangent).
        let rooms = |t: &Track| -> Rooms {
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
                    lead_room(a, din, side, &edges, &allowed),
                    lead_room(z, dout, side, &edges, &allowed),
                ],
                [
                    line_room(a, -din, &edges, &allowed),
                    line_room(z, dout, &edges, &allowed),
                ],
            )
        };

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
        // Per path, the outlines of the regions that share it and their selection indices.
        let mut all_owners: Vec<Owners> = Vec::with_capacity(paths.len());
        // Outside: the regions (area, position) that have a tab or a loop of their own.
        let mut tabbed: BTreeSet<(usize, usize)> = Default::default();
        for (gi, path) in paths.iter().enumerate() {
            let (Some(t), true) = (&self.tabs, path.closed) else {
                all_spans.push(Vec::new());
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
            // The tabs that keep less than the least bridge: how many, and the first.
            let mut unbridged: Option<(usize, String)> = None;
            for (gi, (path, spans)) in paths.iter().zip(&all_spans).enumerate() {
                let owners = all_owners.get(gi).map_or(&[][..], Vec::as_slice);
                for s in spans {
                    ctx.cancel.check().map_err(|_| crate::cancelled(op))?;
                    let who = match owners.get(s.owner) {
                        Some((ri, _)) => format!("region {ri}"),
                        None => names.get(gi).cloned().unwrap_or_default(),
                    };
                    let at = path.locate(0.5 * (s.s0 + s.s1)).p;
                    // The joined tabs of one region count as many times the least.
                    let enough = need * ((s.s1 - s.s0) / t.width).round().max(1.0);
                    let measure = |offset: f64, by_wall: bool, enough: f64| {
                        // Every measure has the whole budget: a tab's cost does not depend
                        // on how many there are.
                        let mut work = tabs::MAX_WORK;
                        let hold = tabs::Hold {
                            path,
                            span: (s.s0, s.s1),
                            offset,
                            radius,
                            cuts: &cuts,
                            wall: owners
                                .get(s.owner)
                                .filter(|_| by_wall)
                                .map(|o| (o.1.as_slice(), reach_out)),
                            enough,
                        };
                        match tabs::held(&hold, &mut work) {
                            Ok(x) => Ok(x),
                            Err(tabs::TabError::Cancelled) => Err(crate::cancelled(op)),
                            Err(_) => Err(StrategyError::new(
                                code::TOO_LARGE,
                                format!("{op}/kind/profile/tabs"),
                                "the paths are too long to measure what their tabs hold".to_owned(),
                            )),
                        }
                    };
                    // The wall the tab holds: on the side of the material that remains; `on`
                    // has material on both sides of the cut, and the lesser side counts.
                    let walls = match wall_side {
                        Some(Side::Left) => vec![reach],
                        Some(Side::Right) => vec![-reach],
                        None => vec![reach, -reach],
                    };
                    let mut least = f64::INFINITY;
                    for &offset in &walls {
                        least = least.min(measure(offset, true, enough.max(bridge))?);
                    }
                    if least < enough {
                        return err(
                            code::INVALID_VALUE,
                            "/kind/profile/tabs/width",
                            format!(
                                "a tab {} mm wide at ({:.3}, {:.3}) would keep only {least:.2} mm \
                                 of the wall of {who} (at least {enough:.2} mm, a quarter of its \
                                 width): the {d} mm tool cuts the rest away at the tab's ends, \
                                 and the part could come free; use wider tabs",
                                t.width, at.x, at.y
                            ),
                        );
                    }
                    // The bridge from the part to the stock: the least the tab keeps across
                    // the slot, from one wall of the cut over the loop to the other.
                    let mut across = least;
                    for offset in [-reach, -0.5 * radius, 0.0, 0.5 * radius, reach] {
                        if across < bridge {
                            break;
                        }
                        if !walls.contains(&offset) {
                            across = across.min(measure(offset, false, bridge)?);
                        }
                    }
                    if across < bridge {
                        match &mut unbridged {
                            Some((count, _)) => *count += 1,
                            None => {
                                unbridged =
                                    Some((1, format!("at ({:.3}, {:.3}), {who}", at.x, at.y)));
                            }
                        }
                    }
                }
            }
            if let Some((count, first)) = unbridged {
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: code::TAB_NOT_BRIDGED,
                    pointer: format!("{op}/kind/profile/tabs/width"),
                    message: format!(
                        "{count} tab(s) {} mm wide do not reach across the cut (the first \
                         {first}): less than {bridge} mm joins the part to the stock there, and \
                         it may come free. `width` is the span of the path left uncut, and the \
                         {d} mm tool cuts its radius into the tab from either end: a width of at \
                         least {} mm bridges on a straight wall (D76). A tab also fails to \
                         bridge where another path cuts the stock behind it away",
                        t.width,
                        d + bridge
                    ),
                });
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
                    let r = rooms(&t);
                    Some((t, r))
                })
                .collect();
            let mut prev = ctx.stock.max.z.max(top);
            for &z in &levels {
                let below_tabs = tab_top.is_some_and(|t| z < t - EPS) && !spans.is_empty();
                // Below the tab top, each stretch is entered beside a tab, whose top is the
                // highest material under the tool there.
                let one = [(whole.clone(), whole_rooms)];
                let (tracks, material_top) = if below_tabs {
                    (&stretches[..], prev.max(tab_top.unwrap_or(prev)))
                } else {
                    (&one[..], prev)
                };
                for (track, (lead_room, line_room)) in tracks {
                    let (points, bends) = track.lift(z);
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
                prev = z;
            }
        }
        Ok(Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: true,
            },
            diagnostics,
        })
    }
}
