//! Profile: cut along the outline of 2D regions, outside or inside them, or on curves.
//!
//! Source: no published algorithm beyond the offset (`geom::offset`, Liu et al. 2007): the tool
//! centre runs on the regions offset by the tool radius plus `allowance_xy`, outwards for
//! `outside` and inwards for `inside`; with `on` it follows the curves themselves. Climb milling
//! with a clockwise spindle keeps the material that remains on the right of the travel
//! (machining handbooks, e.g. Oberg et al., "Machinery's Handbook", milling: climb versus
//! conventional). Levels are spread evenly from the top to the bottom, as in facing; tabs are
//! uncut spans of the lowest levels, spaced evenly along each loop.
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
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_job::CutDirection;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
use pathcraft_job::Tabs;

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

/// The area the centre of the tool of diameter `d` stays out of when it cuts around `regions`:
/// the union of the regions each grown by the tool radius, `allowance_xy` and the wall margin.
/// Its boundaries are the paths of an outside profile, so no path runs closer than that to any
/// region: regions closer together than the tool are cut around together.
///
/// Growing keeps a region in one piece, so the union has fewer regions than `regions` exactly
/// when two grown regions meet. Otherwise it is the regions grown one by one, in their order.
pub(crate) fn outside_area(
    ctx: &Context,
    regions: &[Region],
    d: f64,
) -> Result<Vec<Region>, StrategyError> {
    let mut each = Vec::new();
    for (ri, r) in regions.iter().enumerate() {
        each.extend(centre_area(ctx, r, ri, true, d)?);
    }
    let off = d / 2.0 + ctx.heights.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN;
    let union = rest::grow(regions, off).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/geometry", ctx.op_pointer),
            format!("regions: {e}"),
        )
    })?;
    Ok(if union.len() < each.len() {
        union
    } else {
        each
    })
}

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
        let climb = self.direction == CutDirection::Climb;
        // Climb keeps the remaining material on the right of the travel, conventional on the left.
        let keep = Some(if climb { Side::Right } else { Side::Left });
        match self.side {
            ProfileSide::Outside => {
                let regions = planar::selected_regions(ctx, &ctx.select)?;
                let geo = |e: pathcraft_geom::GeomError| {
                    StrategyError::new(
                        code::INVALID_VALUE,
                        format!("{op}/geometry"),
                        format!("regions: {e}"),
                    )
                };
                let grown = outside_area(ctx, &regions, d)?;
                // What the round tool leaves when it works around the regions: their inside
                // corners, the holes it does not fit into and the gaps between regions it
                // cannot pass. The tool centre stays out of `grown`, so the tool, which reaches
                // the radius and the wall margin from its path, leaves `grown` shrunk by them
                // (the closing of the regions together, `rest`): the leftover is that less
                // the regions (with their allowance). It is taken from the very area the paths
                // bound, so what no path passes is always reported.
                let a = h.allowance_xy.unwrap_or(0.0);
                let target = if a > 0.0 {
                    rest::grow(&regions, a).map_err(geo)?
                } else {
                    regions
                };
                let mut closed = Vec::new();
                for g in &grown {
                    closed.extend(
                        g.offset(-(d / 2.0 + crate::WALL_MARGIN), OffsetLimits::default())
                            .map_err(geo)?,
                    );
                }
                let left = rest::exact_pieces(&closed, &target).map_err(geo)?;
                diagnostics.extend(rest::report(
                    &left,
                    &format!("{op}/geometry"),
                    "of material the tool cannot reach, left on the part",
                ));
                // Boundaries have the area on their left. Climb keeps the remaining material
                // (the regions) on the right: reverse.
                for g in &grown {
                    for b in std::iter::once(g.outer()).chain(g.holes()) {
                        paths.push(traced(b, climb, keep, &mut budget).map_err(too_many)?);
                    }
                }
                sets = grown;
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
                        }
                    }
                }
            }
            ProfileSide::On => {
                for (_, c) in planar::selected_curves(ctx, &ctx.select)? {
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

        let mut chains = Vec::new();
        for (gi, path) in paths.iter().enumerate() {
            let total = path.length();
            // Tab spans along the linearised loop (the reference's, D47): centred at
            // (k + ½)·L/n, `width` long.
            let spans: Vec<(f64, f64)> = match (&self.tabs, path.closed) {
                (Some(t), true) => {
                    let n = t.count.max(1) as f64;
                    if t.width >= total / n {
                        return err(
                            code::INVALID_VALUE,
                            "/kind/profile/tabs/width",
                            format!(
                                "{} tabs {} mm wide do not fit on a loop {total:.3} mm long",
                                t.count, t.width
                            ),
                        );
                    }
                    (0..t.count)
                        .map(|k| {
                            let c = (k as f64 + 0.5) * total / n;
                            (c - t.width / 2.0, c + t.width / 2.0)
                        })
                        .collect()
                }
                _ => vec![],
            };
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
