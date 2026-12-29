//! Scrap: stock that a through-cut separates from the part (D162; docs/oracle.md §2, step 4c).
//! A part cut out of a plate leaves the plate's frame, and a hole cut through it leaves its
//! slug: material the part no longer holds, which nothing asks to finish. Such stock is an
//! info finding with its area and leaves the coverage share; leftover on the part's side of the
//! cut is judged as before.
//!
//! The final stock is read as columns. A column is cut through where its stock stands at most
//! `slack` above the stock's bottom (the leftover check's own allowance for "reached", D162, so
//! no new number) or never held stock. The rest is material, joined through the four edge
//! neighbours of each cell. A declared profile tab's material (its body, [`IgnoreRegion::contains`])
//! counts as cut through: the tab is broken when the part is taken out, so the frame it joins
//! to the part is still scrap. Every component of material that has no cell over the part's
//! footprint (a finite part height) is scrap. A part with no cell on the grid has nothing to be
//! separated from, and no stock is scrap.
//!
//! Source: connected-component labelling of a thresholded image by flood fill with
//! 4-connectivity (Rosenfeld and Pfaltz, "Sequential operations in digital picture processing",
//! J. ACM 13(4), 1966).

use crate::heightmap::Heightmap;
use crate::input::IgnoreRegion;
use crate::input::RegionShape;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;

/// Cells between two cancellation checks.
const CHECK_EVERY: usize = 4096;

/// The scrap of the final stock.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Scrap {
    /// For each cell, 1 + the index of its scrap component, or 0.
    of_cell: Vec<u32>,
    /// The number of scrap components.
    pub components: u32,
}

impl Scrap {
    /// The scrap component of cell `k`, if it is scrap.
    pub fn component(&self, k: usize) -> Option<u32> {
        self.of_cell.get(k).copied().and_then(|c| c.checked_sub(1))
    }
}

/// The scrap of `hm`'s final stock. `part_h` is the part's height per cell (row-major, as the
/// heightmap; not finite off the part), `bottom` the stock's bottom and `slack` how far above
/// it a column still counts as cut through. Only well-formed tabs (with any top) break their
/// bridge; other regions are ignored here.
pub(crate) fn scrap(
    hm: &Heightmap,
    part_h: &[f32],
    regions: &[IgnoreRegion],
    bottom: f64,
    slack: f64,
    cancel: &Cancel,
) -> Result<Scrap, Cancelled> {
    let g = hm.grid;
    let n = g.cells();
    let on_part = |k: usize| part_h.get(k).is_some_and(|p| p.is_finite());
    let mut out = Scrap {
        of_cell: vec![0; n],
        components: 0,
    };
    // Without a part on the grid nothing is separated from it.
    if !(0..n).any(on_part) {
        return Ok(out);
    }
    let tabs: Vec<&IgnoreRegion> = regions
        .iter()
        .filter(|r| r.is_valid() && matches!(r.shape, RegionShape::Tab { .. }))
        .collect();
    let h = hm.heights();
    let mut material = vec![false; n];
    for (k, m) in material.iter_mut().enumerate() {
        if k % CHECK_EVERY == CHECK_EVERY - 1 {
            cancel.check()?;
        }
        let hk = h.get(k).map_or(f64::NEG_INFINITY, |&v| f64::from(v));
        if !(hk.is_finite() && hk > bottom + slack) {
            continue;
        }
        let (x, y) = (g.cx(k % g.nx), g.cy(k / g.nx));
        *m = !tabs.iter().any(|t| t.contains(x, y));
    }
    let neighbours = |k: usize| -> [Option<usize>; 4] {
        let (i, j) = (k % g.nx, k / g.nx);
        [
            (i > 0).then(|| k - 1),
            (i + 1 < g.nx).then(|| k + 1),
            (j > 0).then(|| k - g.nx),
            (j + 1 < g.ny).then(|| k + g.nx),
        ]
    };
    let mut seen = vec![false; n];
    let mut work = 0usize;
    for start in 0..n {
        if start % CHECK_EVERY == CHECK_EVERY - 1 {
            cancel.check()?;
        }
        if !material.get(start).copied().unwrap_or(false)
            || seen.get(start).copied().unwrap_or(true)
        {
            continue;
        }
        if let Some(s) = seen.get_mut(start) {
            *s = true;
        }
        let mut cells = Vec::new();
        let mut stack = vec![start];
        let mut holds_part = false;
        while let Some(k) = stack.pop() {
            work += 1;
            if work.is_multiple_of(CHECK_EVERY) {
                cancel.check()?;
            }
            cells.push(k);
            holds_part |= on_part(k);
            for q in neighbours(k).into_iter().flatten() {
                if material.get(q) == Some(&true)
                    && let Some(s) = seen.get_mut(q)
                    && !*s
                {
                    *s = true;
                    stack.push(q);
                }
            }
        }
        if holds_part {
            continue;
        }
        // At most one component per cell, and the cells fit a u32 (a component is numbered
        // from 1 here); past that the stock stays judged as before.
        let Some(id) = out.components.checked_add(1).filter(|&c| c < u32::MAX) else {
            break;
        };
        out.components = id;
        for k in cells {
            if let Some(c) = out.of_cell.get_mut(k) {
                *c = id;
            }
        }
    }
    Ok(out)
}
