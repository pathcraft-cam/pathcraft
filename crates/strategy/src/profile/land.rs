//! The material a profile with tabs leaves at the tab top, and which pieces of it are joined
//! to the frame: the stock the cut leaves around them.
//!
//! Source: no published algorithm beyond the flood fill and the scan-line polygon fill (e.g.
//! Foley et al., "Computer Graphics: Principles and Practice", 2nd ed., §19.5 seed fill and
//! §3.6 scan conversion of polygons). Below the tab top the tool cuts every stretch between
//! the tabs; what it reaches is everything within its radius of those stretches. The material
//! is the stock box less that. Whether a tab holds its part cannot be told from the tab alone:
//! it may face another tab, so that two parts hold only one another; another path may cut the
//! stock behind it; what it reaches may be loose scrap, a web between two parts or what is
//! left in a part's notch.
//!
//! *Land* is material at least the least bridge wide: the test runs on the material less half
//! the least bridge at every edge (the cuts grown by that much, the stock box shrunk by it),
//! where anything narrower has vanished.
//!
//! The *frame* is the land outside the box around the cut, inside the stock box: the box (with
//! sides along the axes) around every slot (the paths as if they had no tabs, swept by the
//! tool), every piece's outline and the allowance left on the parts. Every piece of it
//! counts. Nothing within the box is frame of itself: not a notch too narrow for the tool,
//! the fillet the tool leaves in an inside corner, the web between two parts or what a tab
//! leaves in a slot, and not the tongue left in an open notch or the web between two parts
//! cut on loops of their own, which a rule that takes only what the cut encloses would let
//! through. Stock within the box (between the parts of a sheet) holds when land joins it to
//! the frame. A cut whose box covers the stock leaves no frame.
//!
//! A part is *joined* when land connects it to the frame. A piece a cut would drop (the inside
//! of an inside profile, of a hole, of a closed curve) is judged by what of it lies beyond the
//! cut's own width, bit by connected bit: all the land of a bit must be joined, and a bit
//! without land (narrower than the least bridge) is too thin to be held, unless it lies
//! against the material around the outline (what the tool leaves in a corner is not dropped).
//!
//! The raster covers the slots and a band around them. Its cells are a quarter of the least
//! bridge, larger when the cut needs more than [`MAX_CELLS`] of them (above about 335 mm
//! square with a 6 mm tool), and never larger than the least bridge: beyond that the cut is
//! too large to judge. A cell is cut when its centre is within the grown radius of a cut
//! stretch, so material narrower than the bridge never connects; material wider by less than
//! about two cells may not either, and with larger cells that doubt grows with them. At the
//! cap the masks and the flood take a few hundred megabytes.

use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;

/// Most cells of the raster.
pub(super) const MAX_CELLS: usize = 8_000_000;
/// Most cell rows and cells written or read when the cuts and the pieces are drawn.
const MAX_WORK: u64 = 4_000_000_000;
/// Cuts drawn between two checks of the cancellation token.
const CHECK_EDGES: usize = 256;

/// Why the material could not be looked at.
#[derive(Debug)]
pub(super) enum LandError {
    Cancelled,
    /// The cut is too large for cells no larger than the least bridge, or its paths are too
    /// many to draw.
    TooLarge,
}

/// A piece that must stay joined to the frame.
pub(super) struct Shape {
    /// Its outline, a closed polygon.
    pub outline: Vec<Vec2>,
    /// The holes of a part, closed polygons: what is inside them is not the part.
    pub holes: Vec<Vec<Vec2>>,
    /// A selected region itself; else what a cut would drop.
    pub part: bool,
}

/// What became of a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// Land joins it to the frame (or the cut leaves nothing of it).
    Joined,
    /// It is not joined to the frame.
    Free,
    /// What the cut leaves of it is narrower than the least bridge.
    Thin,
}

/// What [`judge`] looks at.
pub(super) struct Cut<'a> {
    /// The tool-centre edges cut below the tab top.
    pub cuts: &'a [(Vec2, Vec2)],
    /// Every tool-centre edge of the paths, the tabs' spans included.
    pub slots: &'a [(Vec2, Vec2)],
    /// The pieces that must stay joined.
    pub pieces: &'a [Shape],
    /// Closed polygons that hold a part and what is left on it: no frame inside them.
    pub skins: &'a [Vec<Vec2>],
    /// The stock box in the plane.
    pub stock: (Vec2, Vec2),
    /// The radius the tool cuts (mm).
    pub radius: f64,
    /// The least bridge (mm).
    pub bridge: f64,
}

/// What the cut leaves.
pub(super) struct Land {
    /// The side of a cell (mm).
    pub cell: f64,
    /// Whether the cut leaves a frame.
    pub framed: bool,
    /// For every piece, in order.
    pub held: Vec<Held>,
}

/// The raster's frame of reference.
#[derive(Clone, Copy)]
struct Grid {
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
}

/// Which of the pieces of `c` the cut leaves joined to the frame (module docs).
pub(super) fn judge(c: &Cut, cancel: &Cancel) -> Result<Land, LandError> {
    let (lo0, hi0) = c.stock;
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
        (lo, hi) = (lo0, lo0);
    }
    let sane = c.radius > 0.0
        && c.radius.is_finite()
        && c.bridge > 0.0
        && c.bridge.is_finite()
        && (hi - lo).length().is_finite()
        && (hi0 - lo0).length().is_finite();
    if !sane {
        return Err(LandError::TooLarge);
    }
    let edge = 0.5 * c.bridge;
    let reach = c.radius + edge;
    // The cells: a quarter of the least bridge, or as large as the cap needs, and no larger
    // than the bridge.
    let (w, h) = (hi.x - lo.x + 2.0 * reach, hi.y - lo.y + 2.0 * reach);
    let (w, h) = (w.max(c.bridge), h.max(c.bridge));
    let cell = (0.25 * c.bridge).max((w * h / (MAX_CELLS as f64 * 0.9)).sqrt());
    if cell > c.bridge {
        return Err(LandError::TooLarge);
    }
    // The box around the cut: around every slot as land sees it, every piece and every
    // skin. The raster reaches three cells beyond it, whatever the stock.
    let (mut elo, mut ehi) = (
        Vec2::new(lo.x - reach, lo.y - reach),
        Vec2::new(hi.x + reach, hi.y + reach),
    );
    for p in c
        .skins
        .iter()
        .chain(c.pieces.iter().map(|p| &p.outline))
        .flatten()
    {
        if p.x.is_finite() && p.y.is_finite() {
            elo = Vec2::new(elo.x.min(p.x), elo.y.min(p.y));
            ehi = Vec2::new(ehi.x.max(p.x), ehi.y.max(p.y));
        }
    }
    let pad = 3.0 * cell;
    let min = Vec2::new(elo.x - pad, elo.y - pad);
    let count = |extent: f64| ((extent + 2.0 * pad) / cell).ceil().max(1.0) as usize;
    let (nx, ny) = (count(ehi.x - elo.x), count(ehi.y - elo.y));
    let mut land = Land {
        cell,
        framed: false,
        held: vec![Held::Free; c.pieces.len()],
    };
    let cells = nx.saturating_mul(ny);
    if cells > 2 * MAX_CELLS {
        return Err(LandError::TooLarge);
    }
    let g = Grid { min, cell, nx, ny };
    let mut work = MAX_WORK;
    // Cut as land sees it, cut as it is, and within a slot (the paths as if they had no
    // tabs).
    let mut gone = vec![false; cells];
    let mut cut = vec![false; cells];
    let mut slot = vec![false; cells];
    for (mask, edges, r) in [
        (&mut gone, c.cuts, reach),
        (&mut cut, c.cuts, c.radius),
        (&mut slot, c.slots, c.radius),
    ] {
        for (i, &(a, b)) in edges.iter().enumerate() {
            if i % CHECK_EDGES == 0 {
                cancel.check().map_err(|_| LandError::Cancelled)?;
            }
            draw(mask, g, a, b, r, &mut work).ok_or(LandError::TooLarge)?;
        }
    }
    // There is no material outside the stock box, and no land within half the least bridge
    // of its edge.
    let (lo0, hi0) = (
        Vec2::new(lo0.x + edge, lo0.y + edge),
        Vec2::new(hi0.x - edge, hi0.y - edge),
    );
    for iy in 0..ny {
        let y = min.y + (iy as f64 + 0.5) * cell;
        let row_in = y >= lo0.y && y <= hi0.y;
        for ix in 0..nx {
            let x = min.x + (ix as f64 + 0.5) * cell;
            if !(row_in && x >= lo0.x && x <= hi0.x) {
                let k = iy * nx + ix;
                if let Some(m) = gone.get_mut(k) {
                    *m = true;
                }
                if let Some(m) = cut.get_mut(k) {
                    *m = true;
                }
            }
        }
    }
    // The frame: the land outside the box around the cut. What is joined: from it through
    // land.
    let mut stack: Vec<usize> = Vec::new();
    let mut joined = vec![false; cells];
    for iy in 0..ny {
        let y = min.y + (iy as f64 + 0.5) * cell;
        let row_out = y < elo.y || y > ehi.y;
        for ix in 0..nx {
            let x = min.x + (ix as f64 + 0.5) * cell;
            let k = iy * nx + ix;
            if (row_out || x < elo.x || x > ehi.x)
                && gone.get(k) == Some(&false)
                && let Some(j) = joined.get_mut(k)
            {
                *j = true;
                stack.push(k);
            }
        }
    }
    land.framed = !stack.is_empty();
    if !land.framed {
        return Ok(land);
    }
    let mut steps = 0usize;
    while let Some(k) = stack.pop() {
        steps += 1;
        if steps.is_multiple_of(1 << 16) {
            cancel.check().map_err(|_| LandError::Cancelled)?;
        }
        let (ix, iy) = (k % nx, k / nx);
        let mut enter = |j: usize| {
            if gone.get(j) == Some(&false)
                && let Some(seen) = joined.get_mut(j)
                && !*seen
            {
                *seen = true;
                stack.push(j);
            }
        };
        if ix > 0 {
            enter(k - 1);
        }
        if ix + 1 < nx {
            enter(k + 1);
        }
        if iy > 0 {
            enter(k - nx);
        }
        if iy + 1 < ny {
            enter(k + nx);
        }
    }
    // Every piece, by its cells. The cells of the parts themselves are no bit of what a cut
    // would drop (a part in another part's hole is judged as a part).
    let mut solid = vec![false; cells];
    let mut inside = vec![false; cells];
    for piece in c.pieces.iter().filter(|p| p.part) {
        // The part's own cells: inside its outline and in none of its holes.
        let mut own: Vec<usize> = Vec::new();
        rows(g, &piece.outline, &mut work, &mut |from, to| {
            own.extend(from..=to);
            if let Some(run) = inside.get_mut(from..=to) {
                run.fill(true);
            }
        })
        .ok_or(LandError::TooLarge)?;
        for hole in &piece.holes {
            rows(g, hole, &mut work, &mut |from, to| {
                if let Some(run) = inside.get_mut(from..=to) {
                    run.fill(false);
                }
            })
            .ok_or(LandError::TooLarge)?;
        }
        for k in own {
            if let Some(i) = inside.get_mut(k)
                && *i
            {
                *i = false;
                if let Some(s) = solid.get_mut(k) {
                    *s = true;
                }
            }
        }
    }
    let mut seen = vec![false; cells];
    for (piece, held) in c.pieces.iter().zip(&mut land.held) {
        cancel.check().map_err(|_| LandError::Cancelled)?;
        let mut own: Vec<usize> = Vec::new();
        rows(g, &piece.outline, &mut work, &mut |from, to| {
            own.extend(from..=to);
            if let Some(run) = inside.get_mut(from..=to) {
                run.fill(true);
            }
        })
        .ok_or(LandError::TooLarge)?;
        if piece.part {
            // A part is one solid: joined where any of its land is.
            let on = own.iter().any(|&k| {
                solid.get(k) == Some(&true)
                    && gone.get(k) == Some(&false)
                    && joined.get(k) == Some(&true)
            });
            *held = if on { Held::Joined } else { Held::Free };
        } else {
            // What a cut would drop: the material inside the outline beyond the cut's own
            // width (within it is a tab's), bit by connected bit. A bit with land must have
            // all of it joined. A bit without land is too thin, unless it lies against the
            // material around the outline (what the tool leaves in a corner is not dropped).
            let bit = |k: usize| {
                inside.get(k) == Some(&true)
                    && solid.get(k) == Some(&false)
                    && slot.get(k) == Some(&false)
                    && cut.get(k) == Some(&false)
            };
            let (mut free, mut thin) = (false, false);
            for &start in &own {
                if !bit(start) || seen.get(start) != Some(&false) {
                    continue;
                }
                let (mut has_land, mut loose, mut attached) = (false, false, false);
                stack.push(start);
                if let Some(s) = seen.get_mut(start) {
                    *s = true;
                }
                while let Some(k) = stack.pop() {
                    if gone.get(k) == Some(&false) {
                        has_land = true;
                        loose |= joined.get(k) != Some(&true);
                    }
                    let (ix, iy) = (k % nx, k / nx);
                    let mut look = |j: usize| {
                        if bit(j) {
                            if let Some(s) = seen.get_mut(j)
                                && !*s
                            {
                                *s = true;
                                stack.push(j);
                            }
                        } else if (inside.get(j) == Some(&false) || solid.get(j) == Some(&true))
                            && cut.get(j) == Some(&false)
                        {
                            attached = true;
                        }
                    };
                    if ix > 0 {
                        look(k - 1);
                    }
                    if ix + 1 < nx {
                        look(k + 1);
                    }
                    if iy > 0 {
                        look(k - nx);
                    }
                    if iy + 1 < ny {
                        look(k + nx);
                    }
                }
                free |= has_land && loose;
                thin |= !has_land && !attached;
            }
            *held = if free {
                Held::Free
            } else if thin {
                Held::Thin
            } else {
                Held::Joined
            };
        }
        for &k in &own {
            if let Some(i) = inside.get_mut(k) {
                *i = false;
            }
            if let Some(s) = seen.get_mut(k) {
                *s = false;
            }
        }
    }
    Ok(land)
}

/// Calls `run` with the first and the last cell of every run of cells, row by row, whose
/// centres are inside the closed polygon `outline` (even-odd): between the outline's crossings
/// of the row's centre line. `None` when `work` is spent.
fn rows(
    g: Grid,
    outline: &[Vec2],
    work: &mut u64,
    run: &mut dyn FnMut(usize, usize),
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
    let row = |y: f64| ((y - g.min.y) / g.cell - 0.5).max(0.0);
    let first = row(y0).ceil() as usize;
    let last = (row(y1).floor() as usize).min(g.ny.saturating_sub(1));
    let mut xs: Vec<f64> = Vec::new();
    for iy in first..=last {
        *work = work.checked_sub(n as u64)?;
        let y = g.min.y + (iy as f64 + 0.5) * g.cell;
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
            let col = |x: f64| (x - g.min.x) / g.cell - 0.5;
            let x0 = col(lo).ceil().max(0.0) as usize;
            let x1 = col(hi).floor();
            if x1 < 0.0 {
                continue;
            }
            let x1 = (x1 as usize).min(g.nx.saturating_sub(1));
            if x0 > x1 {
                continue;
            }
            *work = work.checked_sub((x1 - x0 + 1) as u64)?;
            run(iy * g.nx + x0, iy * g.nx + x1);
        }
    }
    Some(())
}

/// Marks the cells whose centre is within `reach` of the segment `a b`: row by row, the cells
/// between the leftmost and the rightmost point of the capsule on the row's centre line (the
/// two end discs and the band between them). `None` when `work` is spent.
fn draw(mask: &mut [bool], g: Grid, a: Vec2, b: Vec2, reach: f64, work: &mut u64) -> Option<()> {
    let d = b - a;
    let len = d.length();
    // The band's corners, in order around it.
    let n = if len > 0.0 {
        d.perp() * (reach / len)
    } else {
        Vec2::ZERO
    };
    let quad = [a + n, b + n, b - n, a - n];
    let row = |y: f64| ((y - g.min.y) / g.cell - 0.5).max(0.0);
    let first = row(a.y.min(b.y) - reach).ceil() as usize;
    let last = (row(a.y.max(b.y) + reach).floor() as usize).min(g.ny.saturating_sub(1));
    for iy in first..=last {
        *work = work.checked_sub(1)?;
        let y = g.min.y + (iy as f64 + 0.5) * g.cell;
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
        let col = |x: f64| (x - g.min.x) / g.cell - 0.5;
        let x0 = col(lo).ceil().max(0.0) as usize;
        let x1 = col(hi).floor();
        if x1 < 0.0 {
            continue;
        }
        let x1 = (x1 as usize).min(g.nx.saturating_sub(1));
        if x0 > x1 {
            continue;
        }
        *work = work.checked_sub((x1 - x0 + 1) as u64)?;
        if let Some(cells) = mask.get_mut(iy * g.nx + x0..=iy * g.nx + x1) {
            cells.fill(true);
        }
    }
    Some(())
}
