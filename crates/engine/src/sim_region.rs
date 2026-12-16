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
//! * Outside the region the stock is the heightmap's. [`RegionColumns::spans`] lists the
//!   region's cells row by row, so a front end leaves the heightmap out there and draws the
//!   mesh instead.
//! * The commands return the columns themselves ([`RegionColumns::to_flat`], intervals in
//!   f32), a few bytes per interval; a front end builds the mesh with [`RegionColumns::mesh`],
//!   the one builder the comparison test checks against the oracle. The mesh is about eight
//!   triangles per interval, far larger than its columns.
//! * A mesh above [`MAX_REGION_TRIANGLES`] is not built: it then comes without triangles and
//!   says why (`unsupported`), never cut short. Why 4 M: the view draws two vertices per
//!   triangle (four per quad) of 28 bytes each, so 4 M triangles are 224 MB of vertices, just
//!   within the 256 MiB a buffer may hold under wgpu's default limits, and the region of an
//!   M6 × 1 hole 10 mm deep (about 2.7 M triangles) fits.
//!
//! Source: the boundary of a union of axis-aligned boxes on a grid (each face kept where the
//! neighbouring cell is empty), as in voxel surface extraction; interval difference on sorted
//! intervals. The columns' meaning is the oracle's (docs/oracle.md §2 step 3, "The thread
//! region's stock").

use crate::Cancel;
use crate::CommandError;
use crate::code;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RegionStock;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::VerifyInput;
use std::collections::BTreeMap;

/// The most triangles of a region's mesh.
pub const MAX_REGION_TRIANGLES: usize = 4_000_000;
/// The most columns and intervals a region's data may give ([`RegionColumns::from_flat`]):
/// the oracle's own snapshot cap (`MAX_SNAPSHOT_CELLS`) bounds what it can hold.
pub const MAX_REGION_ENTRIES: usize = 64_000_000;

/// A thread region's stock as data: its cell and the material intervals of each column, by
/// cell index (module docs). The oracle's (`RegionStock`) in f64, or read back from a
/// command's result in f32.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionColumns {
    /// The region's cell, mm.
    pub cell: f64,
    /// The material intervals `(z_lo, z_hi)` of each column `(i, j)`, rising.
    pub columns: BTreeMap<(i64, i64), Vec<(f64, f64)>>,
    /// Why the oracle could not follow the region; its columns are then empty.
    pub unsupported: Option<String>,
}

impl RegionColumns {
    /// The oracle's region stock.
    pub fn of(r: &RegionStock) -> RegionColumns {
        RegionColumns {
            cell: r.cell(),
            columns: r.columns().map(|(k, iv)| (k, iv.to_vec())).collect(),
            unsupported: r.unsupported().map(str::to_owned),
        }
    }

    /// The columns in rows (`j` rising, then `i`): three `i32` per column (`i`, `j` and its
    /// number of intervals) and two `f32` per interval (`z_lo`, `z_hi`), as `sim.stock`
    /// returns them. A cell index beyond 32 bits is an error.
    pub fn to_flat(&self) -> Result<(Vec<i32>, Vec<f32>), String> {
        let mut keys: Vec<&(i64, i64)> = self.columns.keys().collect();
        keys.sort_unstable_by_key(|&&(i, j)| (j, i));
        let mut cols = Vec::with_capacity(keys.len().saturating_mul(3));
        let mut ivs = Vec::new();
        let n32 = |v: i64| i32::try_from(v).map_err(|_| format!("cell index {v} beyond 32 bits"));
        for k in keys {
            let iv = self.columns.get(k).map_or(&[][..], Vec::as_slice);
            cols.extend([
                n32(k.0)?,
                n32(k.1)?,
                n32(i64::try_from(iv.len()).unwrap_or(i64::MAX))?,
            ]);
            for &(lo, hi) in iv {
                ivs.extend([lo as f32, hi as f32]);
            }
        }
        Ok((cols, ivs))
    }

    /// The columns read back from [`RegionColumns::to_flat`]'s form. Counts that do not match,
    /// a negative count, a non-finite or falling interval, or more than [`MAX_REGION_ENTRIES`]
    /// entries is an error, never a partial region.
    pub fn from_flat(
        cell: f64,
        cols: &[i32],
        ivs: &[f32],
        unsupported: Option<String>,
    ) -> Result<RegionColumns, String> {
        // A region the oracle could not give has no columns and no cell, only its reason.
        if cols.is_empty() && ivs.is_empty() && unsupported.is_some() && cell == 0.0 {
            return Ok(RegionColumns {
                cell: 0.0,
                columns: BTreeMap::new(),
                unsupported,
            });
        }
        if !(cell.is_finite() && cell > 0.0) {
            return Err(format!("cell {cell} is not a positive size"));
        }
        if !cols.len().is_multiple_of(3) || !ivs.len().is_multiple_of(2) {
            return Err("the column or interval data is not whole".to_owned());
        }
        if cols.len() / 3 + ivs.len() / 2 > MAX_REGION_ENTRIES {
            return Err(format!(
                "more than {MAX_REGION_ENTRIES} columns and intervals"
            ));
        }
        let mut columns = BTreeMap::new();
        let mut at = 0usize;
        for &[i, j, n] in cols.as_chunks::<3>().0 {
            let n = usize::try_from(n).map_err(|_| format!("column ({i}, {j}): count {n}"))?;
            let end = at
                .checked_add(n.saturating_mul(2))
                .filter(|&e| e <= ivs.len())
                .ok_or_else(|| format!("column ({i}, {j}): more intervals than given"))?;
            let mut iv = Vec::with_capacity(n);
            for &[lo, hi] in ivs.get(at..end).unwrap_or(&[]).as_chunks::<2>().0 {
                let (lo, hi) = (f64::from(lo), f64::from(hi));
                if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
                    return Err(format!("column ({i}, {j}): interval {lo} to {hi}"));
                }
                // Rising and apart, as the mesh's interval difference reads them.
                if iv.last().is_some_and(|&(_, top): &(f64, f64)| lo < top) {
                    return Err(format!(
                        "column ({i}, {j}): interval {lo} to {hi} overlaps the one below"
                    ));
                }
                iv.push((lo, hi));
            }
            at = end;
            if columns.insert((i64::from(i), i64::from(j)), iv).is_some() {
                return Err(format!("column ({i}, {j}) is given twice"));
            }
        }
        if at != ivs.len() {
            return Err("more intervals than the columns count".to_owned());
        }
        Ok(RegionColumns {
            cell,
            columns,
            unsupported,
        })
    }

    /// The number of intervals of all columns.
    pub fn intervals(&self) -> usize {
        self.columns.values().map(Vec::len).sum()
    }

    /// The region's cells, row by row: `[j, i0, i1]` for cells `i0..i1` of row `j`.
    pub fn spans(&self) -> Vec<[i64; 3]> {
        let mut keys: Vec<(i64, i64)> = self.columns.keys().copied().collect();
        keys.sort_unstable_by_key(|&(i, j)| (j, i));
        let mut spans: Vec<[i64; 3]> = Vec::new();
        for (i, j) in keys {
            match spans.last_mut() {
                Some(s) if s[0] == j && s[2] == i => s[2] = i.saturating_add(1),
                _ => spans.push([j, i, i.saturating_add(1)]),
            }
        }
        spans
    }

    /// The region's stock as a mesh (module docs), with at most `max_triangles` triangles.
    /// Faces in one plane that follow each other along a row (or, for a face across X, along
    /// a column) with the same heights are one quad, still exact. Along a thread almost every
    /// interval end is a height of its own (the helix), so this saves little there: the M6 × 1
    /// block's region of about 375 000 intervals is about 2.7 M triangles.
    pub fn mesh(&self, max_triangles: usize) -> RegionMesh {
        let c = self.cell;
        let mut b = Builder {
            positions: Vec::new(),
            indices: Vec::new(),
            max_triangles,
            full: false,
        };
        let none: &[(f64, f64)] = &[];
        let column = |i: i64, j: i64| self.columns.get(&(i, j)).map_or(none, Vec::as_slice);
        // Faces by kind, the line they lie on (a row `j`, or a column `i` for the faces
        // across X) and their heights (bits of `z`, or of the side's `(a, z)`), with the cells
        // along that line that have one: runs of consecutive cells become one quad.
        let mut faces: BTreeMap<(Face, i64, u64, u64), Vec<i64>> = BTreeMap::new();
        fn add(
            faces: &mut BTreeMap<(Face, i64, u64, u64), Vec<i64>>,
            f: Face,
            line: i64,
            a: f64,
            z: f64,
            at: i64,
        ) {
            faces
                .entry((f, line, a.to_bits(), z.to_bits()))
                .or_default()
                .push(at);
        }
        // Every entry of `faces` is at least one quad, two triangles: past the cap the mesh is
        // not built, so the collection stops there, before it outgrows the mesh it would make.
        let mut over = false;
        for (&(i, j), ivs) in &self.columns {
            if faces.len().saturating_mul(2) > max_triangles {
                over = true;
                break;
            }
            for &(lo, hi) in ivs {
                add(&mut faces, Face::Top, j, hi, hi, i);
                add(&mut faces, Face::Bottom, j, lo, lo, i);
            }
            let side =
                |di: i64, dj: i64| exposed(ivs, column(i.saturating_add(di), j.saturating_add(dj)));
            for (a, z) in side(1, 0) {
                add(&mut faces, Face::PlusX, i, a, z, j);
            }
            for (a, z) in side(-1, 0) {
                add(&mut faces, Face::MinusX, i, a, z, j);
            }
            for (a, z) in side(0, 1) {
                add(&mut faces, Face::PlusY, j, a, z, i);
            }
            for (a, z) in side(0, -1) {
                add(&mut faces, Face::MinusY, j, a, z, i);
            }
        }
        b.full = over;
        for ((f, line, a, z), mut cells) in faces {
            if b.full {
                break;
            }
            let (a, z) = (f64::from_bits(a), f64::from_bits(z));
            cells.sort_unstable();
            let mut runs: Vec<(i64, i64)> = Vec::new();
            for k in cells {
                match runs.last_mut() {
                    Some(r) if r.1 == k => r.1 = k.saturating_add(1),
                    _ => runs.push((k, k.saturating_add(1))),
                }
            }
            for (k0, k1) in runs {
                // Along the run: x for faces in a row, y for faces across X.
                let (u0, u1) = (k0 as f64 * c, k1 as f64 * c);
                let (v0, v1) = (line as f64 * c, (line as f64 + 1.0) * c);
                match f {
                    Face::Top => b.quad([[u0, v0, z], [u1, v0, z], [u1, v1, z], [u0, v1, z]]),
                    Face::Bottom => b.quad([[u0, v0, a], [u0, v1, a], [u1, v1, a], [u1, v0, a]]),
                    Face::PlusY => b.quad([[u0, v1, a], [u0, v1, z], [u1, v1, z], [u1, v1, a]]),
                    Face::MinusY => b.quad([[u0, v0, a], [u1, v0, a], [u1, v0, z], [u0, v0, z]]),
                    Face::PlusX => b.quad([[v1, u0, a], [v1, u1, a], [v1, u1, z], [v1, u0, z]]),
                    Face::MinusX => b.quad([[v0, u0, a], [v0, u0, z], [v0, u1, z], [v0, u1, a]]),
                }
                if b.full {
                    break;
                }
            }
            if b.full {
                break;
            }
        }
        let unsupported = if let Some(why) = &self.unsupported {
            Some(why.clone())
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
            positions,
            indices,
            unsupported,
        }
    }
}

/// A region's stock as a mesh in the workpiece frame (module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct RegionMesh {
    /// The region's cell, mm.
    pub cell: f64,
    /// Three per vertex: x, y, z.
    pub positions: Vec<f32>,
    /// Three per triangle, counter-clockwise seen from outside the material.
    pub indices: Vec<u32>,
    /// Why there is no mesh: the oracle could not follow the region, or the mesh is too large.
    pub unsupported: Option<String>,
}

impl RegionMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Whether a run of `input` can have a thread region. The oracle logs one only for the tools
/// it judges as thread mills ([`is_mill`]: their thread-mill data reads and gives a mill's
/// shape, through its own public API) and returns one only once such a tool cut. It also needs
/// the tool's model and a stock model, which this does not ask, so the gate never misses a
/// region: where it says yes and there is none, the pass returns `None`. A run without such a
/// tool makes no region pass at all.
pub fn may_have_region(input: &VerifyInput) -> bool {
    input.tools.values().any(is_mill)
}

/// Whether the oracle judges `t` as a thread mill (`profile::thread_mill_data` that gives a
/// mill's shape, `MillData::shape`).
pub fn is_mill(t: &pathcraft_tool::Tool) -> bool {
    pathcraft_oracle::profile::thread_mill_data(t).is_some_and(|d| d.shape().is_ok())
}

/// The thread region's stock after the whole sequence `files` (the oracle's
/// `region_snapshots` at the end of the last file): `Ok(None)` where no run can have one
/// ([`may_have_region`]) or this one has none; the inner `Err` says why the oracle could not
/// give it (its snapshot budget, a cap), which leaves the stock without its region but does not
/// fail the caller. Only a cancel is an error.
pub fn final_region(
    files: &[ProgramFile],
    input: &VerifyInput,
    cancel: &Cancel,
) -> Result<Result<Option<RegionStock>, String>, CommandError> {
    let Some(last) = files.len().checked_sub(1) else {
        return Ok(Ok(None));
    };
    if !may_have_region(input) {
        return Ok(Ok(None));
    }
    let end = SnapshotAt {
        file: last,
        line: usize::MAX,
    };
    match pathcraft_oracle::region_snapshots(files, input, &[end], cancel) {
        Ok(mut r) => Ok(Ok(r.pop().flatten())),
        Err(e) if e.code == code::CANCELLED => Err(crate::cancelled()),
        Err(e) => Ok(Err(format!(
            "the oracle's thread-region stock: {} ({})",
            e.message, e.code
        ))),
    }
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

/// The six kinds of face of a column's box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Face {
    Top,
    Bottom,
    PlusX,
    MinusX,
    PlusY,
    MinusY,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A mesh past its cap is not built: no triangles, and the reason; the columns stay.
    #[test]
    fn a_mesh_past_its_cap_says_why_and_draws_nothing() {
        let r = RegionColumns {
            cell: 0.5,
            columns: BTreeMap::from([
                ((0, 0), vec![(-10.0, 0.0)]),
                ((1, 0), vec![(-10.0, -6.0), (-5.0, 0.0)]),
            ]),
            unsupported: None,
        };
        let whole = r.mesh(MAX_REGION_TRIANGLES);
        assert!(whole.unsupported.is_none());
        let n = whole.triangles();
        assert!(n > 2);
        let capped = r.mesh(n - 1);
        assert!(capped.positions.is_empty() && capped.indices.is_empty());
        let why = capped.unsupported.unwrap();
        assert!(why.contains(&format!("more than {}", n - 1)), "{why}");
        assert_eq!(r.mesh(n), whole);
        // The oracle's own reason comes through, without a mesh.
        let lost = RegionColumns {
            columns: BTreeMap::new(),
            unsupported: Some("the tile cap".to_owned()),
            ..r
        };
        assert_eq!(
            lost.mesh(MAX_REGION_TRIANGLES).unsupported.as_deref(),
            Some("the tile cap")
        );
    }

    /// Read-back data that does not make a region is refused whole: a column given twice,
    /// intervals out of order or overlapping. A region the oracle could not give reads back as
    /// no columns with its reason.
    #[test]
    fn flat_data_is_checked_whole() {
        let ok = RegionColumns::from_flat(0.5, &[0, 0, 2], &[-3.0, -2.0, -1.0, 0.0], None);
        assert_eq!(ok.unwrap().intervals(), 2);
        let twice = RegionColumns::from_flat(0.5, &[0, 0, 1, 0, 0, 1], &[0.0, 1.0, 0.0, 1.0], None);
        assert!(twice.unwrap_err().contains("twice"));
        let order = RegionColumns::from_flat(0.5, &[0, 0, 2], &[-1.0, 0.0, -3.0, -2.0], None);
        assert!(order.unwrap_err().contains("overlaps"));
        let overlap = RegionColumns::from_flat(0.5, &[0, 0, 2], &[-3.0, -1.0, -2.0, 0.0], None);
        assert!(overlap.unwrap_err().contains("overlaps"));
        let failed =
            RegionColumns::from_flat(0.0, &[], &[], Some("the budget".to_owned())).unwrap();
        assert!(failed.columns.is_empty());
        assert_eq!(
            failed.mesh(MAX_REGION_TRIANGLES).unsupported.as_deref(),
            Some("the budget")
        );
        assert!(RegionColumns::from_flat(0.0, &[], &[], None).is_err());
    }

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
