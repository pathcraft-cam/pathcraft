//! The in-process material as a heightfield: the top of the stock at the centre of each cell of
//! a grid over it.
//!
//! Source: the Z-map model of cutting simulation (B. K. Choi, R. B. Jerard, "Sculptured Surface
//! Machining", Kluwer 1998, the chapter on cutting simulation; R. O. Anderson, "Detecting and
//! eliminating collisions in NC machining", Computer-Aided Design 10(4), 1978): every cell holds
//! one height, and a cut lowers it to the lowest point the cutter's lower envelope reaches above
//! the cell's centre. For a piece of a move, the envelope at a point p is lowest where the tip
//! height plus the profile at the distance from p is least; taking the piece's point nearest p
//! in the plane (where the profile is least) gives a height the cutter does reach, at most the
//! piece's height range above the least one (the profile there is no larger, the tip at most
//! that much higher). Moves are split into pieces whose tip heights differ by at most the
//! tolerance, so every cell holds the true top or at most `tol` more, never less. Arcs stay
//! arcs. Cells are no larger than asked: the stock is divided into whole cells.
//!
//! **Bounds over a whole cell** ([`InProcess::heightfield_bounded`]). A cell's centre says
//! nothing about the rest of the cell: beside a wall the material between two centres stands
//! higher than at either. A bounded heightfield also holds, per cell, a height that no material
//! anywhere in the cell passes: the distance from a point to a segment is convex, so its largest
//! value over the cell's square is at one of the four corners (S. Boyd, L. Vandenberghe, "Convex
//! Optimization", 2004, §3.1); a piece of a move whose segment lies within the cutter's radius
//! of every corner cut every point of the cell down to its highest tip plus the profile at that
//! largest distance (the profile does not decrease). An arc is bounded by its chords: every
//! point of the chord of an arc of at most an eighth of a turn lies within the chord's sagitta
//! of the arc, so the distance to the arc is at most the distance to the chord plus it. A cell
//! that no single piece covers keeps the stock's top. This is the height a rapid must stay
//! above (architecture §3, rapid policy).

use super::InProcess;
use super::MAX_CELLS;
use super::MAX_PIECES;
use super::Path;
use super::cut_paths;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;

/// The most cell updates a heightfield's construction makes (bounded work, AGENTS.md rule 3).
const MAX_WORK: u64 = 400_000_000;
/// A cell counts as covered by a piece only with this much (mm) of the cutter's radius to spare,
/// and its bound takes the profile that much further out: a cutter that cuts a little less
/// than the strategy planned (chords for arcs, rounding) still leaves no material above it.
const COVER_SLACK: f64 = 0.01;

/// The material's top over a grid of cells (architecture §3, strategy input). Cell (i, j)
/// covers `origin + (i, j)·cell_size` to one cell further, and holds the top of the material
/// at its centre: the stock's top where nothing cut, never below the stock's bottom (`floor`,
/// where no material is left).
#[derive(Debug, Clone, PartialEq)]
pub struct Heightfield {
    op_pointer: String,
    origin: Vec2,
    cell: Vec2,
    nx: usize,
    ny: usize,
    floor: f64,
    tol: f64,
    tops: Vec<f64>,
    /// Per cell, a height no material anywhere in the cell passes (a bounded heightfield).
    bounds: Option<Vec<f64>>,
    /// The stock's top: a move whose tip stays at or above it cuts nothing.
    stock_top: f64,
    /// The cell updates spent so far, against [`MAX_WORK`] (the build and later [`Heightfield::cut`]s).
    work: u64,
}

/// A cell whose material stands above a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Above {
    pub i: usize,
    pub j: usize,
    /// The cell's centre.
    pub at: Vec2,
    /// The material's top there.
    pub top: f64,
    /// How far (mm) the top stands above the surface.
    pub excess: f64,
}

impl Heightfield {
    /// The corner of cell (0, 0): the stock's lowest x and y.
    pub fn origin(&self) -> Vec2 {
        self.origin
    }

    /// The size of a cell in x and y (mm), each at most the size asked for.
    pub fn cell_size(&self) -> Vec2 {
        self.cell
    }

    /// The number of cells in x and y.
    pub fn dims(&self) -> (usize, usize) {
        (self.nx, self.ny)
    }

    /// The stock's bottom: a cell at this height holds no material.
    pub fn floor(&self) -> f64 {
        self.floor
    }

    /// How far (mm) a cell's top may lie above the true top.
    pub fn tol(&self) -> f64 {
        self.tol
    }

    /// The centre of cell (i, j).
    pub fn centre(&self, i: usize, j: usize) -> Option<Vec2> {
        (i < self.nx && j < self.ny).then(|| {
            Vec2::new(
                self.origin.x + (i as f64 + 0.5) * self.cell.x,
                self.origin.y + (j as f64 + 0.5) * self.cell.y,
            )
        })
    }

    /// The top of the material in cell (i, j).
    pub fn top(&self, i: usize, j: usize) -> Option<f64> {
        if i >= self.nx {
            return None;
        }
        self.tops
            .get(j.checked_mul(self.nx)?.checked_add(i)?)
            .copied()
    }

    /// The top of the material in the cell that holds `p`; `None` outside the stock.
    pub fn height_at(&self, p: Vec2) -> Option<f64> {
        let fx = (p.x - self.origin.x) / self.cell.x;
        let fy = (p.y - self.origin.y) / self.cell.y;
        if !(fx >= 0.0 && fy >= 0.0 && fx <= self.nx as f64 && fy <= self.ny as f64) {
            return None;
        }
        // The far edges belong to the last cells.
        let i = (fx as usize).min(self.nx.saturating_sub(1));
        let j = (fy as usize).min(self.ny.saturating_sub(1));
        self.top(i, j)
    }

    /// The cells whose material stands more than `margin` (mm) above `surface` (a height at
    /// each cell centre), row by row from cell (0, 0). A surface height or margin that is not
    /// a finite number is an error.
    pub fn above(
        &self,
        surface: &dyn Fn(Vec2) -> f64,
        margin: f64,
    ) -> Result<Vec<Above>, StrategyError> {
        let bad =
            |what: String| StrategyError::new(code::INVALID_VALUE, self.op_pointer.clone(), what);
        if !margin.is_finite() {
            return Err(bad(format!(
                "the margin above the in-process material's surface must be a finite number, \
                 is {margin}"
            )));
        }
        let mut out = Vec::new();
        for j in 0..self.ny {
            for i in 0..self.nx {
                let (Some(at), Some(top)) = (self.centre(i, j), self.top(i, j)) else {
                    continue;
                };
                let s = surface(at);
                if !s.is_finite() {
                    return Err(bad(format!(
                        "the surface under the in-process material is {s} at {at}, not a finite \
                         number"
                    )));
                }
                let excess = top - s;
                if excess > margin {
                    out.push(Above {
                        i,
                        j,
                        at,
                        top,
                        excess,
                    });
                }
            }
        }
        Ok(out)
    }

    /// The cells whose material stands more than `margin` above height `z`.
    pub fn above_height(&self, z: f64, margin: f64) -> Result<Vec<Above>, StrategyError> {
        self.above(&|_| z, margin)
    }

    /// A height that no material anywhere in cell (i, j) passes; `None` outside the grid or
    /// for a heightfield built without bounds ([`InProcess::heightfield`]).
    pub fn bound(&self, i: usize, j: usize) -> Option<f64> {
        if i >= self.nx {
            return None;
        }
        self.bounds
            .as_ref()?
            .get(j.checked_mul(self.nx)?.checked_add(i)?)
            .copied()
    }

    /// A height that no material within the disc of radius `r` about `c` passes: the highest
    /// bound of the cells the disc meets, the stock's bottom where it meets none (no material
    /// lies outside the stock). `None` for a heightfield built without bounds, or a centre or
    /// radius that is not a finite number.
    pub fn bound_in_disc(&self, c: Vec2, r: f64) -> Option<f64> {
        let bounds = self.bounds.as_ref()?;
        if !(c.is_finite() && r.is_finite() && r >= 0.0) {
            return None;
        }
        // The cells whose squares meet the disc's bounding box, then the disc itself.
        let cells = |lo: f64, hi: f64, o: f64, d: f64, n: usize| -> Option<(usize, usize)> {
            let first = ((lo - o) / d).floor().max(0.0);
            let last = ((hi - o) / d).floor().min(n as f64 - 1.0);
            (first <= last).then_some((first as usize, last as usize))
        };
        let mut best = self.floor;
        let (Some((i0, i1)), Some((j0, j1))) = (
            cells(c.x - r, c.x + r, self.origin.x, self.cell.x, self.nx),
            cells(c.y - r, c.y + r, self.origin.y, self.cell.y, self.ny),
        ) else {
            return Some(best);
        };
        for j in j0..=j1 {
            for i in i0..=i1 {
                let lo = Vec2::new(
                    self.origin.x + i as f64 * self.cell.x,
                    self.origin.y + j as f64 * self.cell.y,
                );
                let hi = lo + self.cell;
                let near = Vec2::new(c.x.clamp(lo.x, hi.x), c.y.clamp(lo.y, hi.y));
                if (near - c).length() > r {
                    continue;
                }
                if let Some(&b) = bounds.get(j * self.nx + i) {
                    best = best.max(b);
                }
            }
        }
        Some(best)
    }

    /// A height that no material within the box from `lo` to `hi` (in the plane) passes: the
    /// highest bound of the cells the box meets, the stock's bottom where it meets none (no
    /// material lies outside the stock). `None` for a heightfield built without bounds, or a
    /// box whose corners are not finite or whose `lo` is not below `hi`. This is the height a
    /// rapid's dog-leg box must stay above (oracle.md §2 step 3, M2h.16).
    pub fn bound_in_box(&self, lo: Vec2, hi: Vec2) -> Option<f64> {
        let bounds = self.bounds.as_ref()?;
        if !(lo.is_finite() && hi.is_finite() && lo.x <= hi.x && lo.y <= hi.y) {
            return None;
        }
        let cells = |lo: f64, hi: f64, o: f64, d: f64, n: usize| -> Option<(usize, usize)> {
            let first = ((lo - o) / d).floor().max(0.0);
            let last = ((hi - o) / d).floor().min(n as f64 - 1.0);
            (first <= last).then_some((first as usize, last as usize))
        };
        let mut best = self.floor;
        let (Some((i0, i1)), Some((j0, j1))) = (
            cells(lo.x, hi.x, self.origin.x, self.cell.x, self.nx),
            cells(lo.y, hi.y, self.origin.y, self.cell.y, self.ny),
        ) else {
            return Some(best);
        };
        for j in j0..=j1 {
            let row = j.checked_mul(self.nx)?;
            for b in bounds.get(row + i0..=row + i1)? {
                best = best.max(*b);
            }
        }
        Some(best)
    }
}

/// The largest distance from the corners of the square `[lo, hi]` to the segment `ab`: the
/// largest distance from any point of the square (the distance to a segment is convex).
fn farthest(lo: Vec2, hi: Vec2, a: Vec2, b: Vec2) -> f64 {
    [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)]
        .into_iter()
        .map(|q| seg_dist(q, a, b))
        .fold(0.0, f64::max)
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

/// The chords of a piece in the plane with the sagitta of each (0 for a line): every point of a
/// chord lies within its sagitta of the piece. An arc is split into chords of at most an eighth
/// of a turn ([`CHORDS_PER_TURN`]).
fn chords(piece: &Path) -> Vec<(Vec2, Vec2, f64)> {
    match *piece {
        Path::Line { a, b } => vec![(a.xy(), b.xy(), 0.0)],
        Path::Arc { r, sweep, .. } => {
            let n = ((sweep.abs() / (2.0 * m::PI) * CHORDS_PER_TURN as f64).ceil() as usize)
                .clamp(1, CHORDS_PER_TURN);
            let sag = r * (1.0 - m::cos(sweep.abs() / n as f64 / 2.0));
            (0..n)
                .map(|k| {
                    let (p, q) = (
                        piece.at(k as f64 / n as f64),
                        piece.at((k + 1) as f64 / n as f64),
                    );
                    (p.xy(), q.xy(), sag)
                })
                .collect()
        }
    }
}

/// An arc's bounding chords per full turn.
const CHORDS_PER_TURN: usize = 8;

pub(super) fn build(
    ip: &InProcess,
    axis: UnitVec3,
    cell: f64,
    tol: f64,
    bounded: bool,
) -> Result<Heightfield, StrategyError> {
    ip.check_axis(axis)?;
    ip.check_tol("heightfield tolerance", tol)?;
    ip.check_stock()?;
    ip.check_cuts()?;
    if !(cell.is_finite() && cell > 0.0) {
        return Err(ip.err(
            code::INVALID_VALUE,
            "",
            format!("the heightfield's cell size must be a finite number above 0, is {cell}"),
        ));
    }
    let stock = ip.stock;
    let size = stock.max.xy() - stock.min.xy();
    let count = |len: f64| (len / cell).ceil().max(1.0);
    let (fx, fy) = (count(size.x), count(size.y));
    let too_many = || {
        ip.err(
            code::TOO_LARGE,
            "",
            format!(
                "a heightfield of {} by {} mm in cells of {cell} mm would pass {MAX_CELLS} \
                 cells; use larger cells",
                size.x, size.y
            ),
        )
    };
    if fx * fy > MAX_CELLS as f64 {
        return Err(too_many());
    }
    let (nx, ny) = (fx as usize, fy as usize);
    let n = nx
        .checked_mul(ny)
        .filter(|&n| n <= MAX_CELLS)
        .ok_or_else(too_many)?;
    let mut hf = Heightfield {
        op_pointer: ip.op_pointer.clone(),
        origin: stock.min.xy(),
        cell: Vec2::new(size.x / nx as f64, size.y / ny as f64),
        nx,
        ny,
        floor: stock.min.z,
        tol,
        tops: vec![stock.max.z; n],
        bounds: bounded.then(|| vec![stock.max.z; n]),
        stock_top: stock.max.z,
        work: 0,
    };
    // Round stock (D117): its top at each cell's centre, the floor where it is not above it;
    // the bounds keep the box's top, which no material passes.
    if let Some(r) = ip.round {
        for iy in 0..ny {
            for ix in 0..nx {
                let p = hf.origin
                    + Vec2::new((ix as f64 + 0.5) * hf.cell.x, (iy as f64 + 0.5) * hf.cell.y);
                if let Some(t) = hf.tops.get_mut(iy * nx + ix) {
                    *t = r.top_at(p).map_or(stock.min.z, |top| top.min(stock.max.z));
                }
            }
        }
    }
    // What the other index positions cut (D174): no cell stands above the carried material
    // over it.
    if let Some(slices) = ip.carried_slices()? {
        for iy in 0..ny {
            for ix in 0..nx {
                let lo = hf.origin + Vec2::new(ix as f64 * hf.cell.x, iy as f64 * hf.cell.y);
                let top = slices.top_in_box(lo, lo + hf.cell);
                if let Some(t) = hf.tops.get_mut(iy * nx + ix) {
                    *t = t.min(top);
                }
                if let Some(b) = hf.bounds.as_mut().and_then(|b| b.get_mut(iy * nx + ix)) {
                    *b = b.min(top);
                }
            }
        }
    }
    for cut in &ip.cuts {
        hf.apply(cut, None)?;
    }
    Ok(hf)
}

impl Heightfield {
    /// Lowers the heightfield by one more cut, made after the ones it was built from (M2h.16:
    /// an operation's own chains, as linking links them), with the same rule as the build: a
    /// cell's top never falls below the true top at its centre, and its bound (a bounded
    /// heightfield) never below the material anywhere in the cell. The cut's tool may not be an
    /// undercut cutter, and the cell updates of the build and every cut share [`MAX_WORK`]: past
    /// it the cut is `too_large` and the heightfield is left as it was before the cut.
    pub fn cut(&mut self, cut: &super::Cut) -> Result<(), StrategyError> {
        if cut.tool.cutter.is_undercut() {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{}/tool", cut.op_pointer),
                format!(
                    "the in-process material does not model a {} (cutter kind `{}`): its teeth \
                     are wider than its neck, so it does not cut everything above them",
                    cut.tool.cutter.kind_name(),
                    cut.tool.cutter.kind()
                ),
            ));
        }
        // An undo log of the cells the cut lowers, not a copy of the grid: a cut changes only
        // the cells under it.
        let work = self.work;
        let mut undo = Undo::new(self.tops.len());
        if let Err(e) = self.apply(cut, Some(&mut undo)) {
            for (k, bound, old) in undo.log.into_iter().rev() {
                let cell = if bound {
                    self.bounds.as_mut().and_then(|b| b.get_mut(k))
                } else {
                    self.tops.get_mut(k)
                };
                if let Some(c) = cell {
                    *c = old;
                }
            }
            self.work = work;
            return Err(e);
        }
        Ok(())
    }

    /// One cut, then the floor and the bounds' order (a bound is never below its cell's top).
    /// With `undo`, every cell the cut lowers is logged once, before its first change; an error
    /// comes before the floor and the order, which only raise.
    pub(super) fn apply(
        &mut self,
        cut: &super::Cut,
        mut undo: Option<&mut Undo>,
    ) -> Result<(), StrategyError> {
        let (nx, ny, tol, bounded) = (self.nx, self.ny, self.tol, self.bounds.is_some());
        let stock_top = self.stock_top;
        let (big_r, paths) = cut_paths(cut)?;
        let too_large = |what: String| {
            StrategyError::new(
                code::TOO_LARGE,
                cut.op_pointer.clone(),
                format!("the in-process heightfield: {what}"),
            )
        };
        for path in &paths {
            // A move whose tip stays at or above the stock's top cuts nothing.
            if path.zmin() >= stock_top {
                continue;
            }
            let rise = path.zmax() - path.zmin();
            let along = path.bbox().size();
            // A move along the axis cuts lowest at its lowest point; every other is split into
            // pieces whose heights differ by at most the tolerance.
            let k = if along.x.max(along.y) <= 1e-9 || rise <= tol {
                1.0
            } else {
                (rise / tol).ceil()
            };
            if k > MAX_PIECES as f64 {
                return Err(too_large(format!(
                    "a move falls {rise} mm, more than {MAX_PIECES} steps of the tolerance {tol} mm"
                )));
            }
            let k = k as usize;
            for s in 0..k {
                let piece = path.sub(s as f64 / k as f64, (s + 1) as f64 / k as f64);
                let b = piece.bbox();
                let (Some((i0, i1)), Some((j0, j1))) = (
                    span(
                        b.min.x - big_r,
                        b.max.x + big_r,
                        self.origin.x,
                        self.cell.x,
                        nx,
                    ),
                    span(
                        b.min.y - big_r,
                        b.max.y + big_r,
                        self.origin.y,
                        self.cell.y,
                        ny,
                    ),
                ) else {
                    continue;
                };
                let cells = ((i1 - i0 + 1) as u64).saturating_mul((j1 - j0 + 1) as u64);
                // The bounds cost a cell update per chord.
                let chords = if bounded { chords(&piece) } else { Vec::new() };
                let cells = cells.saturating_mul(1 + chords.len() as u64);
                self.work = self.work.saturating_add(cells);
                if self.work > MAX_WORK {
                    return Err(too_large(format!(
                        "the cuts need more than {MAX_WORK} cell updates; use larger cells or a \
                         larger tolerance"
                    )));
                }
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let Some(p) = self.centre(i, j) else { continue };
                        if let Some(bounds) = self.bounds.as_mut() {
                            let lo = Vec2::new(
                                self.origin.x + i as f64 * self.cell.x,
                                self.origin.y + j as f64 * self.cell.y,
                            );
                            let hi = lo + self.cell;
                            for &(a, b, sag) in &chords {
                                let far = farthest(lo, hi, a, b) + sag + COVER_SLACK;
                                if far > big_r {
                                    continue;
                                }
                                let Some(h) = cut.tool.profile(far) else {
                                    continue;
                                };
                                let z = piece.zmax() + h;
                                if let Some(top) = bounds.get_mut(j * nx + i)
                                    && z < *top
                                {
                                    if let Some(u) = undo.as_deref_mut() {
                                        u.note(j * nx + i, true, *top);
                                    }
                                    *top = z;
                                }
                            }
                        }
                        let (t, d) = piece.closest(p);
                        if d > big_r {
                            continue;
                        }
                        let Some(h) = cut.tool.profile(d) else {
                            continue;
                        };
                        let z = piece.at(t).z + h;
                        if let Some(top) = self.tops.get_mut(j * nx + i)
                            && z < *top
                        {
                            if let Some(u) = undo.as_deref_mut() {
                                u.note(j * nx + i, false, *top);
                            }
                            *top = z;
                        }
                    }
                }
            }
        }
        let floor = self.floor;
        for top in &mut self.tops {
            *top = top.max(floor);
        }
        if let Some(bounds) = self.bounds.as_mut() {
            // Never below the centre's top, which is itself never below the true top there.
            for (b, &t) in bounds.iter_mut().zip(&self.tops) {
                *b = b.max(t);
            }
        }
        Ok(())
    }
}

/// The cells a cut lowered, each with its value before the cut: at most one entry per top and
/// one per bound, so the log never outgrows twice the grid, however often the cut's moves pass
/// over a cell.
pub(super) struct Undo {
    /// (cell index, whether it is the bound, the value before the cut).
    pub(super) log: Vec<(usize, bool, f64)>,
    /// One bit per cell: its top is in the log.
    seen_top: Vec<u64>,
    /// One bit per cell: its bound is in the log.
    seen_bound: Vec<u64>,
}

impl Undo {
    pub(super) fn new(cells: usize) -> Self {
        let words = cells.div_ceil(64);
        Undo {
            log: Vec::new(),
            seen_top: vec![0; words],
            seen_bound: vec![0; words],
        }
    }

    /// Logs cell `k`'s top (or bound) at `old` unless it is logged already.
    fn note(&mut self, k: usize, bound: bool, old: f64) {
        let seen = if bound {
            &mut self.seen_bound
        } else {
            &mut self.seen_top
        };
        let Some(word) = seen.get_mut(k / 64) else {
            return;
        };
        let bit = 1u64 << (k % 64);
        if *word & bit == 0 {
            *word |= bit;
            self.log.push((k, bound, old));
        }
    }
}

/// The cells whose centres lie in [lo, hi] along one axis of a grid from `origin` with cells of
/// `d` and `n` cells; `None` when none do.
fn span(lo: f64, hi: f64, origin: f64, d: f64, n: usize) -> Option<(usize, usize)> {
    // Centre k at origin + (k + 0.5)·d.
    let first = ((lo - origin) / d - 0.5).ceil().max(0.0);
    let last = ((hi - origin) / d - 0.5).floor().min(n as f64 - 1.0);
    (first <= last).then_some((first as usize, last as usize))
}
