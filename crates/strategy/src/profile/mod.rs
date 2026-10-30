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
//! Arcs are replaced by straight edges within `LINEARIZE_TOL` until `Chain` can carry arcs to
//! the post (a shared change, roadmap "Open"; the posts write IR arcs since M1.13): chords where the remaining material is outside the
//! arc, tangent polygons where it is inside, so the path never moves towards that material. A loop's levels form one group (depth first), so linking orders
//! the loops. Linking enters each level at the loop's start (plunge, or a ramp along the loop;
//! a helix has no room on the wall).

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
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_job::CutDirection;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
use pathcraft_job::Tabs;

/// Arcs become chords within this distance (mm), the arc tolerance of the safe common subset.
pub const LINEARIZE_TOL: f64 = 0.002;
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

/// A loop or open curve as points, closed loops repeating their first point at the end.
struct Path {
    points: Vec<Vec2>,
    closed: bool,
}

impl Path {
    /// `avoid`: the side of travel where the material that remains lies; arcs bending towards
    /// it are linearised outwards, so the chords never cut into it.
    fn from(
        p: &Polyline,
        reverse: bool,
        avoid: Option<Side>,
        budget: &mut usize,
    ) -> Result<Path, String> {
        let pl = if reverse { p.reversed() } else { p.clone() };
        let mut points = pl
            .linearize_avoiding(LINEARIZE_TOL, *budget, avoid)
            .map_err(|e| e.to_string())?;
        if pl.is_closed() {
            // Start in the middle of the longest edge, not on a corner: an entry, a ramp or a
            // lead arc there has room on both sides.
            let n = points.len();
            let longest = (0..n)
                .max_by(|&i, &j| {
                    let len = |k: usize| match (points.get(k), points.get((k + 1) % n)) {
                        (Some(a), Some(b)) => (*b - *a).length(),
                        _ => 0.0,
                    };
                    len(i).total_cmp(&len(j)).then(j.cmp(&i))
                })
                .unwrap_or(0);
            if let (Some(&a), Some(&b)) = (points.get(longest), points.get((longest + 1) % n)) {
                let mid = (a + b) * 0.5;
                let mut rotated = Vec::with_capacity(n + 2);
                rotated.push(mid);
                for k in 1..=n {
                    if let Some(&q) = points.get((longest + k) % n) {
                        rotated.push(q);
                    }
                }
                rotated.push(mid);
                points = rotated;
            }
        }
        *budget = budget.saturating_sub(points.len());
        Ok(Path {
            points,
            closed: pl.is_closed(),
        })
    }

    /// Cumulative length at every point.
    fn lengths(&self) -> Vec<f64> {
        let mut acc = 0.0;
        let mut out = Vec::with_capacity(self.points.len());
        let mut prev = self.points.first().copied();
        for p in &self.points {
            if let Some(q) = prev {
                acc += (*p - q).length();
            }
            out.push(acc);
            prev = Some(*p);
        }
        out
    }

    /// The points between arc lengths `s0 < s1`, which may run past the end of a closed loop
    /// (it wraps), with interpolated end points.
    fn between(&self, cum: &[f64], s0: f64, s1: f64) -> Vec<Vec2> {
        let total = cum.last().copied().unwrap_or(0.0);
        let at = |s: f64| -> Vec2 {
            let s = if self.closed && total > 0.0 {
                s.rem_euclid(total)
            } else {
                s.clamp(0.0, total)
            };
            let k = cum.partition_point(|&c| c < s).max(1);
            let (Some(&c0), Some(&c1), Some(&p0), Some(&p1)) = (
                cum.get(k - 1),
                cum.get(k),
                self.points.get(k - 1),
                self.points.get(k),
            ) else {
                return self.points.last().copied().unwrap_or(Vec2::ZERO);
            };
            let t = if c1 > c0 { (s - c0) / (c1 - c0) } else { 0.0 };
            p0 + (p1 - p0) * t
        };
        // A stretch covers less than one full turn, so two passes over the vertices suffice.
        let mut out = vec![at(s0)];
        let push = |out: &mut Vec<Vec2>, p: Vec2| {
            if out.last().is_none_or(|q| (*q - p).length() > EPS) {
                out.push(p);
            }
        };
        let passes = if self.closed { 2 } else { 1 };
        for w in 0..passes {
            for (&c, &p) in cum.iter().zip(&self.points) {
                let sc = c + w as f64 * total;
                if sc > s0 + EPS && sc < s1 - EPS {
                    push(&mut out, p);
                }
            }
        }
        push(&mut out, at(s1));
        out
    }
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
        let mut paths: Vec<Path> = Vec::new();
        // The tool-centre areas the paths bound (for measuring room for leads).
        let mut sets: Vec<Region> = Vec::new();
        let climb = self.direction == CutDirection::Climb;
        // Climb keeps the remaining material on the right of the travel, conventional on the left.
        let keep = Some(if climb { Side::Right } else { Side::Left });
        match self.side {
            ProfileSide::Outside | ProfileSide::Inside => {
                let regions = planar::selected_regions(ctx, &ctx.select)?;
                let off = d / 2.0 + h.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN;
                let outside = self.side == ProfileSide::Outside;
                for (ri, r) in regions.iter().enumerate() {
                    let grown = r
                        .offset(if outside { off } else { -off }, OffsetLimits::default())
                        .map_err(|e| {
                            StrategyError::new(
                                code::INVALID_VALUE,
                                format!("{op}/geometry"),
                                format!("region {ri}: {e}"),
                            )
                        })?;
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
                    // Corners the round tool cannot follow: inside, the region's convex corners
                    // keep material; outside, its inside corners do.
                    let a = h.allowance_xy.unwrap_or(0.0);
                    let geo = |e: pathcraft_geom::GeomError| {
                        StrategyError::new(
                            code::INVALID_VALUE,
                            format!("{op}/geometry"),
                            format!("region {ri}: {e}"),
                        )
                    };
                    let target = if a > 0.0 {
                        r.offset(if outside { a } else { -a }, OffsetLimits::default())
                            .map_err(geo)?
                    } else {
                        vec![r.clone()]
                    };
                    let rad = d / 2.0;
                    let left = if grown.is_empty() {
                        vec![] // already reported as too narrow
                    } else if outside {
                        rest::pieces(&rest::closing(&target, rad).map_err(geo)?, &target, rad)
                    } else {
                        rest::pieces(&target, &rest::opening(&target, rad).map_err(geo)?, rad)
                    };
                    diagnostics.extend(rest::report(
                        &left,
                        &format!("{op}/geometry"),
                        &format!(
                            "of material at region {ri} the tool cannot reach, left on the part"
                        ),
                    ));
                    // Boundaries have the region on their left. Climb keeps the remaining
                    // material on the right: for `outside` that is the region (reverse), for
                    // `inside` it is the surrounding material (keep).
                    let reverse = outside == climb;
                    sets.extend(grown.iter().cloned());
                    for g in &grown {
                        for b in std::iter::once(g.outer()).chain(g.holes()) {
                            paths
                                .push(Path::from(b, reverse, keep, &mut budget).map_err(too_many)?);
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
                    paths.push(Path::from(c, reverse, None, &mut budget).map_err(too_many)?);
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
            paths
                .iter()
                .flat_map(|p| {
                    p.points
                        .windows(2)
                        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
                })
                .collect()
        } else {
            vec![]
        };
        let outside = self.side == ProfileSide::Outside;
        let rooms = |pts: &[Vec3]| -> [f64; 2] {
            let Some(side) = waste else { return [0.0, 0.0] };
            if edges.is_empty() {
                return [0.0, 0.0];
            }
            let at = |p: Vec3, q: Vec3| {
                lead_room(p.xy(), q.xy() - p.xy(), side, &edges, &|c| {
                    let inside = sets.iter().any(|r| r.contains(c));
                    if outside { !inside } else { inside }
                })
            };
            match (pts.first(), pts.get(1), pts.len()) {
                (Some(&a), Some(&b), n) if n >= 2 => {
                    let (Some(&y), Some(&z)) = (pts.get(n - 2), pts.get(n - 1)) else {
                        return [0.0, 0.0];
                    };
                    // The lead-out leaves along the last move: measured looking back.
                    [at(a, b), at(z, z + (z - y))]
                }
                _ => [0.0, 0.0],
            }
        };
        let line_rooms = |pts: &[Vec3]| -> [f64; 2] {
            if waste.is_none() || edges.is_empty() {
                return [0.0, 0.0];
            }
            let at = |p: Vec3, away: Vec2| {
                line_room(p.xy(), away, &edges, &|c| {
                    let inside = sets.iter().any(|r| r.contains(c));
                    if outside { !inside } else { inside }
                })
            };
            let n = pts.len();
            match (
                pts.first(),
                pts.get(1),
                n.checked_sub(2).and_then(|i| pts.get(i)),
                pts.last(),
            ) {
                (Some(&a), Some(&b), Some(&y), Some(&z)) if n >= 2 => {
                    [at(a, a.xy() - b.xy()), at(z, z.xy() - y.xy())]
                }
                _ => [0.0, 0.0],
            }
        };

        let mut chains = Vec::new();
        for (gi, path) in paths.iter().enumerate() {
            let cum = path.lengths();
            let total = cum.last().copied().unwrap_or(0.0);
            // Tab spans along the loop: centred at (k + ½)·L/n, `width` long.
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
            let mut prev = ctx.stock.max.z.max(top);
            for &z in &levels {
                let lift = |p: Vec2| Vec3::new(p.x, p.y, z);
                let below_tabs = tab_top.is_some_and(|t| z < t - EPS) && !spans.is_empty();
                if !below_tabs {
                    let points: Vec<Vec3> = path.points.iter().map(|&p| lift(p)).collect();
                    let lead_room = rooms(&points);
                    let line_room = line_rooms(&points);
                    chains.push(Chain {
                        points,
                        material_top: prev,
                        enters_material: true,
                        dwell: None,
                        group: gi,
                        entry_room: 0.0,
                        waste,
                        lead_room,
                        line_room,
                    });
                } else {
                    // Cut between the tabs; each stretch is entered beside a tab, whose top is
                    // the highest material under the tool there.
                    let entry_top = prev.max(tab_top.unwrap_or(prev));
                    for k in 0..spans.len() {
                        let (Some(&(_, s0)), Some(&(next, _))) =
                            (spans.get(k), spans.get((k + 1) % spans.len()))
                        else {
                            continue;
                        };
                        let s1 = if k + 1 == spans.len() {
                            next + total
                        } else {
                            next
                        };
                        let points: Vec<Vec3> =
                            path.between(&cum, s0, s1).into_iter().map(lift).collect();
                        let lead_room = rooms(&points);
                        let line_room = line_rooms(&points);
                        chains.push(Chain {
                            points,
                            material_top: entry_top,
                            enters_material: true,
                            dwell: None,
                            group: gi,
                            entry_room: 0.0,
                            waste,
                            lead_room,
                            line_room,
                        });
                    }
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
