//! Pocket: clear the inside of 2D regions, islands left standing, down to the bottom.
//!
//! Source: offset (contour-parallel) pocketing and direction-parallel (zigzag) pocketing as
//! surveyed in M. Held, "On the Computational Geometry of Pocket Machining", LNCS 500, Springer
//! 1991, ch. 1–2. The tool centre stays in the region shrunk by the tool radius plus
//! `allowance_xy` (the "zone", via `geom::Region::offset`). Offset rings are the zone shrunk
//! again by k·stepover; a ring is linked to the next ring out by a straight move to its nearest
//! point, which stays in the zone because the distance to the boundary never drops below the
//! next ring's along the shortest path to it. Zigzag cuts scan lines across the zone and
//! finishes with the zone's boundary. Two neighbouring lines are joined by a straight connector
//! when it stays inside the zone; their ends lie on the zone's edges, so where the straight
//! connector does not hold (it runs along an edge, or would cut into an island) they are joined
//! along the ring both ends lie on, the shorter way, if that is at most [`MAX_DETOUR`]
//! stepovers longer than the straight connector; else the zigzag ends there (a long way round,
//! such as across the gap between two prongs, is a new piece).
//! A join runs along the uncut strip between two lines, so it engages up to about a half-slot
//! (101–130° in an adversarial review of 100 shapes), never a full slot.
//!
//! **One chain per level where the cut allows** (`join`). A level's open pieces (zigzag pieces,
//! offset spirals) continue one chain wherever the tool reaches the next through what the chain
//! has cut: a move inside the zone every point of which lies within the stepover of the chain's
//! own moves. The finishing rings follow every open piece, as before: they continue the last
//! chain where it reaches them, or go into a chain as a detour where the chain has cut round
//! them. What no join reaches starts a chain of its own, with its entry.
//!
//! The rings keep their arcs (`track`); they are measured (nearest points, crossings, rooms) on
//! their straight edges that never leave the zone (`linearize_avoiding`), and a ring entered
//! inside an arc follows those edges to the arc's circle. Every link and connector is checked
//! against the zone's edges; one
//! that would cross them ends the chain instead. Each chain records how far its start is from
//! the zone's edges, the room a helix entry may use (linking, M1.11). With a helix entry, a path
//! that starts with less room than the helix needs (zigzag passes start on the zone's edge) gets
//! an entry point in front: the nearest point of a grid over the zone with the room that a
//! straight move inside the zone reaches; a closed ring is first turned to start where that
//! point is nearest.
//!
//! **Feed modulation** (`feed_modulation`, off by default). The paths stay as they are; each
//! chain gets a feed scale per move from its engagement at equal maximum chip load with the
//! stepover's (`strategy::feed`, Bae et al. 2003). A level's chains are measured in their
//! order, each removing what it cuts (`engagement::along_removing`), on the material of the
//! level's layer inside the region: the in-process material's section just above the level
//! when the context has it (a tool removes everything above its tip within its radius, so the
//! section at the bottom of a layer holds the material of the whole layer), else the stock's
//! outline. Regions are disjoint and each tool sweep stays inside its
//! region, so the order in which linking takes the regions changes nothing. Where a bound of
//! the scale binds, a `feed_scale_bound` diagnostic gives the count and the first move.
//! A rest pocket's passes are measured the same way: the section above a level is the material
//! the setup's earlier operations left there (this operation's own higher levels never cut at
//! that height), so a pass over the corner a larger tool left slows down, and one that runs
//! through what was cleared already runs at the most feed modulation allows.
//!
//! With `rest`, each level clears only what the setup's earlier operations left inside the
//! regions, with the same passes over the tool-centre area that reaches it (`leftover`). A pass
//! is opened where its tool misses the material: it starts and ends in air beside the leftover
//! and drops the stretch that cuts nothing, such as the arc that closes a corner's ring
//! (`leftover::open`). A helix entry is added only to the passes still entering from above. Each
//! piece of that area is cut down through its levels before the next wherever every piece meets
//! the material level order would leave it (`order`); feed modulation then measures each level's
//! chains on that level's own material, in the order they are cut.
//!
//! **Keep-down links** (`retract: keep_down`, `pocket_links`). After the last chain that cuts an
//! area at a level (the region's zone; for a rest pocket, a piece's tool-centre area), the pocket
//! offers a link onto the next chain of the same region when that one starts at a lower level:
//! across at the level's depth to above its first point, then straight down to it. The way across
//! stays inside the area (`Area::holds`, on its boundaries traced inside it), which that level
//! has just cut entirely, every point of the area within the tool's reach from the tip up; so the
//! tool crosses no island and no wall. Chains of one level get no link: the level's own joins
//! (`join`) took every way between them through cut area. The descent replaces the next chain's
//! plunge and runs at its feed;
//! linking refuses it where the entry is a ramp or a helix (steeper than the entry allows) or the
//! ends lie farther apart than its budget, and the tool retracts as before.
//!
//! **Cleared levels** (`Cleared`). Without `rest`, a region's top levels that hold no material
//! within the tool's reach are skipped (`cleared_levels`, an info naming them; `nothing_to_cut`,
//! a warning, when every level of every region goes). The reach is the region's opening by the
//! tool radius, which holds every disc of the tool at the level. Level z is skipped when the
//! in-process material's section just above z (as feed modulation reads it) meets the reach
//! nowhere: the model holds at least the true material (every approximation removes less than
//! the tool did), each cut removes everything above its tip within its radius and the stock is
//! a box, so the section only shrinks upwards and holds every point of the material at or above
//! z; a level cuts only material above it within the reach, so it would cut nothing. The first
//! level with material ends the skipping (every level below has material too), its chains enter
//! from the last skipped level, and it cuts at most a step-down. Any piece of material counts,
//! however thin: no opening, no crumb filter. Only levels at or above the deepest tip of the
//! earlier cuts are read, and only the earlier moves that come near the regions (a move left
//! out removes less, so the material holds more). Past [`MAX_CLEARED_MOVES`] of them (after a
//! large 3D operation) no level is checked (an info). Nothing is skipped after an earlier tool with a shank narrower than
//! its cutter (the model takes the cutter's radius above the flutes) or when a section cannot
//! be read (an info each).

mod faces;
mod join;
#[cfg(test)]
mod join_tests;
mod leftover;
mod order;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod tests;

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Link;
use crate::Plan;
use crate::Severity;
use crate::Strategy;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::facing::DEFAULT_STEP_DOWN;
use crate::feed;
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
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::CutDirection;
use pathcraft_job::Pocket;
use pathcraft_job::PocketPattern;
use std::rc::Rc;

/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = 10_000;
pub const MAX_RINGS: usize = 100_000;
pub const MAX_LINES: usize = 100_000;
pub const MAX_POINTS: usize = 5_000_000;

const EPS: f64 = 1e-9;

/// A closed path of the tool centre, starting on its first vertex.
#[derive(Debug, Clone)]
struct Ring {
    depth: usize,
    path: Traced,
}

fn ring(p: &Polyline, reverse: bool, budget: &mut usize) -> Result<Traced, String> {
    let pl = if reverse { p.reversed() } else { p.clone() };
    // The zone is on the left of its boundaries; its walls and islands on the right.
    let avoid = if reverse { Side::Left } else { Side::Right };
    Traced::new(&pl, Some(avoid), false, budget)
}

/// Whether segments `ab` and `cd` cross at a point that is not an end of `ab`.
fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let r = b - a;
    let s = d - c;
    let den = r.cross(s);
    if den.abs() <= EPS * r.length() * s.length() {
        return false; // parallel: never a crossing for these short links
    }
    let t = (c - a).cross(s) / den;
    let u = (c - a).cross(r) / den;
    t > 1e-7 && t < 1.0 - 1e-7 && (-1e-12..=1.0 + 1e-12).contains(&u)
}

/// The zone's edges, for crossing checks.
struct Edges(Vec<(Vec2, Vec2)>);

impl Edges {
    fn blocks(&self, a: Vec2, b: Vec2) -> bool {
        self.0.iter().any(|&(c, d)| crosses(a, b, c, d))
    }

    /// Distance from `p` to the nearest edge.
    fn room(&self, p: Vec2) -> f64 {
        self.0
            .iter()
            .map(|&(a, b)| seg_dist(p, a, b))
            .fold(f64::INFINITY, f64::min)
    }
}

/// Most grid points sampled when looking for a helix entry point.
const MAX_ENTRY_SAMPLES: usize = 40_000;

/// Points of the zone at least `need` from its edges, on a grid (spacing a quarter of `need`,
/// coarser for large zones): the candidate helix entry points.
fn roomy_points(zone: &[Region], edges: &Edges, need: f64) -> Vec<Vec2> {
    let Some(bb) = zone
        .iter()
        .map(Region::bbox)
        .reduce(pathcraft_geom::Aabb2::union)
    else {
        return Vec::new();
    };
    let size = bb.size();
    let area = (size.x * size.y).max(0.0);
    let step = (need / 4.0).max((area / MAX_ENTRY_SAMPLES as f64).sqrt());
    if !(step.is_finite() && step > 0.0) {
        return Vec::new();
    }
    let nx = ((size.x / step).floor() as usize).saturating_add(1);
    let ny = ((size.y / step).floor() as usize).saturating_add(1);
    let mut out = Vec::new();
    for i in 0..nx {
        for j in 0..ny {
            let q = bb.min + Vec2::new(step * i as f64, step * j as f64);
            if zone.iter().any(|z| z.contains(q)) && edges.room(q) >= need {
                out.push(q);
            }
        }
    }
    out
}

/// The candidate nearest to `start` that a straight move inside the zone reaches, with its
/// distance.
fn entry_point(candidates: &[Vec2], edges: &Edges, start: Vec2) -> Option<(f64, Vec2)> {
    let mut by_distance: Vec<(f64, Vec2)> = candidates
        .iter()
        .map(|&q| ((q - start).length(), q))
        .collect();
    by_distance.sort_by(|a, b| a.0.total_cmp(&b.0));
    by_distance
        .into_iter()
        .find(|&(_, q)| !edges.blocks(q, start))
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// Nearest point to `p` on the closed path `pts`: (distance, segment index, point).
fn nearest(pts: &[Vec2], p: Vec2) -> Option<(f64, usize, Vec2)> {
    let mut best: Option<(f64, usize, Vec2)> = None;
    for (i, w) in pts.windows(2).enumerate() {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
            continue;
        };
        let d = b - a;
        let dd = d.dot(d);
        let t = if dd > 0.0 {
            ((p - a).dot(d) / dd).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = a + d * t;
        let dist = (q - p).length();
        if best.is_none_or(|(bd, _, _)| dist < bd) {
            best = Some((dist, i, q));
        }
    }
    best
}

impl Strategy for Pocket {
    fn plan(&self, ctx: &Context) -> Result<Plan, StrategyError> {
        let op = ctx.op_pointer.as_str();
        // A clearing pocket takes its regions, floor and allowance from the V-carving it
        // serves (`clears`, D79): the engine resolves the link before planning. One that reaches
        // the strategy unresolved is refused, never planned from its own (unset) values.
        if self.clears.is_some() {
            return Err(StrategyError::new(
                crate::code::UNSUPPORTED,
                format!("{op}/kind/pocket/clears"),
                "a clearing pocket is planned through its link to the V-carving (job.run); the \
                 strategy alone cannot resolve it",
            ));
        }
        let axis = fixed_axis(&ctx.tool_axis, op)?;
        let d = flat_end_mill(ctx, "pocket")?;
        let err = |code, field: &str, msg: String| {
            Err(StrategyError::new(code, format!("{op}{field}"), msg))
        };
        let h = ctx.heights;
        let top = h.top.unwrap_or(ctx.stock.max.z);
        // Picked faces of a 3D part give the regions and the floor (M2j.4, `faces`).
        let from_faces = match ctx.select {
            pathcraft_job::Selection::Faces(_) => Some(faces::read(ctx)?),
            _ => None,
        };
        let Some(bottom) = h.bottom.or(from_faces.as_ref().map(|f| f.floor)) else {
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
        let flute_note =
            crate::flute_depth(ctx, "the pocket", top - bottom, crate::Walls::Vertical)?;
        let step = h.step_down.unwrap_or(DEFAULT_STEP_DOWN * d);
        let n = ((top - bottom) / step - EPS).ceil().max(1.0);
        if !(n.is_finite() && n <= MAX_LEVELS as f64) {
            return err(
                code::TOO_LARGE,
                "/heights/step_down",
                format!("more than {MAX_LEVELS} levels"),
            );
        }
        let n = n as usize;
        let levels: Vec<f64> = (1..=n)
            .map(|k| {
                if k == n {
                    bottom
                } else {
                    top - (top - bottom) * (k as f64 / n as f64)
                }
            })
            .collect();
        let over = self.stepover * d;
        let base = centre_inset(ctx, d);
        // Climb keeps the walls on the right: zone boundaries in their own direction (zone
        // on the left); conventional reverses them.
        let reverse = self.direction == CutDirection::Conventional;

        // Rest machining reads the material the earlier operations left, at every level.
        let sections = if self.rest {
            Some(rest_sections(ctx, axis, &levels)?)
        } else {
            None
        };
        // The model takes every earlier cutter's full radius above its tip, which a necked
        // tool's shank does not cut: its sections could miss material, so no air is claimed.
        let open_in_air = ctx.material.as_deref().is_some_and(|m| {
            m.cuts()
                .iter()
                .all(|c| c.tool.shank_d >= c.tool.effective_diameter())
        });

        let mut diagnostics = Vec::new();
        let regions = match from_faces {
            Some(f) => {
                diagnostics.extend(faces::bottom_note(ctx, f.floor)?);
                diagnostics.extend(f.diagnostics);
                f.regions
            }
            None => planar::selected_regions(ctx, &ctx.select)?,
        };
        diagnostics.extend(flute_note);
        // A plain pocket skips the top levels the setup's earlier operations cleared.
        let mut cleared = match regions
            .iter()
            .map(Region::bbox)
            .reduce(pathcraft_geom::Aabb2::union)
        {
            Some(near) if !self.rest => Cleared::new(ctx, axis, &levels, near, &mut diagnostics),
            _ => None,
        };
        let mut regions_cleared = 0usize;
        let mut chains = Vec::new();
        // Under `keep_down`: per chain, the area it leaves cut at its level and whether it is
        // the last chain to cut there (module note, keep-down links).
        let mut areas: Vec<Area> = Vec::new();
        let mut cuts: Vec<Cuts> = Vec::new();
        let mut crumbs: Vec<(f64, Vec2, f64)> = Vec::new();
        let mut budget = MAX_POINTS;
        let mut tally = Tally::default();
        let geo = |e: String| StrategyError::new(code::INVALID_VALUE, format!("{op}/geometry"), e);
        let big = |e: String| StrategyError::new(code::TOO_LARGE, format!("{op}/geometry"), e);
        for (ri, region) in regions.iter().enumerate() {
            let Some(zone) = zone(ctx, region, ri, base, d, &mut diagnostics)? else {
                continue;
            };
            // What the round tool cannot reach: the region (less the allowance) minus the zone
            // grown back by the radius.
            let allowance = h.allowance_xy.unwrap_or(0.0);
            let target = if allowance > 0.0 {
                region
                    .offset(-allowance, OffsetLimits::default())
                    .map_err(|e| geo(format!("region {ri}: {e}")))?
            } else {
                vec![region.clone()]
            };
            let reached =
                rest::opening(&target, d / 2.0).map_err(|e| geo(format!("region {ri}: {e}")))?;
            let left = rest::pieces(&target, &reached, d / 2.0, &ctx.cancel)
                .map_err(|_| crate::cancelled(op))?;
            diagnostics.extend(rest::report(
                &left,
                bottom,
                &format!("{op}/geometry"),
                &format!("of region {ri} the tool cannot reach, left uncut"),
            ));
            let clearing = Clearing {
                base,
                over,
                pattern: self.pattern,
                angle: self.angle,
                reverse,
                helix_r: ctx.helix_r,
                join: true,
            };
            let clear_err = |e| match e {
                ClearError::Geom(e) => geo(format!("region {ri}: {e}")),
                ClearError::TooLarge(e) => big(e),
                ClearError::Cancelled => crate::cancelled(op),
            };
            let modulation = Modulation {
                radius: d / 2.0,
                stepover: self.stepover,
                max_samples: MAX_FEED_SAMPLES,
            };
            if let Some(sections) = &sections {
                let first = chains.len();
                let level_of = rest_chains(
                    &RestRegion {
                        ri,
                        target: &target,
                        zone: &zone,
                        r: d / 2.0,
                        overlap: leftover::overlap(d),
                        top: ctx.stock.max.z.max(top),
                        clearing,
                        open: open_in_air,
                        cancel: &ctx.cancel,
                    },
                    &levels,
                    sections,
                    &mut budget,
                    &mut chains,
                    &mut crumbs,
                    ctx.keep_down.then_some((&mut areas, &mut cuts)),
                )
                .map_err(|e| match e {
                    RestError::Geom(e) => geo(format!("region {ri}: rest machining: {e}")),
                    RestError::Clear(e) => clear_err(e),
                })?;
                if self.feed_modulation
                    && let Some(region_chains) = chains.get_mut(first..)
                {
                    modulate_region(
                        ctx,
                        axis,
                        region,
                        &levels,
                        &level_of,
                        region_chains,
                        &modulation,
                        &mut tally,
                    )?;
                }
                continue;
            }
            let skip = match cleared.as_mut() {
                Some(c) => c.skipped(ctx, &reached, &levels, ri, &mut diagnostics)?,
                None => 0,
            };
            if skip == levels.len() {
                regions_cleared += 1;
                continue;
            }
            let paths =
                clear(region, &zone, &clearing, &mut budget, &ctx.cancel).map_err(clear_err)?;
            // No material stands above a skipped level within the tool's reach (module note).
            let mut prev = match skip.checked_sub(1).and_then(|k| levels.get(k)) {
                Some(&z) => z,
                None => ctx.stock.max.z.max(top),
            };
            let first = chains.len();
            let area = if ctx.keep_down {
                areas.push(Area::new(&zone, &mut budget).map_err(big)?);
                Some(areas.len() - 1)
            } else {
                None
            };
            for &z in levels.get(skip..).unwrap_or_default() {
                for (j, (p, room)) in paths.iter().enumerate() {
                    let room = *room;
                    if ctx.keep_down {
                        cuts.push(area.map(|a| (a, j + 1 == paths.len())));
                    }
                    let (points, bends) = p.lift(z);
                    chains.push(Chain {
                        points,
                        bends,
                        material_top: prev,
                        enters_material: true,
                        dwell: None,
                        group: ri,
                        entry_room: if room.is_finite() { room } else { 0.0 },
                        waste: None,
                        lead_room: [0.0, 0.0],
                        line_room: [0.0, 0.0],
                        feed_scale: Vec::new(),
                        power: Vec::new(),
                    });
                }
                prev = z;
            }
            if self.feed_modulation
                && let Some(region_chains) = chains.get_mut(first..)
            {
                modulate_region(
                    ctx,
                    axis,
                    region,
                    &levels,
                    &(skip..levels.len())
                        .flat_map(|k| std::iter::repeat_n(k, paths.len()))
                        .collect::<Vec<_>>(),
                    region_chains,
                    &modulation,
                    &mut tally,
                )?;
            }
        }
        diagnostics.extend(tally.diagnostics(op));
        if self.rest {
            diagnostics.extend(crumb_note(&crumbs, op));
            if chains.is_empty() {
                // The earlier operations may well have left nothing this tool reaches.
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: code::NOTHING_TO_CUT,
                    pointer: format!("{op}/kind/pocket/rest"),
                    message: "the earlier operations of the setup left no material this pocket's \
                              tool reaches in its regions; it cuts nothing"
                        .to_owned(),
                    at: None,
                });
            }
        } else if chains.is_empty() && regions_cleared > 0 {
            // Not an error: the job is fine, the earlier operations did this pocket's work.
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::NOTHING_TO_CUT,
                pointer: format!("{op}/heights/bottom"),
                message: "the earlier operations of the setup already cleared this pocket's \
                          regions down to its bottom; it cuts nothing"
                    .to_owned(),
                at: None,
            });
        } else if chains.is_empty() {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry",
                "no region of the selection is wide enough for the tool".to_owned(),
            );
        }
        let links = if ctx.keep_down && cuts.len() == chains.len() {
            pocket_links(&chains, &cuts, &areas)
        } else {
            Vec::new()
        };
        Ok(Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: true,
                links,
            },
            diagnostics,
        })
    }
}

/// Per chain, for keep-down links: the area it leaves cut at its level (an index into the
/// areas) and whether it is the last chain to cut there.
type Cuts = Option<(usize, bool)>;

/// An area a level leaves cut, for keep-down links: the edges of its boundaries traced inside it
/// (chords of arcs that never leave it, as the rings are traced). A rest pocket's piece also
/// carries the material's section at its level and the tool radius (`air`): its passes start and
/// end in cleared space beside the piece (`leftover::open`), and a link may cross that space where
/// the tool keeps its radius clear of the material there.
struct Area {
    edges: Edges,
    air: Option<(Rc<leftover::Near>, f64)>,
}

impl Area {
    fn new(regions: &[Region], budget: &mut usize) -> Result<Area, String> {
        let mut edges = Vec::new();
        for r in regions {
            for b in std::iter::once(r.outer()).chain(r.holes()) {
                edges.extend(ring(b, false, budget)?.edges());
            }
        }
        Ok(Area {
            edges: Edges(edges),
            air: None,
        })
    }

    /// Whether `m` lies inside the traced boundaries (an even number of them to its right on a
    /// ray to +x is outside).
    fn inside(&self, m: Vec2) -> bool {
        let mut inside = false;
        for &(p, q) in &self.edges.0 {
            if (p.y > m.y) != (q.y > m.y) {
                let x = p.x + (m.y - p.y) / (q.y - p.y) * (q.x - p.x);
                if x > m.x {
                    inside = !inside;
                }
            }
        }
        inside
    }

    /// Whether the segment `a`–`b` stays in what is cut: inside the area (it crosses no edge,
    /// touching one at an end or running along one counts as inside, and its midpoint lies
    /// inside), or, with `air`, split where it crosses the area's edges, every stretch either
    /// inside the area or a move the tool makes in air (no material of the level's section
    /// within the tool radius of it, `leftover::Near::move_clear_of`). The section is the
    /// material before the level's rest passes, so material they remove still counts: a stretch
    /// is in air only where it would be before them.
    fn holds(&self, a: Vec2, b: Vec2) -> bool {
        if !self.edges.blocks(a, b) && self.inside((a + b) * 0.5) {
            return true;
        }
        let Some((air, r)) = &self.air else {
            return false;
        };
        let mut ts = vec![0.0, 1.0];
        let d = b - a;
        for &(c, e) in &self.edges.0 {
            let s = e - c;
            let den = d.cross(s);
            if den.abs() <= EPS * d.length() * s.length() {
                continue;
            }
            let t = (c - a).cross(s) / den;
            let u = (c - a).cross(d) / den;
            if t > 0.0 && t < 1.0 && (0.0..=1.0).contains(&u) {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.windows(2).all(|w| {
            let (Some(&t0), Some(&t1)) = (w.first(), w.get(1)) else {
                return true;
            };
            let (p, q) = (a + d * t0, a + d * t1);
            (t1 - t0 > 1e-9 && self.inside((p + q) * 0.5)) || air.move_clear_of(p, q, *r)
        })
    }
}

fn pocket_links(chains: &[Chain], cuts: &[Cuts], areas: &[Area]) -> Vec<Link> {
    let mut links = Vec::new();
    for (i, pair) in chains.windows(2).enumerate() {
        let (Some(c), Some(next)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        let Some(Some((a, true))) = cuts.get(i) else {
            continue;
        };
        let (Some(end), Some(&start), Some(area)) =
            (c.points.last(), next.points.first(), areas.get(*a))
        else {
            continue;
        };
        if c.group != next.group || start.z >= end.z - EPS {
            continue;
        }
        let (from, to) = (Vec2::new(end.x, end.y), Vec2::new(start.x, start.y));
        if !area.holds(from, to) {
            continue;
        }
        let mut points = Vec::with_capacity(2);
        if (to - from).length() > EPS {
            points.push(Vec3::new(start.x, start.y, end.z));
        }
        points.push(start);
        links.push(Link {
            after: i,
            exit: 0,
            points,
        });
    }
    links
}

/// The spacing of the engagement samples along a chain, as a share of the tool radius.
pub const FEED_SAMPLE_SPACING: f64 = 0.125;
/// The most engagement samples of one chain under feed modulation (`too_large` beyond).
pub const MAX_FEED_SAMPLES: usize = 1_000_000;
/// How far (mm) above a level its material is taken: just above the level, so that an earlier
/// cut down to the level itself counts as removed.
const LAYER_ABOVE: f64 = 1e-6;
/// The in-process material's section tolerance (mm) for feed modulation: it holds more
/// material than the true section by at most this, which only lowers feeds.
const SECTION_TOL: f64 = 0.01;

/// What feed modulation needs of the operation.
struct Modulation {
    /// The tool's effective radius (mm).
    radius: f64,
    /// The stepover as a fraction of the diameter (the nominal engagement).
    stepover: f64,
    /// The most engagement samples of one chain ([`MAX_FEED_SAMPLES`]; `too_large` beyond).
    max_samples: usize,
}

/// Where the bounds of the feed scale bound, over the whole operation.
#[derive(Default)]
struct Tally {
    /// Moves at the low and at the high bound, and the start of the first of each.
    at_min: (usize, Option<Vec3>),
    at_max: (usize, Option<Vec3>),
}

impl Tally {
    fn add(&mut self, s: &feed::Scales, chain: &Chain) {
        for (t, b) in [(&mut self.at_min, &s.at_min), (&mut self.at_max, &s.at_max)] {
            t.0 = t.0.saturating_add(b.moves);
            if t.1.is_none() {
                t.1 = b.first.and_then(|k| chain.points.get(k).copied());
            }
        }
    }

    fn diagnostics(&self, op: &str) -> Vec<Diagnostic> {
        let at = |p: Option<Vec3>| {
            p.map_or_else(String::new, |p| {
                let r = |x: f64| (x * 1000.0).round() / 1000.0;
                format!(", the first from ({}, {}, {})", r(p.x), r(p.y), r(p.z))
            })
        };
        let pointer = format!("{op}/kind/pocket/feed_modulation");
        let mut out = Vec::new();
        if self.at_min.0 > 0 {
            out.push(Diagnostic {
                severity: Severity::Warning,
                code: code::FEED_SCALE_BOUND,
                pointer: pointer.clone(),
                message: format!(
                    "feed modulation: {} moves engage so much that the nominal chip load would \
                     need less than {} times the cut feed; they run at {} times it and cut a \
                     larger chip{} (a larger stepover or a lower cut feed avoids it)",
                    self.at_min.0,
                    feed::MIN_SCALE,
                    feed::MIN_SCALE,
                    at(self.at_min.1)
                ),
                at: None,
            });
        }
        if self.at_max.0 > 0 {
            out.push(Diagnostic {
                severity: Severity::Info,
                code: code::FEED_SCALE_BOUND,
                pointer,
                message: format!(
                    "feed modulation: {} moves engage little or no material; they run at {} \
                     times the cut feed, the most feed modulation allows{}",
                    self.at_max.0,
                    feed::MAX_SCALE,
                    at(self.at_max.1)
                ),
                at: None,
            });
        }
        out
    }
}

/// Sets the feed scales of one region's chains, in their order: chain `i` cuts at level
/// `levels[level_of[i]]` (see the module note). Each level's layer is touched only by its own
/// chains (a chain removes material above its tip, and a higher level's tip never comes below
/// the layer), so each level keeps its own material, which every chain of the level updates in
/// turn; the levels' chains may come in any interleaving (a rest pocket cuts each piece
/// depth-first).
#[allow(clippy::too_many_arguments)]
fn modulate_region(
    ctx: &Context,
    axis: UnitVec3,
    region: &Region,
    levels: &[f64],
    level_of: &[usize],
    chains: &mut [Chain],
    m: &Modulation,
    tally: &mut Tally,
) -> Result<(), StrategyError> {
    let at = format!("{}/kind/pocket/feed_modulation", ctx.op_pointer);
    let fail = |e: feed::FeedError| StrategyError::new(e.code(), at.clone(), e.to_string());
    let nominal = feed::nominal_engagement(m.stepover).map_err(fail)?;
    let sampling = crate::engagement::Sampling {
        spacing: m.radius * FEED_SAMPLE_SPACING,
        max_samples: m.max_samples,
    };
    // Every chain must have a level (rule 2: a mismatch is a bug here, never a chain left at
    // the plain feed).
    if level_of.len() != chains.len() || level_of.iter().any(|&k| k >= levels.len()) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "internal error: {} chain levels (the highest {:?}) for {} chains on {} levels",
                level_of.len(),
                level_of.iter().max(),
                chains.len(),
                levels.len()
            ),
        ));
    }
    let mut materials: Vec<Option<Vec<Region>>> = vec![None; levels.len()];
    for (chain, &k) in chains.iter_mut().zip(level_of) {
        let (Some(slot), Some(&z)) = (materials.get_mut(k), levels.get(k)) else {
            continue;
        };
        let material = match slot.take() {
            Some(material) => material,
            None => material_at(ctx, axis, region, z, &at)?,
        };
        let (s, after) =
            feed::modulate(chain, axis, &material, m.radius, nominal, sampling).map_err(fail)?;
        tally.add(&s, chain);
        chain.feed_scale = s.scales;
        *slot = Some(after);
    }
    Ok(())
}

/// The most earlier moves near a plain pocket's regions that its check for cleared levels reads
/// (`Cleared`): a section of them takes about a second in a release build (about 0.7 ms per
/// move after a 3D finishing operation), and one is read per skipped level and one more.
pub const MAX_CLEARED_MOVES: usize = 1_500;

/// The top levels of a plain pocket that the setup's earlier operations cleared (see the module
/// note), read from the in-process material's sections just above the levels.
struct Cleared {
    /// The material from the earlier moves that come near the pocket's regions.
    material: crate::material::InProcess,
    axis: UnitVec3,
    /// How many top levels can have been cleared: those at or above the deepest tip of the
    /// earlier cuts. Below it the stock is whole at the level's height.
    candidates: usize,
    /// The section just above each candidate level, once read.
    sections: Vec<Option<Vec<Region>>>,
}

impl Cleared {
    /// `None` when no level can be skipped: no material model, no earlier move near the box
    /// `near` of the pocket's regions down to the top level, or an earlier tool with a shank
    /// narrower than its cutter (an info then).
    ///
    /// Only the earlier moves whose sweep can reach into `near` are kept (`near_moves`): a
    /// move left out removes less, so the material holds more and the skipping stays safe;
    /// inside `near` it is the same material. This bounds a section after a large 3D
    /// operation by the pocket's own area.
    fn new(
        ctx: &Context,
        axis: UnitVec3,
        levels: &[f64],
        near: pathcraft_geom::Aabb2,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Self> {
        let all = ctx.material.as_deref()?;
        let cuts: Vec<std::sync::Arc<crate::material::Cut>> = all
            .cuts()
            .iter()
            .filter_map(|c| near_moves(c, near).map(std::sync::Arc::new))
            .collect();
        let material = crate::material::InProcess::new(all.op_pointer(), all.stock(), cuts);
        // What the other index positions cut (D174) can have cleared any level.
        let carried = all.carried().filter(|c| c.is_cut());
        let material = match carried {
            Some(c) => material.with_carried(std::sync::Arc::clone(c)),
            None => material,
        };
        let deepest = if carried.is_some() {
            f64::NEG_INFINITY
        } else {
            material
                .cuts()
                .iter()
                .flat_map(|c| c.toolpath.chains.iter())
                .flat_map(|ch| ch.points.iter())
                .map(|p| p.z)
                .fold(f64::INFINITY, f64::min)
        };
        let candidates = levels
            .iter()
            .take_while(|&&z| z + LAYER_ABOVE >= deepest)
            .count();
        if candidates == 0 {
            return None;
        }
        // A section costs about its moves' count (a large 3D operation's union): past the
        // bound the check costs more than the air it saves, and every level is cut.
        let moves: usize = material
            .cuts()
            .iter()
            .flat_map(|c| c.toolpath.chains.iter())
            .map(|ch| ch.points.len().saturating_sub(1).max(1))
            .sum();
        if moves > MAX_CLEARED_MOVES {
            diagnostics.push(Diagnostic {
                severity: Severity::Info,
                code: code::CLEARED_LEVELS,
                pointer: format!("{}/heights", ctx.op_pointer),
                message: format!(
                    "every level is cut: {moves} moves of the earlier operations come near this \
                     pocket's regions, more than the {MAX_CLEARED_MOVES} the check for levels \
                     they cleared reads"
                ),
                at: None,
            });
            return None;
        }
        // The model takes every cutter's full radius above its tip, which a necked tool's
        // shank does not cut: its sections could miss material, so none is trusted to skip.
        if let Some(c) = material
            .cuts()
            .iter()
            .find(|c| c.tool.shank_d < c.tool.effective_diameter())
        {
            diagnostics.push(Diagnostic {
                severity: Severity::Info,
                code: code::CLEARED_LEVELS,
                pointer: format!("{}/heights", ctx.op_pointer),
                message: format!(
                    "every level is cut: the levels are not checked for what the earlier \
                     operations cleared, because tool T{} ({}) of {} has a shank narrower than \
                     its cutter",
                    c.tool.number, c.tool.name, c.op_pointer
                ),
                at: None,
            });
            return None;
        }
        Some(Cleared {
            material,
            axis,
            candidates,
            sections: vec![None; candidates],
        })
    }

    /// How many top levels of region `ri` hold no material within `reach`, the area the
    /// pocket's tool sweeps in the region (every disc of the tool lies in it). Any piece of
    /// material counts, however small. The first level with material ends the count: the
    /// sections only shrink upwards, so every level below it has material too. An info names
    /// the skipped levels. A section that cannot be read stops the skipping for the whole
    /// operation (an info, every level cut from then on); a cancel is an error.
    fn skipped(
        &mut self,
        ctx: &Context,
        reach: &[Region],
        levels: &[f64],
        ri: usize,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<usize, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let mut skip = 0;
        while skip < self.candidates {
            let Some(&z) = levels.get(skip) else {
                break;
            };
            crate::checkpoint(&ctx.cancel, op)?;
            match self.meets(skip, z, reach) {
                Ok(false) => skip += 1,
                Ok(true) => break,
                Err(e) if e.code == code::CANCELLED => return Err(e),
                Err(e) => {
                    self.candidates = 0;
                    diagnostics.push(Diagnostic {
                        severity: Severity::Info,
                        code: code::CLEARED_LEVELS,
                        pointer: format!("{op}/heights"),
                        message: format!(
                            "every level from region {ri} on is cut: the material the earlier \
                             operations left could not be read at z = {z:.3} ({})",
                            e.message
                        ),
                        at: None,
                    });
                    return Ok(0);
                }
            }
        }
        if skip > 0 {
            let heights: Vec<String> = levels
                .iter()
                .take(skip)
                .map(|z| format!("{z:.3}"))
                .collect();
            diagnostics.push(Diagnostic {
                severity: Severity::Info,
                code: code::CLEARED_LEVELS,
                pointer: format!("{op}/heights"),
                message: format!(
                    "region {ri}: {} of {} levels skipped (z = {}), which the earlier operations \
                     of the setup cleared within the tool's reach",
                    skip,
                    levels.len(),
                    heights.join(", ")
                ),
                at: None,
            });
        }
        Ok(skip)
    }

    /// Whether the material just above candidate level `k` (at `z`) meets `reach`.
    fn meets(&mut self, k: usize, z: f64, reach: &[Region]) -> Result<bool, StrategyError> {
        let at = self.material.op_pointer().to_owned();
        let geo = |e: pathcraft_geom::GeomError| {
            StrategyError::new(code::INVALID_VALUE, at.clone(), e.to_string())
        };
        let slot = self
            .sections
            .get_mut(k)
            .ok_or_else(|| StrategyError::new(code::INVALID_VALUE, at.clone(), "no level"))?;
        let section = match slot {
            Some(s) => s,
            None => slot.insert(self.material.regions_at(
                self.axis,
                z + LAYER_ABOVE,
                SECTION_TOL,
            )?),
        };
        if section.is_empty() {
            return Ok(false);
        }
        // The section ∩ the reach, as the section less what of it lies outside the reach.
        let outside =
            pathcraft_geom::difference(section, reach, OffsetLimits::default()).map_err(geo)?;
        let inside =
            pathcraft_geom::difference(section, &outside, OffsetLimits::default()).map_err(geo)?;
        Ok(!inside.is_empty())
    }
}

/// The moves of earlier cut `cut` whose sweep can reach into box `near`: each chain split into
/// its runs of consecutive moves whose box, grown by the tool's radius, meets `near` (an arc's
/// box is its circle's), and a chain of one point kept where its disc can. `None` when no move
/// is kept. The kept moves are the cut's own, so the material they leave is the cut's inside
/// `near` and holds more outside it.
fn near_moves(
    cut: &crate::material::Cut,
    near: pathcraft_geom::Aabb2,
) -> Option<crate::material::Cut> {
    let r = cut.tool.effective_diameter() / 2.0;
    // A radius that is not a number keeps every move: the material model reports it.
    let grow = if r.is_finite() && r > 0.0 {
        r
    } else {
        f64::INFINITY
    };
    let meets = |lo: Vec2, hi: Vec2| {
        lo.x - grow <= near.max.x
            && hi.x + grow >= near.min.x
            && lo.y - grow <= near.max.y
            && hi.y + grow >= near.min.y
    };
    let mut chains = Vec::new();
    for chain in &cut.toolpath.chains {
        let pts = &chain.points;
        if pts.len() == 1 {
            if let Some(p) = pts.first()
                && (!p.x.is_finite() || !p.y.is_finite() || meets(p.xy(), p.xy()))
            {
                chains.push(chain.clone());
            }
            continue;
        }
        let keep = |k: usize| -> bool {
            let (Some(a), Some(b)) = (pts.get(k), pts.get(k + 1)) else {
                return false;
            };
            let (mut lo, mut hi) = (
                Vec2::new(a.x.min(b.x), a.y.min(b.y)),
                Vec2::new(a.x.max(b.x), a.y.max(b.y)),
            );
            if let Some(crate::Bend::Arc { center, .. }) = chain.bends.get(k) {
                let rad = (a.xy() - center.xy()).length();
                lo = Vec2::new(lo.x.min(center.x - rad), lo.y.min(center.y - rad));
                hi = Vec2::new(hi.x.max(center.x + rad), hi.y.max(center.y + rad));
            }
            // Coordinates that are not numbers keep the move, for the model to report.
            !(lo.x.is_finite() && lo.y.is_finite() && hi.x.is_finite() && hi.y.is_finite())
                || meets(lo, hi)
        };
        let moves = pts.len() - 1;
        let mut k = 0;
        while k < moves {
            if !keep(k) {
                k += 1;
                continue;
            }
            let start = k;
            while k < moves && keep(k) {
                k += 1;
            }
            // Moves start..k, points start..=k.
            let points = pts.get(start..=k).map(<[Vec3]>::to_vec).unwrap_or_default();
            let bends = chain
                .bends
                .get(start..k)
                .map(<[crate::Bend]>::to_vec)
                .unwrap_or_default();
            // Feed scales and powers are left out: the material model reads only the shape.
            chains.push(Chain {
                points,
                bends,
                material_top: chain.material_top,
                enters_material: chain.enters_material,
                dwell: chain.dwell,
                group: chain.group,
                entry_room: chain.entry_room,
                waste: chain.waste,
                lead_room: chain.lead_room,
                line_room: chain.line_room,
                feed_scale: Vec::new(),
                power: Vec::new(),
            });
        }
    }
    if chains.is_empty() {
        return None;
    }
    Some(crate::material::Cut {
        op_pointer: cut.op_pointer.clone(),
        tool: cut.tool.clone(),
        toolpath: Toolpath {
            axis: cut.toolpath.axis,
            chains,
            reorder: cut.toolpath.reorder,
            links: Vec::new(),
        },
    })
}

/// The in-process material's section at each level, for a rest pocket: an error where there is
/// no material model (a planning without the setup's earlier operations) or no enabled
/// operation before the pocket in its setup, since then nothing was left by anything and the
/// pocket would clear its whole regions with a tool chosen for the rest.
fn rest_sections(
    ctx: &Context,
    axis: pathcraft_geom::UnitVec3,
    levels: &[f64],
) -> Result<Vec<Vec<Region>>, StrategyError> {
    let at = format!("{}/kind/pocket/rest", ctx.op_pointer);
    let Some(material) = ctx.material.as_deref() else {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            at,
            "rest machining needs the setup's in-process material, which this planning does not \
             have",
        ));
    };
    if !material.is_cut() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            "rest machining clears what the earlier operations of the setup left, and no enabled \
             operation comes before this pocket in its setup: add the operation that roughs it \
             first, or set rest to false",
        ));
    }
    levels
        .iter()
        .map(|&z| material.regions_at(axis, z, leftover::TOL))
        .collect()
}

/// One region of a rest pocket.
struct RestRegion<'a> {
    ri: usize,
    /// The region less `allowance_xy`.
    target: &'a [Region],
    zone: &'a [Region],
    /// The tool radius and the overlap past the leftover's edge (mm).
    r: f64,
    overlap: f64,
    /// The highest material before the first level: the stock top or the operation's top.
    top: f64,
    clearing: Clearing,
    /// Whether passes may be opened in air: the earlier tools' sweeps are those the material
    /// model takes (no shank narrower than its cutter, see `Cleared::new`).
    open: bool,
    /// The operation's cancellation token.
    cancel: &'a pathcraft_geom::Cancel,
}

enum RestError {
    Geom(pathcraft_geom::GeomError),
    Clear(ClearError),
}

/// The chains of a rest pocket in one region: at each level the pocket's passes over every
/// piece of the tool-centre area that reaches the leftover (`leftover::level`), each piece then
/// cut down through its levels before the next where that meets the same material (`order`).
/// Returns each chain's level, in order.
///
/// Each pass is first opened where its tool misses the material (`leftover::open`). A chain that
/// starts in air enters through air: `enters_material` false and `material_top` its own level
/// (no material stands within the tool's radius from there up, `leftover` module note). Every
/// other chain enters from above, into material. Its `material_top` is the lowest earlier level
/// z_j whose leftover-left-behind (D of `leftover`) keeps clear of the tool at the chain's
/// start, else the top: the material only shrinks upwards, so whatever stands above z_j stood
/// in the section at z_j, and level j's passes cleared all of that at z_j and above except D
/// (the passes of level j within the tool's reach there are those whose footprints meet the
/// chain's piece, all cut before it in either order). The tool is measured there with its
/// radius less the sections' tolerance, the width of the model's band along walls the earlier
/// passes followed, which no real material fills (the same as every pocket's entries beside a
/// wall). The crumbs left uncut are collected in `crumbs` with their level.
fn rest_chains(
    rr: &RestRegion,
    levels: &[f64],
    sections: &[Vec<Region>],
    budget: &mut usize,
    chains: &mut Vec<Chain>,
    crumbs: &mut Vec<(f64, Vec2, f64)>,
    mut links: Option<(&mut Vec<Area>, &mut Vec<Cuts>)>,
) -> Result<Vec<usize>, RestError> {
    let mut done: Vec<(f64, leftover::Level)> = Vec::new();
    // Helix entries are added once the passes are opened, to those still entering from above.
    let clearing = Clearing {
        base: 0.0,
        helix_r: None,
        join: false,
        ..rr.clearing
    };
    let zigzag = rr.clearing.pattern == PocketPattern::Zigzag;
    // Every piece of every level, in level order: its level, area and chains.
    let mut pieces: Vec<(usize, Region, Vec<Chain>)> = Vec::new();
    // Under `keep_down`: each level's material section, for links across cleared space.
    let mut airs: Vec<Rc<leftover::Near>> = Vec::new();
    for (k, (&z, section)) in levels.iter().zip(sections).enumerate() {
        rr.cancel
            .check()
            .map_err(|_| RestError::Clear(ClearError::Cancelled))?;
        let lv = leftover::level(rr.target, rr.zone, section, rr.r, rr.overlap)
            .map_err(RestError::Geom)?;
        crumbs.extend(lv.crumbs.iter().map(|&(p, a)| (z, p, a)));
        if links.is_some() {
            airs.push(Rc::new(lv.air.clone()));
        }
        for piece in &lv.pieces {
            let paths = clear(
                piece,
                std::slice::from_ref(piece),
                &clearing,
                budget,
                rr.cancel,
            )
            .map_err(RestError::Clear)?;
            let mut edges = Vec::new();
            for b in std::iter::once(piece.outer()).chain(piece.holes()) {
                let ring = ring(b, clearing.reverse, budget)
                    .map_err(|e| RestError::Clear(ClearError::TooLarge(e)))?;
                edges.extend(ring.edges());
            }
            let edges = Edges(edges);
            // Each pass opened where its tool misses the material (module note of `leftover`).
            let mut tracks = Vec::with_capacity(paths.len());
            let mut from_air = Vec::with_capacity(paths.len());
            for (path, _) in paths {
                let opened = if rr.open {
                    leftover::open(&path, &lv.air, rr.r, rr.overlap, zigzag)
                } else {
                    leftover::Opened::Kept
                };
                match opened {
                    leftover::Opened::Kept => {
                        tracks.push(path);
                        from_air.push(false);
                    }
                    leftover::Opened::Open { track, from_air: a } => {
                        tracks.push(track);
                        from_air.push(a);
                    }
                    leftover::Opened::Gone => {}
                }
            }
            if let Some(r) = rr.clearing.helix_r {
                helix_entries(
                    &mut tracks,
                    std::slice::from_ref(piece),
                    &edges,
                    r,
                    &from_air,
                );
            }
            let mut own = Vec::with_capacity(tracks.len());
            for (path, air) in tracks.into_iter().zip(from_air) {
                let Some(start) = path.first() else {
                    continue;
                };
                let room = edges.room(start);
                // From air: nothing stands under the tool from the level up (module note).
                let material_top = if air {
                    z
                } else {
                    done.iter()
                        .rev()
                        .find(|(_, l)| l.clear_of(start, rr.r - leftover::TOL))
                        .map_or(rr.top, |(zj, _)| *zj)
                };
                let (points, bends) = path.lift(z);
                own.push(Chain {
                    points,
                    bends,
                    material_top,
                    enters_material: !air,
                    dwell: None,
                    group: rr.ri,
                    entry_room: if room.is_finite() { room } else { 0.0 },
                    waste: None,
                    lead_room: [0.0, 0.0],
                    line_room: [0.0, 0.0],
                    feed_scale: Vec::new(),
                    power: Vec::new(),
                });
            }
            pieces.push((k, piece.clone(), own));
        }
        done.push((z, lv));
    }
    let level: Vec<usize> = pieces.iter().map(|(k, _, _)| *k).collect();
    let xy = |p: &Vec3| Vec2::new(p.x, p.y);
    let start: Vec<Option<Vec2>> = pieces
        .iter()
        .map(|(_, _, c)| c.first().and_then(|c| c.points.first()).map(xy))
        .collect();
    let end: Vec<Option<Vec2>> = pieces
        .iter()
        .map(|(_, _, c)| c.last().and_then(|c| c.points.last()).map(xy))
        .collect();
    // Footprints (centre areas grown by r) meet where one centre area grown by 2r meets the
    // other; the sections' tolerance on top keeps the test on the safe side.
    let reach = 2.0 * rr.r + leftover::TOL;
    let boxes: Vec<pathcraft_geom::Aabb2> = pieces.iter().map(|(_, r, _)| r.bbox()).collect();
    let mut grown: Vec<Option<Vec<Region>>> = vec![None; pieces.len()];
    let order = order::depth_first(&level, &start, &end, &mut |p, q| {
        let (Some(bp), Some(bq), Some((_, rq, _))) = (boxes.get(p), boxes.get(q), pieces.get(q))
        else {
            return Ok(true);
        };
        if bp.min.x - reach > bq.max.x
            || bq.min.x > bp.max.x + reach
            || bp.min.y - reach > bq.max.y
            || bq.min.y > bp.max.y + reach
        {
            return Ok(false);
        }
        rr.cancel
            .check()
            .map_err(|_| RestError::Clear(ClearError::Cancelled))?;
        let g = match grown.get_mut(p) {
            Some(Some(g)) => g,
            Some(slot) => {
                let rp = pieces.get(p).map(|(_, r, _)| r);
                let g = match rp {
                    Some(rp) => {
                        leftover::grow(std::slice::from_ref(rp), reach).map_err(RestError::Geom)?
                    }
                    None => Vec::new(),
                };
                slot.insert(g)
            }
            None => return Ok(true),
        };
        let both = leftover::intersect(g, std::slice::from_ref(rq)).map_err(RestError::Geom)?;
        Ok(!both.is_empty())
    })?;
    let mut slots: Vec<Option<(usize, Region, Vec<Chain>)>> = pieces
        .into_iter()
        .map(|(k, r, c)| Some((k, r, c)))
        .collect();
    let mut level_of = Vec::new();
    for i in order.order {
        if let Some((k, piece, own)) = slots.get_mut(i).and_then(Option::take) {
            level_of.extend(std::iter::repeat_n(k, own.len()));
            // Under `keep_down`: the piece's centre area is what its chains leave cut.
            if let Some((areas, cuts)) = links.as_mut() {
                let mut area = Area::new(std::slice::from_ref(&piece), budget)
                    .map_err(|e| RestError::Clear(ClearError::TooLarge(e)))?;
                area.air = airs.get(k).map(|air| (Rc::clone(air), rr.r));
                areas.push(area);
                let a = areas.len() - 1;
                cuts.extend((0..own.len()).map(|j| Some((a, j + 1 == own.len()))));
            }
            chains.extend(own);
        }
    }
    Ok(level_of)
}

/// The material a level at `z` cuts inside `region`: the in-process material's section just
/// above it, or the stock's outline, clipped to the region.
pub(crate) fn material_at(
    ctx: &Context,
    axis: UnitVec3,
    region: &Region,
    z: f64,
    at: &str,
) -> Result<Vec<Region>, StrategyError> {
    let h = z + LAYER_ABOVE;
    let geo = |e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!("the material at z = {z}: {e}"),
        )
    };
    let stock = ctx.stock;
    let section = match &ctx.material {
        Some(ip) => ip.regions_at(axis, h, SECTION_TOL)?,
        None if h >= stock.min.z && h <= stock.max.z => {
            vec![rect(stock.min.xy(), stock.max.xy()).map_err(geo)?]
        }
        None => Vec::new(),
    };
    if section.is_empty() {
        return Ok(section);
    }
    // Inside the region: the section less a frame around the region with the region cut out.
    let bb = section
        .iter()
        .map(Region::bbox)
        .fold(region.bbox(), pathcraft_geom::Aabb2::union);
    let grow = Vec2::new(1.0, 1.0);
    let frame = rect(bb.min - grow, bb.max + grow).map_err(geo)?;
    let outside = pathcraft_geom::difference(
        &[frame],
        std::slice::from_ref(region),
        OffsetLimits::default(),
    )
    .map_err(geo)?;
    pathcraft_geom::difference(&section, &outside, OffsetLimits::default()).map_err(geo)
}

/// The rectangle from `min` to `max` as a region.
fn rect(min: Vec2, max: Vec2) -> Result<Region, pathcraft_geom::GeomError> {
    let outer = Polyline::new(
        vec![
            pathcraft_geom::Vertex::line(min),
            pathcraft_geom::Vertex::line(Vec2::new(max.x, min.y)),
            pathcraft_geom::Vertex::line(max),
            pathcraft_geom::Vertex::line(Vec2::new(min.x, max.y)),
        ],
        true,
    )?;
    Region::new(outer, Vec::new())
}

/// The info for the leftover crumbs a rest pocket leaves uncut (`(level, point, area)`), if any.
fn crumb_note(crumbs: &[(f64, Vec2, f64)], op: &str) -> Option<Diagnostic> {
    let &(z, p, a) = crumbs.iter().max_by(|x, y| x.2.total_cmp(&y.2))?;
    Some(Diagnostic {
        severity: Severity::Info,
        code: code::SMALL_LEFTOVER,
        pointer: format!("{op}/kind/pocket/rest"),
        message: format!(
            "{} pieces of leftover smaller than {} mm² are left uncut over the levels (the \
             largest about {a:.3} mm² near {p} at z = {z})",
            crumbs.len(),
            rest::MIN_AREA
        ),
        at: None,
    })
}

/// How far (mm) a pocket's tool centre stays inside its regions: the radius of the tool of
/// diameter `d`, `allowance_xy` and the wall margin.
pub(crate) fn centre_inset(ctx: &Context, d: f64) -> f64 {
    d / 2.0 + ctx.heights.allowance_xy.unwrap_or(0.0) + crate::WALL_MARGIN
}

/// The zone of region `ri`: where the centre of the tool of diameter `d` may go, the region
/// shrunk by `base` ([`centre_inset`]). `None`, with the warning that it is not cut, when the
/// region is too narrow for the tool.
pub(crate) fn zone(
    ctx: &Context,
    region: &Region,
    ri: usize,
    base: f64,
    d: f64,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Option<Vec<Region>>, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let zone = region.offset(-base, OffsetLimits::default()).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry"),
            format!("region {ri}: {e}"),
        )
    })?;
    if zone.is_empty() {
        let b = region.bbox();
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
        return Ok(None);
    }
    Ok(Some(zone))
}

/// How [`clear`] clears a region.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clearing {
    /// How far (mm) the tool centre stays inside the region: the tool radius, the allowance and
    /// the wall margin.
    pub base: f64,
    /// Distance between passes (mm).
    pub over: f64,
    pub pattern: PocketPattern,
    /// Pass direction of `zigzag`, degrees from +X.
    pub angle: f64,
    /// Conventional cutting: the zone's boundaries run against their own direction.
    pub reverse: bool,
    /// The radius of a helix entry, if the operation asks for one.
    pub helix_r: Option<f64>,
    /// Join the passes into chains where the tool reaches the next through what the level has
    /// cut (`join`).
    pub join: bool,
}

/// Why [`clear`] failed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClearError {
    /// Offsetting the region failed.
    Geom(String),
    /// A work cap was reached.
    TooLarge(String),
    /// The command's cancellation token was set.
    Cancelled,
}

/// The tool-centre paths that clear `region`, whose zone (the region shrunk by `c.base`) is
/// `zone`, each with the room a helix entry may use at its start (its distance to the zone's
/// edges; infinite without edges). `budget` caps the points.
pub(crate) fn clear(
    region: &Region,
    zone: &[Region],
    c: &Clearing,
    budget: &mut usize,
    cancel: &pathcraft_geom::Cancel,
) -> Result<Vec<(Track, f64)>, ClearError> {
    let stop = |_| ClearError::Cancelled;
    cancel.check().map_err(stop)?;
    let mut rings: Vec<Ring> = Vec::new();
    let mut edges = Vec::new();
    for z in zone {
        for b in std::iter::once(z.outer()).chain(z.holes()) {
            let path = ring(b, c.reverse, budget).map_err(ClearError::TooLarge)?;
            edges.extend(path.edges());
            rings.push(Ring { depth: 0, path });
        }
    }
    let edges = Edges(edges);
    let paths = match c.pattern {
        PocketPattern::Offset => {
            let mut k = 1;
            loop {
                if rings.len() > MAX_RINGS {
                    return Err(ClearError::TooLarge(format!("more than {MAX_RINGS} rings")));
                }
                cancel.check().map_err(stop)?;
                let inner = region
                    .offset(-(c.base + c.over * k as f64), OffsetLimits::default())
                    .map_err(|e| ClearError::Geom(e.to_string()))?;
                if inner.is_empty() {
                    break;
                }
                for z in &inner {
                    for b in std::iter::once(z.outer()).chain(z.holes()) {
                        let path = ring(b, c.reverse, budget).map_err(ClearError::TooLarge)?;
                        rings.push(Ring { depth: k, path });
                    }
                }
                k += 1;
            }
            cancel.check().map_err(stop)?;
            offset_paths(&rings, &edges)
        }
        PocketPattern::Zigzag => {
            let lins: Vec<&[Vec2]> = rings.iter().map(|r| r.path.lin.as_slice()).collect();
            let mut paths: Vec<Track> = zigzag_paths(zone, &edges, &lins, c.over, c.angle, budget)
                .map_err(ClearError::TooLarge)?
                .into_iter()
                .map(Track::lines)
                .collect();
            // The finishing pass along the zone's boundary.
            paths.extend(rings.iter().map(|r| r.path.whole()));
            paths
        }
    };
    cancel.check().map_err(stop)?;
    let bounds: Vec<&[Vec2]> = rings
        .iter()
        .filter(|r| r.depth == 0)
        .map(|r| r.path.lin.as_slice())
        .collect();
    finish(paths, &[], zone, &edges, bounds, c, cancel)
}

/// The passes of one level's zone joined into chains where `c.join` asks for it, each with a
/// helix entry where `c` asks for one (but for a chain that starts with a pass `fixed` marks)
/// and the room a helix entry may use at its start.
fn finish(
    paths: Vec<Track>,
    fixed: &[bool],
    zone: &[Region],
    edges: &Edges,
    bounds: Vec<&[Vec2]>,
    c: &Clearing,
    cancel: &pathcraft_geom::Cancel,
) -> Result<Vec<(Track, f64)>, ClearError> {
    let joined: Vec<(Track, usize)> = if c.join {
        let z = join::Zone {
            regions: zone,
            edges,
            rings: bounds,
        };
        join::join(
            paths,
            &z,
            c.over,
            c.pattern == PocketPattern::Zigzag,
            cancel,
        )
        .map_err(|_| ClearError::Cancelled)?
    } else {
        paths.into_iter().enumerate().map(|(i, t)| (t, i)).collect()
    };
    let skip: Vec<bool> = joined
        .iter()
        .map(|(_, i)| fixed.get(*i).copied().unwrap_or(false))
        .collect();
    let mut paths: Vec<Track> = joined.into_iter().map(|(t, _)| t).collect();
    if let Some(r) = c.helix_r {
        helix_entries(&mut paths, zone, edges, r, &skip);
    }
    // Room for a helix at each path's start: its distance to the zone's edges.
    let rooms: Vec<f64> = paths
        .iter()
        .map(|p| p.first().map_or(0.0, |s| edges.room(s)))
        .collect();
    Ok(paths.into_iter().zip(rooms).collect())
}

/// The passes `paths` of the zone `zone` (in the order they are cut) finished as [`clear`]
/// finishes its own: joined into chains where `c.join` asks for it, with helix entries where
/// `c` asks for them (not for a chain that starts with a pass marked `true`, which enters as it
/// is), each with the room at its start. For callers that change [`clear`]'s passes (asked with
/// neither) before they are cut.
pub(crate) fn settle(
    paths: Vec<(Track, bool)>,
    zone: &[Region],
    c: &Clearing,
    budget: &mut usize,
    cancel: &pathcraft_geom::Cancel,
) -> Result<Vec<(Track, f64)>, ClearError> {
    let mut rings = Vec::new();
    for z in zone {
        for b in std::iter::once(z.outer()).chain(z.holes()) {
            rings.push(ring(b, c.reverse, budget).map_err(ClearError::TooLarge)?);
        }
    }
    let edges = Edges(rings.iter().flat_map(|r| r.edges()).collect());
    let bounds: Vec<&[Vec2]> = rings.iter().map(|r| r.lin.as_slice()).collect();
    let (paths, fixed): (Vec<Track>, Vec<bool>) = paths.into_iter().unzip();
    finish(paths, &fixed, zone, &edges, bounds, c, cancel)
}

/// A helix entry of radius `r` needs room at the start; zigzag passes start on the zone's
/// edge. Such a path gets an entry point in front: the nearest point of the zone with the
/// room, joined to the start by a move inside the zone. A closed ring is first turned to start
/// where that point is nearest. Paths `k` with `skip[k]` keep their start.
fn helix_entries(paths: &mut [Track], zone: &[Region], edges: &Edges, r: f64, skip: &[bool]) {
    if r.is_nan() || r <= 0.0 {
        return;
    }
    let need = 2.0 * r;
    let roomy = roomy_points(zone, edges, need);
    for (k, p) in paths.iter_mut().enumerate() {
        if skip.get(k).copied().unwrap_or(false) {
            continue;
        }
        let Some(s) = p.first() else { continue };
        if edges.room(s) >= need {
            continue;
        }
        // A closed ring may start anywhere along it: try a few starts.
        let tries: Vec<usize> = if p.is_closed() {
            let n = p.pts.len() - 1;
            let k = n.min(64);
            (0..k).map(|i| i * n / k).collect()
        } else {
            vec![0]
        };
        let best = tries
            .iter()
            .filter_map(|&i| {
                let start = *p.pts.get(i)?;
                let (d, q) = entry_point(&roomy, edges, start)?;
                Some((d, i, q))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((_, i, q)) = best {
            if i > 0 {
                *p = p.rotated(i);
            }
            *p = p.entered_from(q);
        }
    }
}

/// Offset rings into chains: from each deepest uncut ring outwards, every ring linked to the
/// nearest point of the next ring out, until that ring is cut already or the link would cross
/// the zone's edges.
fn offset_paths(rings: &[Ring], edges: &Edges) -> Vec<Track> {
    let mut order: Vec<usize> = (0..rings.len()).collect();
    // Deepest first; equal depths in the order they were made.
    order.sort_by(|&a, &b| {
        let da = rings.get(a).map_or(0, |r| r.depth);
        let db = rings.get(b).map_or(0, |r| r.depth);
        db.cmp(&da).then(a.cmp(&b))
    });
    let mut done = vec![false; rings.len()];
    let mut out = Vec::new();
    for &start in &order {
        if done.get(start).copied().unwrap_or(true) {
            continue;
        }
        let Some(first) = rings.get(start) else {
            continue;
        };
        if let Some(f) = done.get_mut(start) {
            *f = true;
        }
        let mut path = first.path.whole();
        let mut depth = first.depth;
        while depth > 0 {
            let Some(p) = path.last() else { break };
            // The nearest point among the rings one step out.
            let target = rings
                .iter()
                .enumerate()
                .filter(|(_, r)| r.depth == depth - 1)
                .filter_map(|(j, r)| nearest(&r.path.lin, p).map(|n| (j, n)))
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0).then(a.0.cmp(&b.0)));
            let Some((j, (_, seg, q))) = target else {
                break;
            };
            if done.get(j).copied().unwrap_or(true) || edges.blocks(p, q) {
                break;
            }
            let Some(next) = rings.get(j) else { break };
            if let Some(f) = done.get_mut(j) {
                *f = true;
            }
            path.append(&next.path.round_from(q, seg));
            depth = next.depth;
        }
        out.push(path);
    }
    out
}

/// How much longer than the straight connector a zigzag connector along the zone's boundary may
/// be, in stepovers.
pub const MAX_DETOUR: f64 = 2.0;

/// How far from a ring a line's end may lie to count as on it, mm.
const ON_RING: f64 = 1e-6;

/// The way from `e` to `s` along the closed ring `lin` (its first point repeated at the end), the
/// shorter of the two directions, when both lie on it: its length and the ring's points
/// between them.
fn along_ring(lin: &[Vec2], e: Vec2, s: Vec2) -> Option<(f64, Vec<Vec2>)> {
    let n = lin.len().checked_sub(1).filter(|&n| n >= 2)?;
    let (de, ie, _) = nearest(lin, e)?;
    let (ds, is, _) = nearest(lin, s)?;
    if de > ON_RING || ds > ON_RING {
        return None;
    }
    let at = |i: usize| lin.get(i % n).copied();
    // How far along its edge a point lies, to order two points on one edge.
    let along = |i: usize, p: Vec2| -> Option<f64> {
        let (a, b) = (at(i)?, at(i + 1)?);
        Some((p - a).dot(b - a))
    };
    let walk = |forward: bool| -> Option<(f64, Vec<Vec2>)> {
        let same = ie == is && {
            let (te, ts) = (along(ie, e)?, along(is, s)?);
            if forward { te <= ts } else { ts <= te }
        };
        let mut via = Vec::new();
        if !same {
            // Forward: the ends of edges ie, ie+1, …, up to the start of edge is.
            // Backward: the starts of edges ie, ie−1, …, down to the end of edge is.
            let mut i = ie;
            for _ in 0..=n {
                if forward {
                    i = (i + 1) % n;
                    via.push(at(i)?);
                    if i == is {
                        break;
                    }
                } else {
                    via.push(at(i)?);
                    if (i + n - 1) % n == is {
                        break;
                    }
                    i = (i + n - 1) % n;
                }
            }
            if via.len() > n {
                return None;
            }
        }
        let mut len = 0.0;
        let mut prev = e;
        for &q in via.iter().chain(std::iter::once(&s)) {
            len += (q - prev).length();
            prev = q;
        }
        Some((len, via))
    };
    match (walk(true), walk(false)) {
        (Some(f), Some(b)) => Some(if b.0 < f.0 { b } else { f }),
        (f, b) => f.or(b),
    }
}

/// Scan lines at `angle` degrees, `step` apart, across the zone, joined into zigzags where the
/// connector between two lines stays inside the zone, straight or along the ring of `rings` (the
/// zone's boundaries, linearised as `edges`) both its ends lie on.
fn zigzag_paths(
    zone: &[Region],
    edges: &Edges,
    rings: &[&[Vec2]],
    step: f64,
    angle: f64,
    budget: &mut usize,
) -> Result<Vec<Vec<Vec2>>, String> {
    let (sin, cos) = m::sin_cos_deg(angle);
    let u = Vec2::new(cos, sin); // along the lines
    let w = Vec2::new(-sin, cos); // across them
    let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(a, _) in &edges.0 {
        t0 = t0.min(a.dot(w));
        t1 = t1.max(a.dot(w));
    }
    if t1.is_nan() || t1 <= t0 {
        return Ok(vec![]);
    }
    let count = ((t1 - t0) / step).ceil().max(1.0);
    if count.is_nan() || count > MAX_LINES as f64 {
        return Err(format!("more than {MAX_LINES} scan lines"));
    }
    let count = count as usize;
    // Intervals of every line, in order along u.
    let mut lines: Vec<Vec<(Vec2, Vec2)>> = Vec::with_capacity(count);
    for k in 0..count {
        let t = t0 + (t1 - t0) * (k as f64 + 0.5) / count as f64;
        let mut xs: Vec<f64> = Vec::new();
        for &(a, b) in &edges.0 {
            let (ta, tb) = (a.dot(w), b.dot(w));
            if (ta > t) != (tb > t) {
                let f = (t - ta) / (tb - ta);
                xs.push((a + (b - a) * f).dot(u));
            }
        }
        xs.sort_by(f64::total_cmp);
        let at = |s: f64| u * s + w * t;
        let ivs: Vec<(Vec2, Vec2)> = xs
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|[s0, s1]| s1 - s0 > EPS)
            .map(|[s0, s1]| (at(*s0), at(*s1)))
            // Only intervals that are really inside (the even-odd rule on one ring set).
            .filter(|(a, b)| zone.iter().any(|z| z.contains((*a + *b) * 0.5)))
            .collect();
        lines.push(ivs);
    }
    let mut used: Vec<Vec<bool>> = lines.iter().map(|l| vec![false; l.len()]).collect();
    let mut out = Vec::new();
    for k in 0..lines.len() {
        for i in 0..lines.get(k).map_or(0, Vec::len) {
            if used.get(k).and_then(|u| u.get(i)).copied().unwrap_or(true) {
                continue;
            }
            // A new zigzag from this interval: alternate direction line by line.
            let mut path: Vec<Vec2> = Vec::new();
            let (mut line, mut idx, mut forward) = (k, i, true);
            loop {
                if let Some(f) = used.get_mut(line).and_then(|u| u.get_mut(idx)) {
                    *f = true;
                }
                let Some(&(a, b)) = lines.get(line).and_then(|l| l.get(idx)) else {
                    break;
                };
                let (s, e) = if forward { (a, b) } else { (b, a) };
                path.push(s);
                path.push(e);
                // The nearest unused interval start on the next line, joined if the
                // connector stays inside.
                let next = lines.get(line + 1).and_then(|l| {
                    l.iter()
                        .enumerate()
                        .filter(|(j, _)| {
                            !used
                                .get(line + 1)
                                .and_then(|u| u.get(*j))
                                .copied()
                                .unwrap_or(true)
                        })
                        .map(|(j, &(a2, b2))| {
                            let s2 = if forward { b2 } else { a2 };
                            (j, (s2 - e).length(), s2)
                        })
                        .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
                });
                let join = next.and_then(|(j, _, s2)| {
                    if !edges.blocks(e, s2) && zone.iter().any(|z| z.contains((e + s2) * 0.5)) {
                        return Some((j, Vec::new()));
                    }
                    // Along the boundary both ends lie on: a connector on an edge, or around an
                    // island the straight one would cut into.
                    let limit = (s2 - e).length() + MAX_DETOUR * step;
                    rings
                        .iter()
                        .find_map(|lin| along_ring(lin, e, s2))
                        .filter(|(len, _)| *len <= limit)
                        .map(|(_, via)| (j, via))
                });
                match join {
                    Some((j, via)) => {
                        path.extend(via);
                        line += 1;
                        idx = j;
                        forward = !forward;
                    }
                    None => break,
                }
            }
            *budget = budget.saturating_sub(path.len());
            if *budget == 0 {
                return Err(format!("more than {MAX_POINTS} points"));
            }
            out.push(path);
        }
    }
    Ok(out)
}
