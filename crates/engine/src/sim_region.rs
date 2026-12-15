//! The thread region's tri-dexel stock drawn for simulation (M5.49, D92): the region's Z
//! columns, which the oracle judged a thread mill's moves on (M5.48), as a triangle mesh in the
//! workpiece frame, so a milled thread shows in Simulate where the heightmap cannot hold it.
//!
//! * The columns come from the oracle's public API only (`region_snapshots`,
//!   `StockPlayer::region`): the engine simulates nothing itself (architecture §9.1).
//! * Column `(i, j)` stands over its cell `[i·c, (i+1)·c] × [j·c, (j+1)·c]` (`c` the region's
//!   cell, the oracle's lattice), each of its material intervals `(z_lo, z_hi)` a box over the
//!   cell. The mesh is the boundary of the union of those boxes: every box's top and bottom,
//!   and on each of its four sides the parts of `[z_lo, z_hi]` the neighbouring column has no
//!   material at. So a vertical ray through a cell centre crosses the mesh exactly at the ends
//!   of that column's intervals: the mesh is the oracle's stock, not an approximation of it.
//! * Outside the region the stock is the heightmap's. `spans` lists the region's cells row by
//!   row, so a front end leaves the heightmap out there and draws the mesh instead.
//! * A mesh above [`MAX_REGION_TRIANGLES`] is not built: the region then comes without
//!   triangles and says why (`unsupported`), never cut short.
//!
//! Source: the boundary of a union of axis-aligned boxes on a grid (each face kept where the
//! neighbouring cell is empty), as in voxel surface extraction; interval difference on sorted
//! intervals. The columns' meaning is the oracle's (docs/oracle.md §2 step 3, "The thread
//! region's stock").

use pathcraft_oracle::RegionStock;
use pathcraft_oracle::VerifyInput;
use pathcraft_tool::Cutter;

/// The most triangles of a region's mesh.
pub const MAX_REGION_TRIANGLES: usize = 4_000_000;

/// A region's stock as a mesh in the workpiece frame (module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct RegionMesh {
    /// The region's cell, mm.
    pub cell: f64,
    /// The region's columns.
    pub columns: usize,
    /// Three per vertex: x, y, z.
    pub positions: Vec<f32>,
    /// Three per triangle, counter-clockwise seen from outside the material.
    pub indices: Vec<u32>,
    /// The region's cells, row by row: `[j, i0, i1]` for cells `i0..i1` of row `j`.
    pub spans: Vec<[i64; 3]>,
    /// Why there is no mesh: the oracle could not follow the region, or the mesh is too large.
    pub unsupported: Option<String>,
}

impl RegionMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Whether the oracle's input has a thread mill: only then can a run have a thread region.
pub fn has_thread_mill(input: &VerifyInput) -> bool {
    input
        .tools
        .values()
        .any(|t| matches!(t.cutter, Cutter::ThreadMill { .. }))
}

/// The parts of the intervals `a` not covered by any of `b` (both sorted and disjoint).
fn exposed(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for &(lo, hi) in a {
        let mut at = lo;
        for &(blo, bhi) in b {
            if bhi <= at || blo >= hi {
                continue;
            }
            if blo > at {
                out.push((at, blo));
            }
            at = at.max(bhi);
            if at >= hi {
                break;
            }
        }
        if at < hi {
            out.push((at, hi));
        }
    }
    out
}

struct Builder {
    positions: Vec<f32>,
    indices: Vec<u32>,
    max_triangles: usize,
    full: bool,
}

impl Builder {
    /// A quad of four corners counter-clockwise seen from outside: two triangles.
    fn quad(&mut self, c: [[f64; 3]; 4]) {
        if self.indices.len() / 3 + 2 > self.max_triangles {
            self.full = true;
            return;
        }
        let Ok(base) = u32::try_from(self.positions.len() / 3) else {
            self.full = true;
            return;
        };
        for p in c {
            self.positions
                .extend([p[0] as f32, p[1] as f32, p[2] as f32]);
        }
        self.indices.extend([
            base,
            base.saturating_add(1),
            base.saturating_add(2),
            base,
            base.saturating_add(2),
            base.saturating_add(3),
        ]);
    }
}

/// The region's stock as a mesh (module docs), with at most `max_triangles` triangles.
pub fn region_mesh(r: &RegionStock, max_triangles: usize) -> RegionMesh {
    let c = r.cell();
    let mut keys: Vec<(i64, i64)> = r.columns().map(|(k, _)| k).collect();
    keys.sort_unstable_by_key(|&(i, j)| (j, i));
    let mut spans: Vec<[i64; 3]> = Vec::new();
    for &(i, j) in &keys {
        match spans.last_mut() {
            Some(s) if s[0] == j && s[2] == i => s[2] = i.saturating_add(1),
            _ => spans.push([j, i, i.saturating_add(1)]),
        }
    }
    let mut b = Builder {
        positions: Vec::new(),
        indices: Vec::new(),
        max_triangles,
        full: false,
    };
    let none: &[(f64, f64)] = &[];
    for &(i, j) in &keys {
        let ivs = r.column(i, j).unwrap_or(none);
        let (x0, x1) = (i as f64 * c, (i as f64 + 1.0) * c);
        let (y0, y1) = (j as f64 * c, (j as f64 + 1.0) * c);
        for &(lo, hi) in ivs {
            b.quad([[x0, y0, hi], [x1, y0, hi], [x1, y1, hi], [x0, y1, hi]]);
            b.quad([[x0, y0, lo], [x0, y1, lo], [x1, y1, lo], [x1, y0, lo]]);
        }
        let side = |di: i64, dj: i64| {
            exposed(
                ivs,
                r.column(i.saturating_add(di), j.saturating_add(dj))
                    .unwrap_or(none),
            )
        };
        for (a, z) in side(1, 0) {
            b.quad([[x1, y0, a], [x1, y1, a], [x1, y1, z], [x1, y0, z]]);
        }
        for (a, z) in side(-1, 0) {
            b.quad([[x0, y0, a], [x0, y0, z], [x0, y1, z], [x0, y1, a]]);
        }
        for (a, z) in side(0, 1) {
            b.quad([[x0, y1, a], [x0, y1, z], [x1, y1, z], [x1, y1, a]]);
        }
        for (a, z) in side(0, -1) {
            b.quad([[x0, y0, a], [x1, y0, a], [x1, y0, z], [x0, y0, z]]);
        }
        if b.full {
            break;
        }
    }
    let unsupported = if let Some(why) = r.unsupported() {
        Some(why.to_owned())
    } else if b.full {
        Some(format!(
            "the thread region's stock needs more than {max_triangles} triangles to draw"
        ))
    } else {
        None
    };
    let (positions, indices) = if b.full {
        (Vec::new(), Vec::new())
    } else {
        (b.positions, b.indices)
    };
    RegionMesh {
        cell: c,
        columns: keys.len(),
        positions,
        indices,
        spans,
        unsupported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposed_parts_are_what_the_neighbour_lacks() {
        assert_eq!(exposed(&[(0.0, 10.0)], &[]), vec![(0.0, 10.0)]);
        assert_eq!(exposed(&[(0.0, 10.0)], &[(0.0, 10.0)]), vec![]);
        assert_eq!(
            exposed(&[(0.0, 10.0)], &[(2.0, 3.0), (5.0, 12.0)]),
            vec![(0.0, 2.0), (3.0, 5.0)]
        );
        assert_eq!(
            exposed(&[(0.0, 1.0), (4.0, 6.0)], &[(-1.0, 0.5), (5.0, 5.5)]),
            vec![(0.5, 1.0), (4.0, 5.0), (5.5, 6.0)]
        );
    }
}
