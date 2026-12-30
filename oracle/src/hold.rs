//! Parts held by their tabs (docs/oracle.md §2, step 4b; issue #335): a job that declares
//! profile tabs wants every part beside them still joined to the stock when the program ends.
//! The check reads the final stock, the declared tabs (their tool-centre span, radius and top)
//! and the part; it never looks at where the program put its tabs.
//!
//! A part is held at level `L` (a tab's top) when its material at `L` reaches the edge of the
//! stock through material at `L`: the cells whose final height is at least `L − slack`, joined
//! through their four edge neighbours. The stock's edge is every stock cell beside a cell that
//! never held stock (or at the grid's border); the clamped stock and the scrap frame joined to
//! it are what holds a part. Every component of material at `L` that lies within one cell of a
//! tab's tool-centre span grown by its radius, holds part material at `L` and does not reach
//! the edge is a part cut free. Material is only ever removed, so the final stock is the stock
//! in which a part is least held.
//!
//! A triangular tab (D149; oracle.md §2 step 4d) nowhere stands at its top across the slot. A
//! cell of its footprint that stands as its triangle says (within `slack` of the tab's
//! material, [`IgnoreRegion::tab_floor`], where the material and the cell both stand more than
//! `slack` above the tab's base) is material at the tab's top; every other cell keeps its
//! height.
//!
//! Source: connected-component labelling of a thresholded image by flood fill with
//! 4-connectivity (Rosenfeld and Pfaltz, "Sequential operations in digital picture processing",
//! J. ACM 13(4), 1966). The thresholds of all tab tops are taken in descending order in one
//! incremental flood: the sets above them are nested, so a cell joined to the edge at one level
//! stays joined at every lower one (the threshold decomposition behind component trees:
//! Salembier, Oliveras and Garrido, "Antiextensive connected operators for image and sequence
//! processing", IEEE Trans. Image Processing 7(4), 1998). Each cell is reached once, whatever
//! the number of levels.

use crate::heightmap::Heightmap;
use crate::input::IgnoreRegion;
use crate::input::segment_d2;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;

/// Cells between two cancellation checks.
const CHECK_EVERY: usize = 4096;

/// A part the job holds with tabs that the final stock leaves cut free.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unheld {
    /// The tab top the part was judged at (WCS z, mm).
    pub level: f64,
    /// The part's cell nearest the tab that found it: centre and final height.
    pub at: [f64; 3],
    /// The area of the free material at `level` (mm²).
    pub area_mm2: f64,
    /// The blame tag of the deepest cut within the tab's reach (0: none), for the line.
    pub cut_tag: u32,
    /// The blame tags of the cuts that took the tab's own material (its body,
    /// [`IgnoreRegion::contains`]) below its top, each once, in program order: the cuts to
    /// name.
    pub tab_tags: Vec<u32>,
}

/// Why the check could not run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HoldError {
    Cancelled,
    /// More cells than a `u32` index holds.
    TooLarge(usize),
}

impl From<Cancelled> for HoldError {
    fn from(_: Cancelled) -> Self {
        HoldError::Cancelled
    }
}

/// The cells of a triangular tab's footprint with its material there and the lowest final stock
/// still within `slack` of it ([`IgnoreRegion::tab_floor`]): `(cell index, surface, floor)`,
/// row-major. Empty for every other region.
pub(crate) fn triangle_cells(
    g: &crate::heightmap::Grid,
    region: &IgnoreRegion,
    slack: f64,
    cancel: &Cancel,
) -> Result<Vec<(usize, f64, f64)>, Cancelled> {
    let mut out = Vec::new();
    let (Some((span, radius)), Some(_)) = (region.tab(), region.triangle()) else {
        return Ok(out);
    };
    let (mut x0, mut x1, mut y0, mut y1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for p in span {
        x0 = x0.min(p[0]);
        x1 = x1.max(p[0]);
        y0 = y0.min(p[1]);
        y1 = y1.max(p[1]);
    }
    let (i_lo, i_hi) = g.i_range(x0 - radius, x1 + radius);
    let (j_lo, j_hi) = g.j_range(y0 - radius, y1 + radius);
    for j in j_lo..j_hi {
        cancel.check()?;
        for i in i_lo..i_hi {
            if let Some((surface, floor)) = region.tab_floor(g.cx(i), g.cy(j), slack) {
                out.push((j * g.nx + i, surface, floor));
            }
        }
    }
    Ok(out)
}

/// The smallest `f32` not below `v`.
fn f32_at_least(v: f64) -> f32 {
    let f = v as f32;
    if f64::from(f) < v { f.next_up() } else { f }
}

/// The parts the declared tabs should hold and the final stock leaves free. `part_h` is the
/// part's height per cell (row-major, as the heightmap); `slack` is how far below a tab's top
/// the stock may stand and still hold at it. Regions other than well-formed tabs with a top
/// are not tabs and are ignored here (malformed ones are `invalid_input` elsewhere).
pub(crate) fn unheld_parts(
    hm: &Heightmap,
    part_h: &[f32],
    regions: &[IgnoreRegion],
    slack: f64,
    cancel: &Cancel,
) -> Result<Vec<Unheld>, HoldError> {
    let tabs: Vec<(&[[f64; 2]], f64, f64, &IgnoreRegion)> = regions
        .iter()
        .filter(|r| r.is_valid())
        .filter_map(|r| {
            let (span, radius) = r.tab()?;
            Some((span, radius, r.top?, r))
        })
        .collect();
    if tabs.is_empty() {
        return Ok(Vec::new());
    }
    let g = hm.grid;
    let n = g.cells();
    if u32::try_from(n).is_err() {
        return Err(HoldError::TooLarge(n));
    }
    let raw = hm.heights();
    // A triangular tab (D149) stands below its top by its shape. Each of its cells that stands
    // as its triangle says holds as a rectangular tab's cell at the top does: it counts as
    // material up to the tab's top. A cell cut lower than that keeps its height.
    let mut lifted: Option<Vec<f32>> = None;
    for &(_, _, top, region) in &tabs {
        let Some((base, _)) = region.triangle() else {
            continue;
        };
        for (k, surface, floor) in triangle_cells(&g, region, slack, cancel)? {
            let Some(hk) = raw.get(k).map(|&v| f64::from(v)) else {
                continue;
            };
            // The model has material here, the cell stands within `slack` of it, and stands
            // above the base itself: a cell cut through never holds.
            if surface - base > slack && hk >= floor && hk - base > slack && hk < top {
                let hs = lifted.get_or_insert_with(|| raw.to_vec());
                if let Some(v) = hs.get_mut(k) {
                    // Rounded up, so that the cell is solid at the top itself.
                    *v = f32_at_least(top);
                }
            }
        }
    }
    let h: &[f32] = lifted.as_deref().unwrap_or(raw);
    let mut levels: Vec<f64> = tabs.iter().map(|t| t.2).collect();
    levels.sort_by(|a, b| b.total_cmp(a));
    levels.dedup();
    let thr: Vec<f64> = levels.iter().map(|l| l - slack).collect();
    let height = |k: usize| -> f64 { h.get(k).map_or(f64::NEG_INFINITY, |&v| v as f64) };
    let solid = |k: usize, t: f64| -> bool { height(k) >= t };
    let neighbours = |k: usize| -> [Option<usize>; 4] {
        let (i, j) = (k % g.nx, k / g.nx);
        [
            (i > 0).then(|| k - 1),
            (i + 1 < g.nx).then(|| k + 1),
            (j > 0).then(|| k - g.nx),
            (j + 1 < g.ny).then(|| k + g.nx),
        ]
    };
    let on_edge = |k: usize| -> bool {
        if !height(k).is_finite() {
            return false;
        }
        let nb = neighbours(k);
        nb.iter()
            .any(|q| q.is_none_or(|q| height(q) == f64::NEG_INFINITY))
    };

    // Each cell in the bucket of the highest level it is solid at (counting sort).
    let first = |k: usize| -> usize {
        let hk = height(k);
        thr.partition_point(|&t| hk < t)
    };
    let mut start = vec![0usize; levels.len() + 1];
    for k in 0..n {
        if k % CHECK_EVERY == CHECK_EVERY - 1 {
            cancel.check()?;
        }
        if let Some(s) = start.get_mut(first(k)) {
            *s += 1;
        }
    }
    let mut acc = 0usize;
    for s in start.iter_mut() {
        let c = *s;
        *s = acc;
        acc += c;
    }
    let mut fill = start.clone();
    let mut order = vec![0u32; acc];
    for k in 0..n {
        if k % CHECK_EVERY == CHECK_EVERY - 1 {
            cancel.check()?;
        }
        if let Some(pos) = fill.get_mut(first(k)) {
            if let Some(o) = order.get_mut(*pos) {
                // `n` fits a u32 (checked above).
                *o = k as u32;
            }
            *pos += 1;
        }
    }

    let mut reached = vec![false; n];
    let mut reported = vec![false; n];
    let mut out = Vec::new();
    let mut work = 0usize;
    for (li, (&level, &t)) in levels.iter().zip(&thr).enumerate() {
        // Join the cells solid from this level on, then flood from every joined cell.
        let (a, b) = (
            start.get(li).copied().unwrap_or(0),
            start.get(li + 1).copied().unwrap_or(0),
        );
        let mut stack = Vec::new();
        for &k in order.get(a..b).unwrap_or(&[]) {
            let k = k as usize;
            let joined = on_edge(k)
                || neighbours(k)
                    .iter()
                    .flatten()
                    .any(|&q| reached.get(q) == Some(&true));
            if joined
                && let Some(r) = reached.get_mut(k)
                && !*r
            {
                *r = true;
                stack.push(k);
            }
        }
        while let Some(k) = stack.pop() {
            work += 1;
            if work.is_multiple_of(CHECK_EVERY) {
                cancel.check()?;
            }
            for q in neighbours(k).into_iter().flatten() {
                if solid(q, t)
                    && let Some(r) = reached.get_mut(q)
                    && !*r
                {
                    *r = true;
                    stack.push(q);
                }
            }
        }

        // Judge every tab of this level: the material beside it that is not joined to the edge.
        for &(span, radius, _, region) in tabs.iter().filter(|tab| tab.2 == level) {
            let reach = radius + g.cell;
            let r2 = reach * reach;
            let (mut x0, mut x1, mut y0, mut y1) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            for p in span {
                x0 = x0.min(p[0]);
                x1 = x1.max(p[0]);
                y0 = y0.min(p[1]);
                y1 = y1.max(p[1]);
            }
            let (i_lo, i_hi) = g.i_range(x0 - reach, x1 + reach);
            let (j_lo, j_hi) = g.j_range(y0 - reach, y1 + reach);
            let mut deepest = (f64::INFINITY, 0u32);
            let mut tab_tags = std::collections::BTreeSet::new();
            let mut found: Vec<Unheld> = Vec::new();
            for j in j_lo..j_hi {
                cancel.check()?;
                let y = g.cy(j);
                for i in i_lo..i_hi {
                    let x = g.cx(i);
                    let near = span.windows(2).any(|w| match w {
                        [p, q] => segment_d2([x, y], *p, *q) <= r2,
                        _ => false,
                    });
                    if !near {
                        continue;
                    }
                    let k = j * g.nx + i;
                    let hk = height(k);
                    if !solid(k, t) {
                        if hk.is_finite()
                            && let Some((_, tag)) = hm.cell(i, j)
                        {
                            if hk < deepest.0 {
                                deepest = (hk, tag);
                            }
                            if tag != 0 && region.contains(x, y) {
                                tab_tags.insert(tag);
                            }
                        }
                        continue;
                    }
                    if reached.get(k) != Some(&false) || reported.get(k) != Some(&false) {
                        continue;
                    }
                    // A free component: flood it, and keep it if it holds part material.
                    let mut cells = 0u64;
                    let mut holds_part = false;
                    let mut stack = vec![k];
                    if let Some(r) = reported.get_mut(k) {
                        *r = true;
                    }
                    while let Some(c) = stack.pop() {
                        work += 1;
                        if work.is_multiple_of(CHECK_EVERY) {
                            cancel.check()?;
                        }
                        cells += 1;
                        holds_part |= part_h.get(c).is_some_and(|&p| p as f64 >= t);
                        for q in neighbours(c).into_iter().flatten() {
                            if solid(q, t)
                                && reached.get(q) == Some(&false)
                                && let Some(r) = reported.get_mut(q)
                                && !*r
                            {
                                *r = true;
                                stack.push(q);
                            }
                        }
                    }
                    if holds_part {
                        found.push(Unheld {
                            level,
                            at: [x, y, raw.get(k).map_or(hk, |&v| f64::from(v))],
                            area_mm2: cells as f64 * g.cell * g.cell,
                            cut_tag: 0,
                            tab_tags: Vec::new(),
                        });
                    }
                }
            }
            for mut u in found {
                u.cut_tag = deepest.1;
                u.tab_tags = tab_tags.iter().copied().collect();
                out.push(u);
            }
        }
    }
    Ok(out)
}
