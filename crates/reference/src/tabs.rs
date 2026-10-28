//! Profile tabs as intended leftover (D47; architecture §3, "Tabs" and "Tab placement"): for
//! every profile operation with tabs, the span of tool-centre path each tab skips, so the engine
//! can hand the oracle one exact ignore region per tab (oracle.md §2, step 4).
//!
//! Source: no published algorithm; the placement rule of architecture §3, read from the job. On
//! each closed tool-centre loop (the selected regions grown, or shrunk, by the tool radius plus
//! `allowance_xy` plus the 0.001 mm wall margin, or the curve itself for `on`; arcs within
//! 0.002 mm, polygons around arcs that bend towards the material that remains), starting in the
//! middle of its longest edge (the first on ties) and running in the cut direction, with loop
//! length L and n tabs, tab k spans `width` centred at (k + ½)·L/n. Tab positions are not job
//! data, so rebuilding the loop needs `geom`'s offsetting: this module is the reference's one
//! exception to its deny-list (owner decision D47). A shared offsetting bug could at worst
//! excuse leftover inside a tab-sized band; ignore regions never touch a `block` finding. The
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
use pathcraft_job::CutDirection;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::ProfileSide;

/// Arcs of the tool-centre loop become straight edges within this distance (mm): the arc
/// tolerance of the safe common subset (architecture §3).
pub const PATH_TOL: f64 = 0.002;
/// How far (mm) a profile's tool centre stays off the wall beyond its radius and allowance
/// (architecture §3, the wall margin).
pub const WALL_MARGIN: f64 = 0.001;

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
}

/// The tabs of every enabled profile operation of setup `setup`, in operation order and loop
/// order. `parts` gives each part by id in the setup's workpiece frame (as for
/// [`crate::setup_cuts`]). Reads the job only, never a toolpath.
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
        let bottom = op.heights.bottom.ok_or_else(|| {
            Error::new(
                code::INVALID_JOB,
                format!("{at}/heights/bottom"),
                "this operation needs heights.bottom",
            )
        })?;
        let radius = crate::tool_diameter(job, op, &at)? / 2.0;
        let allowance = op.heights.allowance_xy.unwrap_or(0.0);
        let loops = tool_loops(
            curves,
            &op.geometry.select,
            p.side,
            p.direction,
            radius + allowance + WALL_MARGIN,
            &at,
        )?;
        for pts in &loops {
            let spans = place(pts, tabs.count, tabs.width).ok_or_else(|| {
                Error::new(
                    code::INVALID_VALUE,
                    format!("{at}/kind/profile/tabs/width"),
                    format!(
                        "{} tabs {} mm wide do not fit on a loop {:.3} mm long",
                        tabs.count,
                        tabs.width,
                        length(pts)
                    ),
                )
            })?;
            out.extend(spans.into_iter().map(|span| TabRegion {
                op: j,
                span,
                radius,
                top: bottom + tabs.height,
            }));
        }
    }
    Ok(out)
}

/// The closed tool-centre loops of a profile, each starting in the middle of its longest edge
/// and running in the cut direction, without repeating its first point.
pub fn tool_loops(
    curves: &[Polyline],
    selection: &pathcraft_job::Selection,
    side: ProfileSide,
    direction: CutDirection,
    off: f64,
    at: &str,
) -> Result<Vec<Vec<Vec2>>, Error> {
    let climb = direction == CutDirection::Climb;
    // Climb keeps the material that remains on the right of the travel, conventional on the left.
    let keep = if climb { Side::Right } else { Side::Left };
    let geo = |m: String| Error::new(code::INVALID_VALUE, format!("{at}/geometry"), m);
    let mut out = Vec::new();
    match side {
        ProfileSide::Outside | ProfileSide::Inside => {
            let outside = side == ProfileSide::Outside;
            for (ri, r) in select::regions(curves, selection, at)?
                .into_iter()
                .enumerate()
            {
                let region =
                    Region::new(r.outer, r.holes).map_err(|e| geo(format!("region {ri}: {e}")))?;
                let grown = region
                    .offset(if outside { off } else { -off }, OffsetLimits::default())
                    .map_err(|e| geo(format!("region {ri}: {e}")))?;
                // Boundaries have the region on their left; climb keeps the remaining material
                // on the right: for `outside` that is the region (reverse), for `inside` the
                // material around it.
                let reverse = outside == climb;
                for g in &grown {
                    for b in std::iter::once(g.outer()).chain(g.holes()) {
                        out.push(start_loop(b, reverse, Some(keep), at)?);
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
                out.push(start_loop(c, ccw == climb, None, at)?);
            }
        }
    }
    Ok(out)
}

/// A closed curve as the loop of points the tool centre follows: reversed when asked, arcs
/// within [`PATH_TOL`] (avoiding `avoid`), starting in the middle of its longest edge.
fn start_loop(
    c: &Polyline,
    reverse: bool,
    avoid: Option<Side>,
    at: &str,
) -> Result<Vec<Vec2>, Error> {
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
        return Ok(pts);
    };
    let mut out = Vec::with_capacity(n + 1);
    out.push((a + b) * 0.5);
    for k in 1..=n {
        if let Some(&q) = pts.get((longest + k) % n) {
            out.push(q);
        }
    }
    Ok(out)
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
    // The loop closed back to its start, with the length at every point.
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
    // Spans never wrap: the first starts after L/2n − width/2 > 0, the last ends before L.
    Some(
        (0..count.max(1))
            .map(|k| {
                let c = (k as f64 + 0.5) * total / n;
                let (s0, s1) = (c - width / 2.0, c + width / 2.0);
                let mut span = vec![at(s0)];
                span.extend(
                    cum.iter()
                        .zip(&ring)
                        .filter(|(c, _)| **c > s0 && **c < s1)
                        .map(|(_, p)| *p),
                );
                span.push(at(s1));
                span
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
