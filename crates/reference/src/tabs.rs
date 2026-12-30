//! Profile tabs as intended leftover (D47; architecture §3, "Tabs" and "Tab placement"): for
//! every profile operation with tabs, the span of tool-centre path each tab skips, so the engine
//! can hand the oracle one exact ignore region per tab (oracle.md §2, step 4).
//!
//! Source: no published algorithm; the placement rule of architecture §3, read from the job. On
//! each closed tool-centre loop (the selected regions grown, or shrunk, by the tool radius plus
//! `allowance_xy` plus the 0.001 mm wall margin, or the curve itself for `on`; arcs within
//! 0.002 mm, polygons around arcs that bend towards the material that remains), starting in the
//! middle of its longest edge (the first on ties) and running in the cut direction, with loop
//! length L and n tabs, tab k spans `width` centred at (k + ½)·L/n.
//!
//! The rule's turns, barriers and seats move a tab off a turn tighter than the tool
//! ([`seats`]). An outside profile grows its selected regions together, so regions closer
//! together than the tool share one loop (architecture §3, "Several regions on one loop"): each
//! edge of a shared loop belongs to the region whose outline is nearest its midpoint (the first
//! region on ties); a region's runs are its edges in loop order, measured from the start of its
//! first run (a run through the loop's start is one run), of length Lᵢ together, and its tab k is
//! centred at (k + ½)·Lᵢ/n along them; its seats lie within its runs. A region that owns no edge
//! of a loop gets no tab on it.
//!
//! A tab's section along its span is the job's `tabs.shape` (D149): `rect`, the tab's height
//! over the whole span, or `triangle`, from the operation's bottom at both ends of the span to
//! the tab's top at the middle of its length. Every tab carries its shape and its bottom, and
//! the oracle judges a triangular tab's flanks (D150; oracle.md §2 step 4d).
//!
//! Where the rule leaves a choice open, this module decides it as written here, and a tab the
//! strategy places otherwise is reported as unexpected leftover beside the span rebuilt here,
//! never excused: which of two equally long edges a shared loop starts on follows the vertex
//! order of `geom::offset_regions`, and with it which way "backwards" points for a tab that two
//! seats would take equally well.
//!
//! Tab positions are not job data, so rebuilding the loop needs `geom`'s offsetting: this module
//! is the reference's one exception to its deny-list (owner decision D47). A shared offsetting
//! bug could at worst excuse leftover inside a tab-sized band; ignore regions never touch a `block` finding. The
//! engine test `the_reference_and_the_strategies_place_every_corpus_tab_alike` compares these
//! spans with the strategy's.

use crate::Error;
use crate::PartView;
use crate::code;
use crate::derive;
use crate::select;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::offset_regions;
use pathcraft_job::CutDirection;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::ProfileSide;
use pathcraft_job::TabShape;

/// Arcs of the tool-centre loop become straight edges within this distance (mm): the arc
/// tolerance of the safe common subset (architecture §3).
pub const PATH_TOL: f64 = 0.002;
/// How far (mm) a profile's tool centre stays off the wall beyond its radius and allowance
/// (architecture §3, the wall margin).
pub const WALL_MARGIN: f64 = 0.001;
/// The most point-to-segment distances the edges of shared loops may take to find the region
/// each belongs to; past it the job is `too_large`, never judged with a guess.
pub const MAX_OWNER_WORK: u64 = 1 << 28;
/// How much farther (mm) than its offset a loop may lie from a region's outline and still be
/// the tool touching it: the path tolerance on either side, with room for rounding.
pub const TOUCH_TOL: f64 = 4.0 * PATH_TOL;

/// A closed tool-centre loop: its points from the start (not repeated at the end) and, on a
/// loop of an outside profile that goes around several regions, the region each edge belongs
/// to (edge `k` runs from point `k` to point `k + 1`, the last back to the first).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolLoop {
    pub pts: Vec<Vec2>,
    /// `None` for a loop of one region (or of a curve, for `on`).
    pub owners: Option<Vec<usize>>,
    /// On a shared loop, per edge: whether the tool there touches the outline of the region
    /// the edge belongs to (not across the mouth of a gap).
    pub touches: Option<Vec<bool>>,
    /// The loop's turns: its arcs and the corners between its pieces, along the loop.
    pub turns: Vec<Turn>,
}

/// A turn of a tool-centre loop (architecture §3, "Tabs and tab placement"): an arc of the loop
/// or a corner between two of its pieces (corners within [`CORNER_MERGE`] of one another are
/// one), at lengths `s0..=s1` along the loop from its start (`s1` may pass the loop's length when
/// the turn runs through the start).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub s0: f64,
    pub s1: f64,
    /// The arc's radius; 0 for a corner.
    pub radius: f64,
    /// The angle turned (rad, positive).
    pub theta: f64,
    /// Whether it turns to the left of the travel (its inside is on the left).
    pub left: bool,
}

/// Corners this close along the loop (mm) are one turn.
pub const CORNER_MERGE: f64 = 0.1;

/// One tab, in the setup's workpiece frame: the tool-centre path over the tab's span. The tab
/// itself is the points within `radius` of `span` that lie farther than `radius` from both its
/// ends (the stretches beside the tab end there).
#[derive(Debug, Clone, PartialEq)]
pub struct TabRegion {
    /// The operation's index in the setup.
    pub op: usize,
    /// The path over the span, from its start to its end in the cut direction.
    pub span: Vec<Vec2>,
    /// The radius the tool cuts.
    pub radius: f64,
    /// The tab's top: the operation's bottom plus the tab height.
    pub top: f64,
    /// The tab's bottom: the operation's bottom, which a triangular tab rises from at both
    /// ends of its span.
    pub bottom: f64,
    /// The tab's section along the span, as the job says (`tabs.shape`, D149). A `Triangle`
    /// rises from `bottom` at both ends of `span` to `top` at the middle of its length; its
    /// material is what a flat end mill leaves with its tip on that triangle, and the oracle
    /// judges cuts below it (D150, oracle.md §2 step 4d).
    pub shape: TabShape,
}

/// The tabs of every enabled profile operation of setup `setup`, in operation order and loop
/// order. `parts` gives each part by id in the setup's workpiece frame (as for
/// [`crate::setup_cuts`]). Reads the job only, never a toolpath. A profile on picked walls of a
/// 3D part (M2j.3, D134) runs on the walls' closed loops ([`crate::walls`]), read from the
/// part's solid (`PartView::solid`), its side the operation's (D132: the user's value runs) and
/// its bottom `heights.bottom`, or else the walls' lowest point. A profile with `select: all` on
/// a 3D part (M2j.18) runs on the part's silhouette along the axis ([`crate::silhouette`]), its
/// bottom `heights.bottom`, or else the part's lowest point.
pub fn setup_tabs<'p>(
    job: &Job,
    setup: usize,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
) -> Result<Vec<TabRegion>, Error> {
    let Some(s) = job.setups.get(setup) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (j, op) in s.operations.iter().enumerate() {
        let OpKind::Profile(p) = &op.kind else {
            continue;
        };
        let Some(tabs) = p.tabs else { continue };
        if !op.enabled {
            continue;
        }
        let at = format!("/setups/{setup}/operations/{j}");
        let (curves, selection, walls_bottom) =
            if let pathcraft_job::Selection::Faces(_) = &op.geometry.select {
                let (curves, low) = picked_walls(job, setup, j, op, parts, &at)?;
                (curves, pathcraft_job::Selection::All, Some(low))
            } else if let (pathcraft_job::Selection::All, Some(solid)) = (
                &op.geometry.select,
                crate::op_part(job, op)
                    .and_then(parts)
                    .filter(|v| v.curves.is_none())
                    .and_then(|v| v.solid),
            ) {
                let (curves, low) = silhouette_curves(solid.mesh, &at)?;
                (curves, pathcraft_job::Selection::All, Some(low))
            } else {
                let curves = crate::op_part(job, op)
                    .and_then(parts)
                    .and_then(|v| v.curves)
                    .ok_or_else(|| {
                        Error::new(
                            code::INVALID_VALUE,
                            format!("{at}/geometry/part"),
                            "this operation reads the curves of a 2D drawing (DXF or SVG)",
                        )
                    })?;
                (curves.to_vec(), op.geometry.select.clone(), None)
            };
        let bottom = op.heights.bottom.or(walls_bottom).ok_or_else(|| {
            Error::new(
                code::INVALID_JOB,
                format!("{at}/heights/bottom"),
                "this operation needs heights.bottom",
            )
        })?;
        let radius = crate::tool_diameter(job, op, &at)? / 2.0;
        let allowance = op.heights.allowance_xy.unwrap_or(0.0);
        let loops = tool_loops(
            &curves,
            &selection,
            op.geometry.overlaps,
            p.side,
            p.direction,
            radius + allowance + WALL_MARGIN,
            &at,
        )?;
        let refuse = |m: String| {
            Error::new(
                code::INVALID_VALUE,
                format!("{at}/kind/profile/tabs/width"),
                m,
            )
        };
        let mut work = 0u64;
        for l in &loops {
            let spans = seats::place_on_loop(l, radius, tabs.count, tabs.width, &mut work)
                .map_err(|e| match e {
                    seats::Refused::NoFit(Some(r)) => refuse(format!(
                        "{} tabs {} mm wide do not fit on region {r}'s part of a loop it shares \
                         with other regions",
                        tabs.count, tabs.width
                    )),
                    seats::Refused::NoFit(None) => refuse(format!(
                        "{} tabs {} mm wide do not fit on a loop {:.3} mm long",
                        tabs.count,
                        tabs.width,
                        length(&l.pts)
                    )),
                    seats::Refused::TooLarge => Error::new(
                        code::TOO_LARGE,
                        format!("{at}/geometry"),
                        format!(
                            "the barriers of the tab loops need more than {} steps",
                            seats::MAX_WORK
                        ),
                    ),
                })?;
            out.extend(spans.into_iter().map(|span| TabRegion {
                op: j,
                span,
                radius,
                top: bottom + tabs.height,
                bottom,
                shape: tabs.shape,
            }));
        }
    }
    Ok(out)
}

/// The closed loops of a profile's picked walls as closed curves, and the walls' lowest point
/// (M2j.3; [`crate::walls::wall_loops`]).
fn picked_walls<'p>(
    job: &Job,
    setup: usize,
    j: usize,
    op: &pathcraft_job::Operation,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
    at: &str,
) -> Result<(Vec<Polyline>, f64), Error> {
    let at_select = format!("{at}/geometry/select");
    let part = crate::op_part(job, op).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            format!("{at}/geometry/part"),
            "a profile on picked faces names its 3D part",
        )
    })?;
    let solid = parts(part).and_then(|v| v.solid).ok_or_else(|| {
        Error::new(
            code::UNSUPPORTED,
            at_select.clone(),
            format!("the walls of part `{part}` cannot be read here: its solid is not given"),
        )
    })?;
    let mask = crate::faces::op_triangles(job, setup, j, part, solid.faces)?.ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            at_select.clone(),
            format!("operation {} picks no faces of part `{part}`", op.id),
        )
    })?;
    let loops = crate::walls::wall_loops(solid.mesh, &mask, &at_select)?;
    if loops.is_empty() {
        return Err(Error::new(
            code::NOTHING_TO_CUT,
            at_select,
            format!("the faces operation {} picks close no loop of walls", op.id),
        ));
    }
    let low = loops.iter().map(|l| l.bottom).fold(f64::INFINITY, f64::min);
    let mut curves = Vec::with_capacity(loops.len());
    for (k, l) in loops.iter().enumerate() {
        let verts = l
            .pts
            .iter()
            .map(|&p| pathcraft_geom::Vertex { p, bulge: 0.0 })
            .collect();
        curves.push(Polyline::new(verts, true).map_err(|e| {
            Error::new(
                code::INVALID_VALUE,
                at_select.clone(),
                format!("loop {k} of the picked walls: {e}"),
            )
        })?);
    }
    Ok((curves, low))
}

/// A 3D part's silhouette along the axis as closed curves (M2j.18, [`crate::silhouette`]), and
/// the part's lowest point.
fn silhouette_curves(mesh: &pathcraft_mesh::Mesh, at: &str) -> Result<(Vec<Polyline>, f64), Error> {
    let at_geometry = format!("{at}/geometry");
    let loops = crate::silhouette::silhouette(mesh, &at_geometry)?;
    if loops.is_empty() {
        return Err(Error::new(
            code::NOTHING_TO_CUT,
            at_geometry,
            "the part has no outline seen along the tool axis",
        ));
    }
    let mut curves = Vec::with_capacity(loops.len());
    for (k, l) in loops.iter().enumerate() {
        let verts = l
            .iter()
            .map(|&p| pathcraft_geom::Vertex { p, bulge: 0.0 })
            .collect();
        curves.push(Polyline::new(verts, true).map_err(|e| {
            Error::new(
                code::INVALID_VALUE,
                at_geometry.clone(),
                format!("loop {k} of the part's silhouette: {e}"),
            )
        })?);
    }
    Ok((curves, mesh.bbox().min.z))
}

/// The closed tool-centre loops of a profile, each starting in the middle of its longest edge
/// and running in the cut direction, without repeating its first point. An outside profile's
/// regions are grown together, so a loop may go around several of them (its `owners`).
pub fn tool_loops(
    curves: &[Polyline],
    selection: &pathcraft_job::Selection,
    overlaps: pathcraft_job::Overlaps,
    side: ProfileSide,
    direction: CutDirection,
    off: f64,
    at: &str,
) -> Result<Vec<ToolLoop>, Error> {
    let climb = direction == CutDirection::Climb;
    // Climb keeps the material that remains on the right of the travel, conventional on the left.
    let keep = if climb { Side::Right } else { Side::Left };
    let geo = |m: String| Error::new(code::INVALID_VALUE, format!("{at}/geometry"), m);
    let mut out = Vec::new();
    match side {
        ProfileSide::Outside => {
            let mut regions = Vec::new();
            for (ri, r) in select::regions_with(curves, selection, overlaps, at)?
                .into_iter()
                .enumerate()
            {
                regions.push(
                    Region::new(r.outer, r.holes).map_err(|e| geo(format!("region {ri}: {e}")))?,
                );
            }
            // Grown together: regions closer than the tool share a loop.
            let grown = offset_regions(&regions, off, OffsetLimits::default())
                .map_err(|e| geo(e.to_string()))?;
            // The regions' outlines as points, for the region each edge of a loop belongs to.
            let mut outlines: Vec<Vec<Vec<Vec2>>> = Vec::with_capacity(regions.len());
            for (ri, r) in regions.iter().enumerate() {
                let mut rings = Vec::new();
                for b in std::iter::once(r.outer()).chain(r.holes()) {
                    rings.push(
                        b.linearize_avoiding(PATH_TOL, derive::MAX_POINTS_PER_CURVE, None)
                            .map_err(|e| {
                                Error::new(
                                    code::TOO_LARGE,
                                    format!("{at}/geometry"),
                                    format!("region {ri}: {e}"),
                                )
                            })?,
                    );
                }
                outlines.push(rings);
            }
            let mut work = 0u64;
            // Boundaries have the region on their left; climb keeps the region (the remaining
            // material) on the right of the travel, so climb reverses them.
            for g in &grown {
                for b in std::iter::once(g.outer()).chain(g.holes()) {
                    let (pts, turns) = start_loop(b, climb, Some(keep), at)?;
                    let (owners, touches) = match edge_owners(&pts, &outlines, off, &mut work, at)?
                    {
                        Some((o, t)) => (Some(o), Some(t)),
                        None => (None, None),
                    };
                    out.push(ToolLoop {
                        pts,
                        owners,
                        touches,
                        turns,
                    });
                }
            }
        }
        ProfileSide::Inside => {
            for (ri, r) in select::regions_with(curves, selection, overlaps, at)?
                .into_iter()
                .enumerate()
            {
                let region =
                    Region::new(r.outer, r.holes).map_err(|e| geo(format!("region {ri}: {e}")))?;
                let shrunk = region
                    .offset(-off, OffsetLimits::default())
                    .map_err(|e| geo(format!("region {ri}: {e}")))?;
                // Climb keeps the material around the region on the right: the boundaries as
                // they are (region on their left).
                for g in &shrunk {
                    for b in std::iter::once(g.outer()).chain(g.holes()) {
                        let (pts, turns) = start_loop(b, !climb, Some(keep), at)?;
                        out.push(ToolLoop {
                            pts,
                            owners: None,
                            touches: None,
                            turns,
                        });
                    }
                }
            }
        }
        ProfileSide::On => {
            for (_, c) in select::curves(curves, selection, at)? {
                if !c.is_closed() {
                    continue; // tabs are per closed curve
                }
                // Closed curves are cut as if the part were inside them (clockwise for climb).
                let ccw = c.signed_area().unwrap_or(0.0) > 0.0;
                let (pts, turns) = start_loop(c, ccw == climb, None, at)?;
                out.push(ToolLoop {
                    pts,
                    owners: None,
                    touches: None,
                    turns,
                });
            }
        }
    }
    Ok(out)
}

/// A closed curve as the loop of points the tool centre follows: reversed when asked, arcs
/// within [`PATH_TOL`] (avoiding `avoid`), starting in the middle of its longest edge; with its
/// turns along it.
fn start_loop(
    c: &Polyline,
    reverse: bool,
    avoid: Option<Side>,
    at: &str,
) -> Result<(Vec<Vec2>, Vec<Turn>), Error> {
    let pl = if reverse { c.reversed() } else { c.clone() };
    let pts = pl
        .linearize_avoiding(PATH_TOL, derive::MAX_POINTS_PER_CURVE, avoid)
        .map_err(|e| Error::new(code::TOO_LARGE, format!("{at}/geometry"), e.to_string()))?;
    let n = pts.len();
    let edge = |k: usize| match (pts.get(k), pts.get((k + 1) % n)) {
        (Some(a), Some(b)) => (*b - *a).length(),
        _ => 0.0,
    };
    // The longest edge; the first of equally long ones.
    let mut longest = 0;
    for k in 1..n {
        if edge(k) > edge(longest) {
            longest = k;
        }
    }
    let (Some(&a), Some(&b)) = (pts.get(longest), pts.get((longest + 1) % n)) else {
        return Ok((pts, Vec::new()));
    };
    // Lengths along the loop before it is turned to its start, and where that start lies.
    let (_, cum) = closed_ring(&pts);
    let total = cum.last().copied().unwrap_or(0.0);
    let shift = cum.get(longest).copied().unwrap_or(0.0) + edge(longest) / 2.0;
    let turns = loop_turns(&pl, &pts, &cum, total, shift);
    let mut out = Vec::with_capacity(n + 1);
    out.push((a + b) * 0.5);
    for k in 1..=n {
        if let Some(&q) = pts.get((longest + k) % n) {
            out.push(q);
        }
    }
    Ok((out, turns))
}

/// The unit direction of a segment's travel at its start or end.
fn tangent(sg: &pathcraft_geom::Segment, end: bool) -> Option<Vec2> {
    match sg.arc() {
        None => {
            let d = sg.b - sg.a;
            let l = d.length();
            (l > 0.0).then(|| d * (1.0 / l))
        }
        Some(g) => {
            let p = if end { sg.b } else { sg.a };
            let u = (p - g.center) * (1.0 / g.radius);
            // Counter-clockwise arcs travel to the left of the radius.
            Some(if g.sweep > 0.0 {
                Vec2::new(-u.y, u.x)
            } else {
                Vec2::new(u.y, -u.x)
            })
        }
    }
}

/// The turns of a closed polyline linearised as `pts` (lengths `cum` along it, closed back to
/// its start, `total` in all), measured from `shift` along it. Each segment's points end with
/// its end vertex exactly (`Polyline::linearize_avoiding`), which places the vertices.
fn loop_turns(pl: &Polyline, pts: &[Vec2], cum: &[f64], total: f64, shift: f64) -> Vec<Turn> {
    if total.is_nan() || total <= 0.0 {
        return Vec::new();
    }
    let segs: Vec<pathcraft_geom::Segment> = pl.segments().collect();
    let k = segs.len();
    // Where each segment ends along the loop: its end vertex among the points.
    let mut ends = Vec::with_capacity(k);
    let mut idx = 0usize;
    for (i, sg) in segs.iter().enumerate() {
        if i + 1 == k {
            ends.push(total);
            break;
        }
        idx += 1;
        while idx < pts.len() && pts.get(idx) != Some(&sg.b) {
            idx += 1;
        }
        ends.push(cum.get(idx).copied().unwrap_or(total));
    }
    let from_start = |s: f64| (s - shift).rem_euclid(total);
    let mut turns = Vec::new();
    // Corners: (position along the loop before turning it to its start, signed angle).
    let mut corners: Vec<(f64, f64)> = Vec::new();
    for (i, sg) in segs.iter().enumerate() {
        let s0 = i
            .checked_sub(1)
            .and_then(|j| ends.get(j))
            .copied()
            .unwrap_or(0.0);
        let s1 = ends.get(i).copied().unwrap_or(total);
        if let Some(g) = sg.arc() {
            let a0 = from_start(s0);
            turns.push(Turn {
                s0: a0,
                s1: a0 + (s1 - s0),
                radius: g.radius,
                theta: g.sweep.abs(),
                left: g.sweep > 0.0,
            });
        }
        // The corner at this segment's end, into the next one.
        let next = segs.get((i + 1) % k);
        if let (Some(t0), Some(t1)) = (tangent(sg, true), next.and_then(|n| tangent(n, false))) {
            let ang = pathcraft_geom::m::atan2(t0.x * t1.y - t0.y * t1.x, t0.dot(t1));
            if ang.abs() > 1e-9 {
                corners.push((s1.rem_euclid(total), ang));
            }
        }
    }
    corners.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Corners within CORNER_MERGE of one another are one turn, across the loop's end too.
    let mut groups: Vec<(f64, f64, f64)> = Vec::new(); // (first, last, signed angle)
    for (pos, ang) in corners {
        match groups.last_mut() {
            Some((_, last, a)) if pos - *last <= CORNER_MERGE => {
                *last = pos;
                *a += ang;
            }
            _ => groups.push((pos, pos, ang)),
        }
    }
    if groups.len() > 1 {
        let wraps = match (groups.first(), groups.last()) {
            (Some(&(f0, _, _)), Some(&(_, l1, _))) => f0 + total - l1 <= CORNER_MERGE,
            _ => false,
        };
        if wraps
            && let Some((first, _, a)) = groups.pop()
            && let Some(g0) = groups.first_mut()
        {
            *g0 = (first, g0.1 + total, g0.2 + a);
        }
    }
    for (first, last, ang) in groups {
        let a0 = from_start(first);
        turns.push(Turn {
            s0: a0,
            s1: a0 + (last - first),
            radius: 0.0,
            theta: ang.abs(),
            left: ang > 0.0,
        });
    }
    turns
}

/// Per edge of a shared loop: the region it belongs to, and whether the tool there touches that
/// region's outline.
type SharedEdges = (Vec<usize>, Vec<bool>);

/// The region each edge of a loop belongs to: the one whose outline is nearest the edge's
/// midpoint (the first on ties), among the regions within the loop's offset of it. `None` when
/// one region owns every edge (or there is no region).
fn edge_owners(
    pts: &[Vec2],
    outlines: &[Vec<Vec<Vec2>>],
    off: f64,
    work: &mut u64,
    at: &str,
) -> Result<Option<SharedEdges>, Error> {
    let n = pts.len();
    if n == 0 {
        return Ok(None);
    }
    // Candidates: regions whose outline's box, grown by the offset, meets the loop's box.
    let bbox = |ps: &mut dyn Iterator<Item = Vec2>| {
        ps.fold(
            (
                Vec2::new(f64::INFINITY, f64::INFINITY),
                Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
            ),
            |(lo, hi), p| (lo.min(p), hi.max(p)),
        )
    };
    let (llo, lhi) = bbox(&mut pts.iter().copied());
    let reach = off.abs() + 1e-6;
    let near: Vec<usize> = outlines
        .iter()
        .enumerate()
        .filter(|(_, rings)| {
            let (lo, hi) = bbox(&mut rings.iter().flatten().copied());
            lo.x - reach <= lhi.x
                && lo.y - reach <= lhi.y
                && hi.x + reach >= llo.x
                && hi.y + reach >= llo.y
        })
        .map(|(i, _)| i)
        .collect();
    if near.len() < 2 {
        return Ok(None);
    }
    let segs: u64 = near
        .iter()
        .filter_map(|&i| outlines.get(i))
        .flatten()
        .map(|r| r.len() as u64)
        .sum();
    *work = work.saturating_add(segs.saturating_mul(n as u64));
    if *work > MAX_OWNER_WORK {
        return Err(Error::new(
            code::TOO_LARGE,
            format!("{at}/geometry"),
            format!(
                "finding which region each edge of a shared tool-centre loop belongs to needs more \
                 than {MAX_OWNER_WORK} distance evaluations"
            ),
        ));
    }
    let ring_d2 = |ring: &[Vec2], p: Vec2| -> f64 {
        let m = ring.len();
        (0..m)
            .filter_map(|k| Some(seg_d2(p, *ring.get(k)?, *ring.get((k + 1) % m)?)))
            .fold(f64::INFINITY, f64::min)
    };
    let mut owners = Vec::with_capacity(n);
    let mut touches = Vec::with_capacity(n);
    for k in 0..n {
        let (Some(&a), Some(&b)) = (pts.get(k), pts.get((k + 1) % n)) else {
            continue;
        };
        let mid = (a + b) * 0.5;
        let mut best = (f64::INFINITY, 0usize);
        for &i in &near {
            let d = outlines
                .get(i)
                .into_iter()
                .flatten()
                .map(|r| ring_d2(r, mid))
                .fold(f64::INFINITY, f64::min);
            if d < best.0 {
                best = (d, i);
            }
        }
        owners.push(best.1);
        // The tool touches the outline where the loop is no farther from it than its offset.
        touches.push(best.0.sqrt() <= off.abs() + TOUCH_TOL);
    }
    let first = owners.first().copied();
    if owners.iter().all(|&o| Some(o) == first) {
        return Ok(None);
    }
    Ok(Some((owners, touches)))
}

/// Squared distance from `p` to the segment `a b`.
fn seg_d2(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = a + ab * t - p;
    q.dot(q)
}

/// The loop closed back to its start, with the length along it at every point.
pub(crate) fn closed_ring(pts: &[Vec2]) -> (Vec<Vec2>, Vec<f64>) {
    let mut ring: Vec<Vec2> = pts.to_vec();
    ring.extend(pts.first().copied());
    let mut cum = Vec::with_capacity(ring.len());
    let mut acc = 0.0;
    for (i, p) in ring.iter().enumerate() {
        if let Some(q) = i.checked_sub(1).and_then(|i| ring.get(i)) {
            acc += (*p - *q).length();
        }
        cum.push(acc);
    }
    (ring, cum)
}

/// The path along a closed ring from length `s0` to `s1` (`0 ≤ s0 < s1 ≤ L`).
pub(crate) fn span_on(ring: &[Vec2], cum: &[f64], s0: f64, s1: f64) -> Vec<Vec2> {
    let at = |s: f64| -> Vec2 {
        let k = cum.partition_point(|&c| c < s).max(1);
        match (cum.get(k - 1), cum.get(k), ring.get(k - 1), ring.get(k)) {
            (Some(&c0), Some(&c1), Some(&p0), Some(&p1)) => {
                let t = if c1 > c0 { (s - c0) / (c1 - c0) } else { 0.0 };
                p0 + (p1 - p0) * t
            }
            _ => ring.last().copied().unwrap_or(Vec2::ZERO),
        }
    };
    let mut span = vec![at(s0)];
    span.extend(
        cum.iter()
            .zip(ring)
            .filter(|(c, _)| **c > s0 && **c < s1)
            .map(|(_, p)| *p),
    );
    span.push(at(s1));
    span
}

/// The length of a closed loop of points.
fn length(pts: &[Vec2]) -> f64 {
    let n = pts.len();
    (0..n)
        .filter_map(|k| Some((*pts.get((k + 1) % n)? - *pts.get(k)?).length()))
        .sum()
}

/// The tab spans on a closed loop (not repeating its first point): `count` spans `width` long,
/// centred at (k + ½)·L/count. `None` when they do not fit (`width ≥ L/count`).
pub fn place(pts: &[Vec2], count: u32, width: f64) -> Option<Vec<Vec<Vec2>>> {
    let n = count.max(1) as f64;
    let total = length(pts);
    if !(width.is_finite() && width > 0.0 && width < total / n) {
        return None;
    }
    let (ring, cum) = closed_ring(pts);
    // Spans never wrap: the first starts after L/2n − width/2 > 0, the last ends before L.
    Some(
        (0..count.max(1))
            .map(|k| {
                let c = (k as f64 + 0.5) * total / n;
                span_on(&ring, &cum, c - width / 2.0, c + width / 2.0)
            })
            .collect(),
    )
}

mod seats;

#[cfg(test)]
mod tests;
