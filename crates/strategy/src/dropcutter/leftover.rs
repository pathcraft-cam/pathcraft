//! Drop-cutter rest finishing: the raster kept only where the earlier operations left material
//! above what the cutter leaves.
//!
//! Source: rest machining from a Z-map stock model (B. K. Choi, R. B. Jerard, "Sculptured
//! Surface Machining", Kluwer 1998, the chapter on cutting simulation: the in-process stock as
//! a height per grid cell, and the cutter's lower envelope against it); see
//! [`crate::rest3d`].
//!
//! **Where it cuts.** A cutter location p (tip height z) cuts the material at a point q of its
//! footprint (|q − p| ≤ R) down to `z + profile(|q − p|)`. The location is kept when, at some
//! cell centre of the heightfield within its footprint, the material stands more than
//! [`HEIGHT_MARGIN`] above that envelope: the cutter there removes more than the margin. The
//! heightfield never lies below the true material, so a dropped location cuts at most the
//! margin (at the cell centres) of what the earlier operations left; locations that cut less
//! are passes over finished surface. The moves between a chain's locations are straight, so
//! they are sampled at most a cell apart for the decision and may be split anywhere along them.
//! The kept samples are grown by one sample on either side, so that every run starts and ends
//! where the cutter is clear of the leftover (or at the end of the pass), and each run is its
//! own chain, following the passes' own moves: the passes are split where nothing is left, and
//! linking joins the chains with retracts and rapids.
//!
//! **Entries and exits.** A chain's `material_top` is the heightfield's bound under the
//! cutter's whole footprint at its start (a height no material in any cell the footprint meets
//! passes), so the rapid descent stops [`STANDOFF`] above the remaining material. A chain ends
//! with a feed straight up to [`STANDOFF`] above the bound under its last location (at most the
//! stock top), from where the rapid retract meets no material. This operation only removes
//! material, so bounds of the material before it hold throughout.

use crate::Chain;
use crate::rest3d::HEIGHT_MARGIN;
use crate::rest3d::Rest;
use crate::rest3d::STANDOFF;
use pathcraft_geom::Vec3;
use pathcraft_tool::Tool;

/// The most locations the decision samples in one operation (bounded work, AGENTS.md rule 3).
pub(super) const MAX_SAMPLES: usize = 20_000_000;

/// The runs of `chain` (cutter locations joined by straight moves) where the cutter cuts more
/// than [`HEIGHT_MARGIN`] of the leftover, each grown by one location on either side. The moves are
/// sampled at most a heightfield cell apart for the decision; a run keeps the chain's own
/// locations and starts and ends on its moves, which it follows unchanged. `None` when the
/// samples would pass `budget` (decremented by the samples taken).
pub(super) fn split(
    chain: &[Vec3],
    rest: &Rest<'_>,
    tool: &Tool,
    budget: &mut usize,
) -> Option<Vec<Vec<Vec3>>> {
    let radius = tool.effective_diameter() / 2.0;
    let step = {
        let c = rest.field.cell_size();
        c.x.min(c.y)
    };
    // (location, whether it is the chain's own).
    let mut dense: Vec<(Vec3, bool)> = Vec::new();
    if let Some(&first) = chain.first() {
        dense.push((first, true));
    }
    for w in chain.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = ((b.xy() - a.xy()).length() / step).ceil().max(1.0);
        if !(n.is_finite() && n <= *budget as f64) {
            return None;
        }
        let n = n as usize;
        *budget -= n;
        for i in 1..n {
            dense.push((a + (b - a) * (i as f64 / n as f64), false));
        }
        dense.push((b, true));
    }
    let cuts: Vec<bool> = dense
        .iter()
        .map(|&(p, _)| cuts_leftover(p, rest, tool, radius))
        .collect();
    let keep = |i: usize| {
        let at = |k: Option<usize>| k.and_then(|k| cuts.get(k)).copied().unwrap_or(false);
        at(Some(i)) || at(i.checked_sub(1)) || at(i.checked_add(1))
    };
    let mut out: Vec<Vec<Vec3>> = Vec::new();
    // The run being built and its last location (kept until the run ends, an own one or not).
    let mut run: Vec<Vec3> = Vec::new();
    let mut tail: Option<Vec3> = None;
    for (i, &(p, own)) in dense.iter().enumerate() {
        if keep(i) {
            if run.is_empty() || own {
                run.push(p);
                tail = None;
            } else {
                tail = Some(p);
            }
        } else if !run.is_empty() {
            run.extend(tail.take());
            out.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        run.extend(tail.take());
        out.push(run);
    }
    Some(out)
}

/// Whether the cutter with its tip at `p` cuts more than [`HEIGHT_MARGIN`] of the material at some
/// heightfield cell centre within its footprint.
fn cuts_leftover(p: Vec3, rest: &Rest<'_>, tool: &Tool, radius: f64) -> bool {
    let f = &rest.field;
    let (nx, ny) = f.dims();
    let (o, c) = (f.origin(), f.cell_size());
    // Centre k at o + (k + 0.5)·c.
    let span = |lo: f64, hi: f64, o: f64, d: f64, n: usize| -> Option<(usize, usize)> {
        let first = ((lo - o) / d - 0.5).ceil().max(0.0);
        let last = ((hi - o) / d - 0.5).floor().min(n as f64 - 1.0);
        (first <= last).then_some((first as usize, last as usize))
    };
    let (Some((i0, i1)), Some((j0, j1))) = (
        span(p.x - radius, p.x + radius, o.x, c.x, nx),
        span(p.y - radius, p.y + radius, o.y, c.y, ny),
    ) else {
        return false;
    };
    for j in j0..=j1 {
        for i in i0..=i1 {
            let (Some(q), Some(top)) = (f.centre(i, j), f.top(i, j)) else {
                continue;
            };
            let Some(h) = tool.profile((q - p.xy()).length()) else {
                continue;
            };
            if top - (p.z + h) > HEIGHT_MARGIN {
                return true;
            }
        }
    }
    false
}

/// The chains of the kept runs: each entered over the bound of the material under the cutter at
/// its start and left by a feed up to [`STANDOFF`] above the bound under its end.
pub(super) fn chains(runs: Vec<Vec<Vec3>>, rest: &Rest<'_>, radius: f64) -> Vec<Chain> {
    let stock_top = rest.material.stock().max.z;
    runs.into_iter()
        .filter_map(|mut points| {
            let first = *points.first()?;
            let last = *points.last()?;
            let leave = (rest.top_under(last.xy(), radius) + STANDOFF).min(stock_top);
            if last.z < leave {
                points.push(Vec3::new(last.x, last.y, leave));
            }
            // A single location above the material cuts nothing.
            if points.len() < 2 {
                return None;
            }
            let material_top = rest.top_under(first.xy(), radius);
            Some((points, material_top))
        })
        .enumerate()
        .map(|(group, (points, material_top))| Chain {
            enters_material: points.first().is_some_and(|p| p.z < material_top),
            points,
            bends: vec![],
            material_top,
            dwell: None,
            group,
            entry_room: 0.0,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        })
        .collect()
}
