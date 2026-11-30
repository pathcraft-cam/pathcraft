//! The material a profile with tabs leaves at the tab top, and what of it is joined to the
//! stock around the cut.
//!
//! Source: no published algorithm beyond the flood fill (e.g. Foley et al., "Computer Graphics:
//! Principles and Practice", 2nd ed., §19.5, seed fill on a raster). Below the tab top the tool
//! cuts every stretch between the tabs; what it reaches is everything within its radius of
//! those stretches. The material is the rest. A part is held when its material is connected to
//! the stock outside every cut through land at least the least bridge wide: the test is run on
//! the material *less half the least bridge at every edge* (the cuts grown by that much), where
//! land narrower than the bridge has vanished. Whether a tab bridges cannot be told from the
//! tab alone: it may face another tab, so that two parts hold only one another, or another
//! path may cut the stock behind it.
//!
//! The raster's cells are a quarter of the least bridge, or larger when the cut is too large
//! for [`MAX_CELLS`]. A cell is cut when its centre is within the grown radius of a cut
//! stretch, so land narrower than the bridge never connects; land wider by less than about two
//! cells may not either. The frame is everything outside the raster, which reaches beyond every
//! grown cut: the stock is taken to go on around the cut.

use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;

/// Most cells of the raster.
pub(super) const MAX_CELLS: usize = 8_000_000;
/// Most cell rows and cells written when the cuts are drawn.
const MAX_WORK: u64 = 4_000_000_000;
/// Cuts drawn between two checks of the cancellation token.
const CHECK_EDGES: usize = 256;

/// Why the material could not be looked at.
#[derive(Debug)]
pub(super) enum LandError {
    Cancelled,
    /// The cuts are too many or too long to draw.
    TooLarge,
}

/// The material joined to the frame, as a raster.
pub(super) struct Land {
    min: Vec2,
    /// The side of a cell (mm).
    pub cell: f64,
    nx: usize,
    ny: usize,
    /// Per cell, row by row: uncut and connected to the frame.
    joined: Vec<bool>,
}

impl Land {
    /// The material around `cuts` (tool-centre edges) that no cut reaches within `reach` mm
    /// (the tool radius plus half the least bridge) and that is connected to the frame, on
    /// cells of `cell` mm or larger.
    pub fn new(
        cuts: &[(Vec2, Vec2)],
        reach: f64,
        cell: f64,
        cancel: &Cancel,
    ) -> Result<Land, LandError> {
        let (mut lo, mut hi) = (
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for &(a, b) in cuts {
            for p in [a, b] {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        if cuts.is_empty() {
            (lo, hi) = (Vec2::ZERO, Vec2::ZERO);
        }
        let sane = reach > 0.0
            && reach.is_finite()
            && cell > 0.0
            && cell.is_finite()
            && (hi - lo).length().is_finite();
        if !sane {
            return Err(LandError::TooLarge);
        }
        // The cells: as asked, or as large as the cap needs. A band of three cells beyond the
        // grown cuts is never cut.
        let (w, h) = (hi.x - lo.x + 2.0 * reach, hi.y - lo.y + 2.0 * reach);
        let cell = cell.max((w * h / (MAX_CELLS as f64 * 0.9)).sqrt());
        let pad = reach + 3.0 * cell;
        let min = Vec2::new(lo.x - pad, lo.y - pad);
        let count = |extent: f64| ((extent + 2.0 * pad) / cell).ceil() as usize;
        let (nx, ny) = (count(hi.x - lo.x).max(1), count(hi.y - lo.y).max(1));
        if nx.saturating_mul(ny) > 2 * MAX_CELLS {
            return Err(LandError::TooLarge);
        }
        let mut cut = vec![false; nx * ny];
        let mut work = MAX_WORK;
        for (i, &(a, b)) in cuts.iter().enumerate() {
            if i % CHECK_EDGES == 0 {
                cancel.check().map_err(|_| LandError::Cancelled)?;
            }
            draw(&mut cut, nx, ny, min, cell, a, b, reach, &mut work).ok_or(LandError::TooLarge)?;
        }
        // From the cells on the raster's edge, through uncut cells.
        let mut joined = vec![false; nx * ny];
        let mut stack: Vec<usize> = Vec::new();
        let enter = |k: usize, joined: &mut Vec<bool>, stack: &mut Vec<usize>| {
            if cut.get(k) == Some(&false)
                && let Some(j) = joined.get_mut(k)
                && !*j
            {
                *j = true;
                stack.push(k);
            }
        };
        for ix in 0..nx {
            enter(ix, &mut joined, &mut stack);
            enter((ny - 1) * nx + ix, &mut joined, &mut stack);
        }
        for iy in 0..ny {
            enter(iy * nx, &mut joined, &mut stack);
            enter(iy * nx + nx - 1, &mut joined, &mut stack);
        }
        let mut steps = 0usize;
        while let Some(k) = stack.pop() {
            steps += 1;
            if steps.is_multiple_of(1 << 16) {
                cancel.check().map_err(|_| LandError::Cancelled)?;
            }
            let (ix, iy) = (k % nx, k / nx);
            if ix > 0 {
                enter(k - 1, &mut joined, &mut stack);
            }
            if ix + 1 < nx {
                enter(k + 1, &mut joined, &mut stack);
            }
            if iy > 0 {
                enter(k - nx, &mut joined, &mut stack);
            }
            if iy + 1 < ny {
                enter(k + nx, &mut joined, &mut stack);
            }
        }
        Ok(Land {
            min,
            cell,
            nx,
            ny,
            joined,
        })
    }

    /// Whether the material at `p` is joined to the frame. A point outside the raster is the
    /// frame's.
    pub fn joined(&self, p: Vec2) -> bool {
        let (x, y) = (
            ((p.x - self.min.x) / self.cell).floor(),
            ((p.y - self.min.y) / self.cell).floor(),
        );
        let inside = x >= 0.0 && y >= 0.0 && x < self.nx as f64 && y < self.ny as f64;
        if !inside {
            return p.x.is_finite() && p.y.is_finite();
        }
        self.joined
            .get(y as usize * self.nx + x as usize)
            .copied()
            .unwrap_or(false)
    }
}

/// Marks the cells whose centre is within `reach` of the segment `a b`: row by row, the cells
/// between the leftmost and the rightmost point of the capsule on the row's centre line (the
/// two end discs and the band between them). `None` when `work` is spent.
#[allow(clippy::too_many_arguments)]
fn draw(
    cut: &mut [bool],
    nx: usize,
    ny: usize,
    min: Vec2,
    cell: f64,
    a: Vec2,
    b: Vec2,
    reach: f64,
    work: &mut u64,
) -> Option<()> {
    let d = b - a;
    let len = d.length();
    // The band's corners, in order around it.
    let n = if len > 0.0 {
        d.perp() * (reach / len)
    } else {
        Vec2::ZERO
    };
    let quad = [a + n, b + n, b - n, a - n];
    let row = |y: f64| ((y - min.y) / cell - 0.5).max(0.0);
    let first = row(a.y.min(b.y) - reach).ceil() as usize;
    let last = (row(a.y.max(b.y) + reach).floor() as usize).min(ny.saturating_sub(1));
    for iy in first..=last {
        *work = work.checked_sub(1)?;
        let y = min.y + (iy as f64 + 0.5) * cell;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in [a, b] {
            let dy = y - c.y;
            if dy.abs() <= reach {
                let half = (reach * reach - dy * dy).sqrt();
                lo = lo.min(c.x - half);
                hi = hi.max(c.x + half);
            }
        }
        for k in 0..4 {
            let (Some(&p), Some(&q)) = (quad.get(k), quad.get((k + 1) % 4)) else {
                continue;
            };
            if (p.y - y) * (q.y - y) > 0.0 {
                continue; // both ends on one side of the row
            }
            if p.y == q.y {
                lo = lo.min(p.x.min(q.x));
                hi = hi.max(p.x.max(q.x));
            } else {
                let x = p.x + (q.x - p.x) * ((y - p.y) / (q.y - p.y));
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        if lo > hi {
            continue;
        }
        let col = |x: f64| (x - min.x) / cell - 0.5;
        let x0 = col(lo).ceil().max(0.0) as usize;
        let x1 = col(hi).floor();
        if x1 < 0.0 {
            continue;
        }
        let x1 = (x1 as usize).min(nx.saturating_sub(1));
        if x0 > x1 {
            continue;
        }
        *work = work.checked_sub((x1 - x0 + 1) as u64)?;
        if let Some(cells) = cut.get_mut(iy * nx + x0..=iy * nx + x1) {
            cells.fill(true);
        }
    }
    Some(())
}
