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

use super::InProcess;
use super::MAX_CELLS;
use super::MAX_PIECES;
use super::cut_paths;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;

/// The most cell updates a heightfield's construction makes (bounded work, AGENTS.md rule 3).
const MAX_WORK: u64 = 400_000_000;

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
}

pub(super) fn build(
    ip: &InProcess,
    axis: UnitVec3,
    cell: f64,
    tol: f64,
) -> Result<Heightfield, StrategyError> {
    ip.check_axis(axis)?;
    ip.check_tol("heightfield tolerance", tol)?;
    ip.check_stock()?;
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
    };
    let mut work: u64 = 0;
    for cut in &ip.cuts {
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
            if path.zmin() >= stock.max.z {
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
                    span(b.min.x - big_r, b.max.x + big_r, hf.origin.x, hf.cell.x, nx),
                    span(b.min.y - big_r, b.max.y + big_r, hf.origin.y, hf.cell.y, ny),
                ) else {
                    continue;
                };
                let cells = ((i1 - i0 + 1) as u64).saturating_mul((j1 - j0 + 1) as u64);
                work = work.saturating_add(cells);
                if work > MAX_WORK {
                    return Err(too_large(format!(
                        "the cuts need more than {MAX_WORK} cell updates; use larger cells or a \
                         larger tolerance"
                    )));
                }
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let Some(p) = hf.centre(i, j) else { continue };
                        let (t, d) = piece.closest(p);
                        if d > big_r {
                            continue;
                        }
                        let Some(h) = cut.tool.profile(d) else {
                            continue;
                        };
                        let z = piece.at(t).z + h;
                        if let Some(top) = hf.tops.get_mut(j * nx + i)
                            && z < *top
                        {
                            *top = z;
                        }
                    }
                }
            }
        }
    }
    for top in &mut hf.tops {
        *top = top.max(hf.floor);
    }
    Ok(hf)
}

/// The cells whose centres lie in [lo, hi] along one axis of a grid from `origin` with cells of
/// `d` and `n` cells; `None` when none do.
fn span(lo: f64, hi: f64, origin: f64, d: f64, n: usize) -> Option<(usize, usize)> {
    // Centre k at origin + (k + 0.5)·d.
    let first = ((lo - origin) / d - 0.5).ceil().max(0.0);
    let last = ((hi - origin) / d - 0.5).floor().min(n as f64 - 1.0);
    (first <= last).then_some((first as usize, last as usize))
}
