//! The material a profile with tabs leaves at the tab top, and what of it is joined to the
//! stock the cut leaves around it.
//!
//! Source: no published algorithm beyond the flood fill and the scan-line polygon fill (e.g.
//! Foley et al., "Computer Graphics: Principles and Practice", 2nd ed., §19.5 seed fill and
//! §3.6 scan conversion of polygons). Below the tab top the tool cuts every stretch between
//! the tabs; what it reaches is everything within its radius of those stretches. The material
//! is the stock box less that. A part is held when its material is connected to the *frame*
//! through land at least the least bridge wide: the test is run on the material *less half the
//! least bridge at every edge* (the cuts grown by that much), where land narrower than the
//! bridge has vanished. Whether a tab bridges cannot be told from the tab alone: it may face
//! another tab, so that two parts hold only one another, or another path may cut the stock
//! behind it.
//!
//! The frame is the stock the cut leaves around the pieces: the cells inside the stock box,
//! outside every piece's outline and outside every slot (the paths as if they had no tabs,
//! grown alike), that are connected through such cells to the raster's edge. The raster covers
//! the grown slots and a band around them, cut off half the least bridge inside the stock box
//! (a rim of stock narrower than the bridge is no land either): its edge is either the
//! stock's, or stock that goes on. What a tab leaves in a slot is no frame, and neither is the
//! web between two parts. A cut that takes all the stock around the pieces leaves no frame, and
//! nothing is joined.
//!
//! The raster's cells are a quarter of the least bridge, or larger when the cut is too large
//! for [`MAX_CELLS`]. A cell is cut when its centre is within the grown radius of a cut
//! stretch, so land narrower than the bridge never connects; land wider by less than about two
//! cells may not either.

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
    /// Whether the cut leaves any frame.
    pub framed: bool,
}

/// What [`Land::new`] looks at.
pub(super) struct Cut<'a> {
    /// The tool-centre edges cut below the tab top.
    pub cuts: &'a [(Vec2, Vec2)],
    /// Every tool-centre edge of the paths, the tabs' spans included.
    pub slots: &'a [(Vec2, Vec2)],
    /// The outlines (closed polygons) of the pieces that must stay joined.
    pub pieces: &'a [Vec<Vec2>],
    /// The stock box in the plane.
    pub stock: (Vec2, Vec2),
    /// The tool radius plus half the least bridge (mm).
    pub reach: f64,
    /// Half the least bridge (mm): what the material loses at the stock's edge, as at a cut.
    pub edge: f64,
    /// The cells' side (mm), unless the cut needs larger ones.
    pub cell: f64,
}

impl Land {
    /// The material of `c.stock` that no cut reaches within `c.reach` and that is connected
    /// to the frame (module docs).
    pub fn new(c: &Cut, cancel: &Cancel) -> Result<Land, LandError> {
        let (reach, cell) = (c.reach, c.cell);
        let (mut lo, mut hi) = (
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for &(a, b) in c.slots {
            for p in [a, b] {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        if c.slots.is_empty() {
            (lo, hi) = (c.stock.0, c.stock.0);
        }
        let sane = reach > 0.0
            && reach.is_finite()
            && cell > 0.0
            && cell.is_finite()
            && (hi - lo).length().is_finite()
            && (c.stock.1 - c.stock.0).length().is_finite();
        if !sane {
            return Err(LandError::TooLarge);
        }
        // The cells: as asked, or as large as the cap needs. The raster reaches three cells
        // beyond the grown slots, and no further than the stock.
        let (w, h) = (hi.x - lo.x + 2.0 * reach, hi.y - lo.y + 2.0 * reach);
        let cell = cell.max((w * h / (MAX_CELLS as f64 * 0.9)).sqrt());
        let pad = reach + 3.0 * cell;
        let edge = if c.edge.is_finite() {
            c.edge.max(0.0)
        } else {
            0.0
        };
        let min = Vec2::new(
            (lo.x - pad).max(c.stock.0.x + edge),
            (lo.y - pad).max(c.stock.0.y + edge),
        );
        let max = Vec2::new(
            (hi.x + pad).min(c.stock.1.x - edge),
            (hi.y + pad).min(c.stock.1.y - edge),
        );
        // Whole cells within the stock; none when the cut lies outside it.
        let count = |extent: f64| (extent / cell).floor().max(0.0) as usize;
        let (nx, ny) = (count(max.x - min.x), count(max.y - min.y));
        if nx.saturating_mul(ny) > 2 * MAX_CELLS {
            return Err(LandError::TooLarge);
        }
        let mut land = Land {
            min,
            cell,
            nx,
            ny,
            joined: vec![false; nx * ny],
            framed: false,
        };
        if nx == 0 || ny == 0 {
            return Ok(land);
        }
        let mut work = MAX_WORK;
        let mut cut = vec![false; nx * ny];
        // No frame in a slot or in a piece.
        let mut taken = vec![false; nx * ny];
        for (mask, edges) in [(&mut cut, c.cuts), (&mut taken, c.slots)] {
            for (i, &(a, b)) in edges.iter().enumerate() {
                if i % CHECK_EDGES == 0 {
                    cancel.check().map_err(|_| LandError::Cancelled)?;
                }
                draw(mask, nx, ny, min, cell, a, b, reach, &mut work).ok_or(LandError::TooLarge)?;
            }
        }
        for outline in c.pieces {
            cancel.check().map_err(|_| LandError::Cancelled)?;
            fill(&mut taken, nx, ny, min, cell, outline, &mut work).ok_or(LandError::TooLarge)?;
        }
        // The frame: from the raster's edge through cells that are neither.
        let mut frame = vec![false; nx * ny];
        let mut stack: Vec<usize> = Vec::new();
        let enter = |open: &dyn Fn(usize) -> bool,
                     k: usize,
                     seen: &mut Vec<bool>,
                     stack: &mut Vec<usize>| {
            if open(k)
                && let Some(j) = seen.get_mut(k)
                && !*j
            {
                *j = true;
                stack.push(k);
            }
        };
        let spread = |open: &dyn Fn(usize) -> bool,
                      seen: &mut Vec<bool>,
                      stack: &mut Vec<usize>|
         -> Result<(), LandError> {
            let mut steps = 0usize;
            while let Some(k) = stack.pop() {
                steps += 1;
                if steps.is_multiple_of(1 << 16) {
                    cancel.check().map_err(|_| LandError::Cancelled)?;
                }
                let (ix, iy) = (k % nx, k / nx);
                if ix > 0 {
                    enter(open, k - 1, seen, stack);
                }
                if ix + 1 < nx {
                    enter(open, k + 1, seen, stack);
                }
                if iy > 0 {
                    enter(open, k - nx, seen, stack);
                }
                if iy + 1 < ny {
                    enter(open, k + nx, seen, stack);
                }
            }
            Ok(())
        };
        let waste = |k: usize| taken.get(k) == Some(&false);
        for ix in 0..nx {
            enter(&waste, ix, &mut frame, &mut stack);
            enter(&waste, (ny - 1) * nx + ix, &mut frame, &mut stack);
        }
        for iy in 0..ny {
            enter(&waste, iy * nx, &mut frame, &mut stack);
            enter(&waste, iy * nx + nx - 1, &mut frame, &mut stack);
        }
        spread(&waste, &mut frame, &mut stack)?;
        land.framed = frame.iter().any(|f| *f);
        // What is joined: from the frame through uncut cells.
        let uncut = |k: usize| cut.get(k) == Some(&false);
        for (k, f) in frame.iter().enumerate() {
            if *f {
                enter(&uncut, k, &mut land.joined, &mut stack);
            }
        }
        spread(&uncut, &mut land.joined, &mut stack)?;
        Ok(land)
    }

    /// Whether the material at `p` is joined to the frame.
    pub fn joined(&self, p: Vec2) -> bool {
        let (x, y) = (
            ((p.x - self.min.x) / self.cell).floor(),
            ((p.y - self.min.y) / self.cell).floor(),
        );
        let inside = x >= 0.0 && y >= 0.0 && x < self.nx as f64 && y < self.ny as f64;
        inside
            && self
                .joined
                .get(y as usize * self.nx + x as usize)
                .copied()
                .unwrap_or(false)
    }
}

/// Marks the cells whose centre is inside the closed polygon `outline` (even-odd), row by row
/// between the outline's crossings of the row's centre line. `None` when `work` is spent.
fn fill(
    mask: &mut [bool],
    nx: usize,
    ny: usize,
    min: Vec2,
    cell: f64,
    outline: &[Vec2],
    work: &mut u64,
) -> Option<()> {
    let n = outline.len();
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in outline {
        y0 = y0.min(p.y);
        y1 = y1.max(p.y);
    }
    if n < 3 || !(y0.is_finite() && y1.is_finite()) {
        return Some(());
    }
    let row = |y: f64| ((y - min.y) / cell - 0.5).max(0.0);
    let first = row(y0).ceil() as usize;
    let last = (row(y1).floor() as usize).min(ny.saturating_sub(1));
    let mut xs: Vec<f64> = Vec::new();
    for iy in first..=last {
        *work = work.checked_sub(n as u64)?;
        let y = min.y + (iy as f64 + 0.5) * cell;
        xs.clear();
        for k in 0..n {
            let (Some(&p), Some(&q)) = (outline.get(k), outline.get((k + 1) % n)) else {
                continue;
            };
            if (p.y <= y) != (q.y <= y) {
                xs.push(p.x + (q.x - p.x) * ((y - p.y) / (q.y - p.y)));
            }
        }
        xs.sort_by(f64::total_cmp);
        for &[lo, hi] in xs.as_chunks::<2>().0 {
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
            if let Some(cells) = mask.get_mut(iy * nx + x0..=iy * nx + x1) {
                cells.fill(true);
            }
        }
    }
    Some(())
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
