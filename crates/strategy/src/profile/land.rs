//! The material a profile with tabs leaves at the tab top, and which pieces of it are joined
//! to the frame: the stock the cut leaves around them.
//!
//! Source: no published algorithm beyond the flood fill, the scan-line polygon fill (e.g.
//! Foley et al., "Computer Graphics: Principles and Practice", 2nd ed., §19.5 seed fill and
//! §3.6 scan conversion of polygons) and union-find (Tarjan, "Efficiency of a good but not
//! linear set union algorithm", JACM 22, 1975). Below the tab top the tool cuts every stretch
//! between the tabs; what it reaches is everything within its radius of those stretches. The
//! material is the stock box less that. Whether a tab holds its part cannot be told from the
//! tab alone: it may face another tab, so that two parts hold only one another; another path
//! may cut the stock behind it; what it reaches may be loose scrap, a web between two parts
//! or a strip at the stock's edge.
//!
//! *Land* is material at least the least bridge wide: the test runs on the material less half
//! the least bridge at every edge (the cuts grown by that much, the stock box shrunk by it),
//! where anything narrower has vanished.
//!
//! The *frame* is the largest connected piece of land, by area, that holds none of a part (no
//! cell inside a piece's outline or inside the allowance left on a part) and reaches beyond
//! the slots (the paths as if they had no tabs: what a tab leaves in a slot is no stock).
//! Stock beyond the raster (which covers the cuts and a band around them) counts with the
//! land that reaches it. Other such pieces at least [`FRAME_SHARE`] of its size are frame as
//! well: a cut right across the stock leaves two pieces of it, and either holds. Smaller ones
//! are scrap: the web between two parts, a strip the cut has separated at the stock's edge,
//! what is left in a part's notch. A cut that leaves no such piece leaves no frame.
//!
//! A part is *joined* when land connects it to the frame. A piece a cut would drop (the inside
//! of an inside profile, of a hole, of a closed curve) is judged by what of it lies beyond the
//! cut's own width, bit by connected bit: all the land of a bit must be joined, and a bit
//! without land (narrower than the least bridge) is too thin to be held, unless it lies
//! against the material around the outline (what the tool leaves in a corner is not dropped).
//!
//! The raster's cells are a quarter of the least bridge, larger when the cut needs more than
//! [`MAX_CELLS`] of them, and never larger than the least bridge: beyond that the cut is too
//! large to judge. A cell is cut when its centre is within the grown radius of a cut stretch,
//! so material narrower than the bridge never connects; material wider by less than about two
//! cells may not either.

use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;

/// Most cells of the raster.
pub(super) const MAX_CELLS: usize = 8_000_000;
/// Most cell rows and cells written or read when the cuts and the pieces are drawn.
const MAX_WORK: u64 = 4_000_000_000;
/// A piece of stock at least this share of the largest is frame as well.
const FRAME_SHARE: f64 = 0.5;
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

/// The root of `k` in the union-find forest `parent`, halving the path to it.
fn root(parent: &mut [u32], mut k: u32) -> u32 {
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(k as usize) else {
            break;
        };
        if p == k {
            break;
        }
        let up = parent.get(p as usize).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(k as usize) {
            *slot = up;
        }
        k = up;
    }
    k
}

fn union(parent: &mut [u32], a: u32, b: u32) {
    let (ra, rb) = (root(parent, a), root(parent, b));
    if ra != rb
        && let Some(slot) = parent.get_mut(ra.max(rb) as usize)
    {
        *slot = ra.min(rb);
    }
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
    let cell = (0.25 * c.bridge).max((w * h / (MAX_CELLS as f64 * 0.9)).sqrt());
    if cell > c.bridge {
        return Err(LandError::TooLarge);
    }
    // The raster reaches three cells beyond the grown slots, and no further than the land
    // of the stock box.
    let pad = reach + 3.0 * cell;
    let (lo0, hi0) = (
        Vec2::new(lo0.x + edge, lo0.y + edge),
        Vec2::new(hi0.x - edge, hi0.y - edge),
    );
    let min = Vec2::new((lo.x - pad).max(lo0.x), (lo.y - pad).max(lo0.y));
    let max = Vec2::new((hi.x + pad).min(hi0.x), (hi.y + pad).min(hi0.y));
    let count = |extent: f64| (extent / cell).floor().max(0.0) as usize;
    let (nx, ny) = (count(max.x - min.x), count(max.y - min.y));
    let mut land = Land {
        cell,
        framed: false,
        held: vec![Held::Free; c.pieces.len()],
    };
    let cells = nx.saturating_mul(ny);
    if cells > 2 * MAX_CELLS || u32::try_from(cells.saturating_add(8)).is_err() {
        return Err(LandError::TooLarge);
    }
    if nx == 0 || ny == 0 {
        return Ok(land); // the cut lies outside the stock: nothing is held
    }
    let g = Grid { min, cell, nx, ny };
    let mut work = MAX_WORK;
    // Cut as land sees it, cut as it is, within a slot (the paths as if they had no tabs) as
    // it is and as land sees it, and within a part or its skin.
    let mut gone = vec![false; cells];
    let mut cut = vec![false; cells];
    let mut slot = vec![false; cells];
    let mut wide = vec![false; cells];
    let mut skin = vec![false; cells];
    for (mask, edges, r) in [
        (&mut gone, c.cuts, reach),
        (&mut cut, c.cuts, c.radius),
        (&mut slot, c.slots, c.radius),
        (&mut wide, c.slots, reach),
    ] {
        for (i, &(a, b)) in edges.iter().enumerate() {
            if i % CHECK_EDGES == 0 {
                cancel.check().map_err(|_| LandError::Cancelled)?;
            }
            draw(mask, g, a, b, r, &mut work).ok_or(LandError::TooLarge)?;
        }
    }
    for outline in c.skins.iter().chain(c.pieces.iter().map(|p| &p.outline)) {
        cancel.check().map_err(|_| LandError::Cancelled)?;
        rows(g, outline, &mut work, &mut |from, to| {
            if let Some(run) = skin.get_mut(from..=to) {
                run.fill(true);
            }
        })
        .ok_or(LandError::TooLarge)?;
    }
    // The connected pieces of land that hold none of a part: a label per cell (0: none).
    let scrap = |k: usize| gone.get(k) == Some(&false) && skin.get(k) == Some(&false);
    let mut label = vec![0u32; cells];
    let mut sizes: Vec<f64> = vec![0.0]; // per label, in cells
    // Per label: whether it reaches beyond the slots (what a tab leaves in a slot does not).
    let mut clear: Vec<bool> = vec![false];
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..cells {
        if start % (1 << 16) == 0 {
            cancel.check().map_err(|_| LandError::Cancelled)?;
        }
        if !scrap(start) || label.get(start) != Some(&0) {
            continue;
        }
        let id = u32::try_from(sizes.len()).map_err(|_| LandError::TooLarge)?;
        let mut size = 0.0;
        let mut beyond_slot = false;
        stack.push(start);
        if let Some(l) = label.get_mut(start) {
            *l = id;
        }
        while let Some(k) = stack.pop() {
            size += 1.0;
            beyond_slot |= wide.get(k) == Some(&false);
            let (ix, iy) = (k % nx, k / nx);
            let mut enter = |j: usize| {
                if scrap(j)
                    && let Some(l) = label.get_mut(j)
                    && *l == 0
                {
                    *l = id;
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
        sizes.push(size);
        clear.push(beyond_slot);
    }
    // The stock beyond the raster, as four more pieces (left, top, right, bottom) of the
    // sides where the raster ends before the stock does; neighbours meet at their corner.
    let n = sizes.len();
    let (right, top) = (min.x + nx as f64 * cell, min.y + ny as f64 * cell);
    // How far the stock's land goes on beyond each side, and the area there.
    let depth = [min.x - lo0.x, hi0.y - top, hi0.x - right, min.y - lo0.y];
    let across = [hi0.y - lo0.y, right - min.x, hi0.y - lo0.y, right - min.x];
    let beyond: Vec<f64> = depth.iter().zip(&across).map(|(d, a)| d * a).collect();
    // Less than a cell beyond is the raster's own remainder at the stock's edge.
    let open = |s: usize| depth.get(s).is_some_and(|d| *d > cell);
    let mut areas: Vec<f64> = sizes.iter().map(|s| s * cell * cell).collect();
    areas.extend(beyond.iter().map(|a| a.max(0.0)));
    let mut parent: Vec<u32> = (0..(n + 4) as u32).collect();
    let side = |s: usize| (n + s) as u32;
    for s in 0..4 {
        if open(s) && open((s + 1) % 4) {
            union(&mut parent, side(s), side((s + 1) % 4));
        }
    }
    let touch = |parent: &mut Vec<u32>, k: usize, s: usize| {
        if open(s)
            && let Some(&l) = label.get(k)
            && l != 0
        {
            union(parent, l, side(s));
        }
    };
    for ix in 0..nx {
        touch(&mut parent, ix, 3);
        touch(&mut parent, (ny - 1) * nx + ix, 1);
    }
    for iy in 0..ny {
        touch(&mut parent, iy * nx, 0);
        touch(&mut parent, iy * nx + nx - 1, 2);
    }
    // The frame: the largest of them that reaches beyond the slots, and with it every other
    // that does and is at least half as large (stock in two pieces holds from either).
    let mut total = vec![0.0; n + 4];
    let mut real = vec![false; n + 4];
    for k in 1..n + 4 {
        let r = root(&mut parent, k as u32) as usize;
        let own = areas.get(k).copied().unwrap_or(0.0);
        let beyond_slot = if k < n {
            clear.get(k).copied().unwrap_or(false)
        } else {
            open(k - n)
        };
        if let Some(t) = total.get_mut(r) {
            *t += own;
        }
        if beyond_slot && let Some(f) = real.get_mut(r) {
            *f = true;
        }
    }
    let largest = total
        .iter()
        .zip(&real)
        .filter(|(_, r)| **r)
        .map(|(a, _)| *a)
        .fold(0.0, f64::max);
    land.framed = largest > 0.0;
    if !land.framed {
        return Ok(land);
    }
    let frame = |r: usize| {
        real.get(r) == Some(&true) && total.get(r).is_some_and(|a| *a >= FRAME_SHARE * largest)
    };
    // What is joined: from the frame through land.
    let mut joined = vec![false; cells];
    for k in 0..cells {
        let l = label.get(k).copied().unwrap_or(0);
        if l != 0
            && frame(root(&mut parent, l) as usize)
            && let Some(j) = joined.get_mut(k)
        {
            *j = true;
            stack.push(k);
        }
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
    for piece in c.pieces.iter().filter(|p| p.part) {
        rows(g, &piece.outline, &mut work, &mut |from, to| {
            if let Some(run) = solid.get_mut(from..=to) {
                run.fill(true);
            }
        })
        .ok_or(LandError::TooLarge)?;
    }
    let mut inside = vec![false; cells];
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
            let on = own
                .iter()
                .any(|&k| gone.get(k) == Some(&false) && joined.get(k) == Some(&true));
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
