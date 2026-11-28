//! The tool above its flutes as drop-cutter sections: the shank from `flute_length` up and each
//! holder section from its `z0` up, each a flat end mill whose lowest point lies `offset` above
//! the tip, and a coarse grid of the part's highest point per cell that tells cheaply where a
//! section cannot touch the part.
//!
//! Source: the inverse-tool-offset formulation of the drop-cutter (B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998): with the tip at height
//! h the tool's lower envelope over the plane is `h + L(ρ)`, `L` the lowest point of the tool at
//! the distance ρ from its axis, so the cutter-location height is the largest `p.z − L(ρ)` over
//! the part points p. For a tool made of pieces stacked along its axis `L` is the smallest of
//! the pieces' envelopes, so the height is the largest of the pieces' own drop heights, each
//! less its offset above the tip. A holder frustum that widens upwards lies inside the stack of
//! flat discs, each from its slab's bottom up with the frustum's diameter at its slab's top (a
//! staircase outside the cone: the envelope it gives is never above the frustum's); one that
//! narrows upwards shows its bottom face to the part below, a flat disc of `d0`. The skip test
//! is the bound `drop ≤ max p.z` of a flat-bottomed piece, with the maximum taken per cell of a
//! uniform grid (a bounding-volume test, as in the BVH's pruning).

use pathcraft_geom::Vec2;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// The radius step (mm) of the staircase that bounds a widening holder frustum.
const HOLDER_STEP: f64 = 1.0;
/// The most discs per holder section; a wider frustum takes coarser steps (still outside it).
const MAX_SLABS: usize = 16;
/// The most holder sections a tool may have (AGENTS.md rule 3).
pub const MAX_HOLDER_SECTIONS: usize = 64;
/// Cells per side of the height grid.
const GRID_CELLS: usize = 128;
/// The most cell visits building the grid may make; beyond it the grid is one cell (the part's
/// highest point everywhere), which is slower to use but never wrong.
const MAX_GRID_WORK: usize = 50_000_000;

/// Which part of the tool a section is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Shank,
    Holder,
}

/// A piece of the tool above its flutes: `cutter`'s lowest point lies `offset` above the tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub cutter: Cutter,
    pub offset: f64,
    pub kind: Kind,
}

/// The pieces of `tool` above its flutes, from the tip upwards: the shank (a column of
/// `shank_d` from `flute_length` up) and the holder sections. `Err` with the problem when the
/// holder has more than [`MAX_HOLDER_SECTIONS`] sections.
pub fn pieces(tool: &Tool) -> Result<Vec<Piece>, String> {
    if tool.holder.len() > MAX_HOLDER_SECTIONS {
        return Err(format!(
            "the holder has {} sections; at most {MAX_HOLDER_SECTIONS} are supported",
            tool.holder.len()
        ));
    }
    let mut out = vec![Piece {
        cutter: Cutter::Flat { d: tool.shank_d },
        offset: tool.flute_length,
        kind: Kind::Shank,
    }];
    for h in &tool.holder {
        let (r0, r1) = (h.d0 / 2.0, h.d1 / 2.0);
        if r1 <= r0 {
            out.push(Piece {
                cutter: Cutter::Flat { d: h.d0 },
                offset: h.z0,
                kind: Kind::Holder,
            });
            continue;
        }
        let n = (((r1 - r0) / HOLDER_STEP).ceil() as usize).clamp(1, MAX_SLABS);
        for i in 0..n {
            let t0 = i as f64 / n as f64;
            let t1 = (i + 1) as f64 / n as f64;
            out.push(Piece {
                cutter: Cutter::Flat {
                    d: h.d0 + (h.d1 - h.d0) * t1,
                },
                offset: h.z0 + (h.z1 - h.z0) * t0,
                kind: Kind::Holder,
            });
        }
    }
    Ok(out)
}

/// The part's highest point per cell of a uniform grid over its plan, and of the coarser grids
/// above it (each cell the highest of the 2 × 2 cells below it), so that a query touches a
/// bounded number of cells whatever its radius.
#[derive(Debug, Clone, PartialEq)]
pub struct HeightGrid {
    min: Vec2,
    /// The finest cell's side (mm).
    cell: f64,
    /// From the finest: cells across, cells down, the heights row by row.
    levels: Vec<(usize, usize, Vec<f64>)>,
    /// The part's highest point.
    pub max: f64,
}

/// The cells per side a query may span on the level it uses.
const QUERY_CELLS: f64 = 8.0;

impl HeightGrid {
    /// The grid of `mesh` (every triangle raises the cells its plan box overlaps to its highest
    /// corner).
    pub fn new(mesh: &Mesh) -> HeightGrid {
        let b = mesh.bbox();
        let (min, size) = (b.min.xy(), b.max.xy() - b.min.xy());
        let span = size.x.max(size.y);
        let max = b.max.z;
        let one = HeightGrid {
            min,
            cell: f64::INFINITY,
            levels: vec![(1, 1, vec![max])],
            max,
        };
        if !(span.is_finite() && span > 0.0 && max.is_finite()) {
            return one;
        }
        let cell = span / GRID_CELLS as f64;
        let n = |s: f64| ((s / cell).ceil() as usize).clamp(1, GRID_CELLS);
        let (nx, ny) = (n(size.x), n(size.y));
        let mut top = vec![f64::NEG_INFINITY; nx * ny];
        let mut work = 0usize;
        for t in mesh.iter_triangles() {
            let lo = Vec2::new(
                t[0].x.min(t[1].x).min(t[2].x),
                t[0].y.min(t[1].y).min(t[2].y),
            );
            let hi = Vec2::new(
                t[0].x.max(t[1].x).max(t[2].x),
                t[0].y.max(t[1].y).max(t[2].y),
            );
            let z = t[0].z.max(t[1].z).max(t[2].z);
            let (i0, i1, j0, j1) = range(min, cell, nx, ny, lo, hi);
            work = work.saturating_add((i1 - i0 + 1) * (j1 - j0 + 1));
            if work > MAX_GRID_WORK {
                return one;
            }
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if let Some(c) = top.get_mut(j * nx + i) {
                        *c = c.max(z);
                    }
                }
            }
        }
        let mut levels = vec![(nx, ny, top)];
        while let Some((nx, ny, top)) = levels.last()
            && (*nx > 1 || *ny > 1)
        {
            let (cx, cy) = (nx.div_ceil(2), ny.div_ceil(2));
            let mut up = vec![f64::NEG_INFINITY; cx * cy];
            for j in 0..*ny {
                for i in 0..*nx {
                    if let (Some(&h), Some(c)) =
                        (top.get(j * nx + i), up.get_mut(j / 2 * cx + i / 2))
                    {
                        *c = c.max(h);
                    }
                }
            }
            levels.push((cx, cy, up));
        }
        HeightGrid {
            min,
            cell,
            levels,
            max,
        }
    }

    /// An upper bound of the part's height within `r` of `p`: the highest cell the square
    /// around the disc overlaps, on the finest level where it spans at most [`QUERY_CELLS`]
    /// cells per side; `None` when the square misses the part's plan box.
    pub fn max_within(&self, p: Vec2, r: f64) -> Option<f64> {
        let Some((nx, ny, _)) = self.levels.first() else {
            return Some(self.max);
        };
        if !self.cell.is_finite() {
            return Some(self.max);
        }
        let (lo, hi) = (p - Vec2::new(r, r), p + Vec2::new(r, r));
        let far = self.min + Vec2::new(*nx as f64, *ny as f64) * self.cell;
        if !(hi.x >= self.min.x && hi.y >= self.min.y && lo.x <= far.x && lo.y <= far.y) {
            return None;
        }
        let mut cell = self.cell;
        for (nx, ny, top) in &self.levels {
            if 2.0 * r > QUERY_CELLS * cell && (*nx > 1 || *ny > 1) {
                cell *= 2.0;
                continue;
            }
            let (i0, i1, j0, j1) = range(self.min, cell, *nx, *ny, lo, hi);
            let mut best = f64::NEG_INFINITY;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if let Some(&c) = top.get(j * nx + i) {
                        best = best.max(c);
                    }
                }
            }
            return Some(best);
        }
        Some(self.max)
    }
}

/// The cells (inclusive ranges) of a grid at `min` with cells of side `cell`, `nx` × `ny`, that
/// the box from `lo` to `hi` overlaps, clamped to the grid.
fn range(
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    lo: Vec2,
    hi: Vec2,
) -> (usize, usize, usize, usize) {
    let idx = |v: f64, o: f64, n: usize| {
        let k = ((v - o) / cell).floor();
        if k.is_nan() || k < 0.0 {
            0
        } else {
            (k as usize).min(n.saturating_sub(1))
        }
    };
    (
        idx(lo.x, min.x, nx),
        idx(hi.x, min.x, nx),
        idx(lo.y, min.y, ny),
        idx(hi.y, min.y, ny),
    )
}
