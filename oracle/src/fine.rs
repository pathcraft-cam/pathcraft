//! The engraving region on 0.01 mm cells (docs/oracle.md §2 step 4, §3): the heightmap's blind
//! spot for a cone cutter of half angle `β` is `c / (√2 tan β)` deep (0.061 mm at β = 30° on
//! 0.05 mm cells), so where a V-bit, chamfer mill or engraver cuts, the final stock is
//! computed again on the finer lattice and compared with the part for gouges.
//!
//! * **Region.** The tiles (squares of [`TILE`] × [`TILE`] fine cells on one global lattice)
//!   that a cone cutter's feed move can reach: those whose centre lies within the cutter's
//!   radius plus half the tile's diagonal of the move in XY.
//! * **Stock.** Every feed move of the sequence, of every tool, is logged as the pieces the
//!   main heightmap swept (lines and arc chords, with their blame tags). After the run each
//!   tile in turn starts from the stock box and takes, in program order, every logged piece
//!   whose reach meets it, with the same exact per-cell sweep as the main grid
//!   ([`Heightmap::cut`]). A cell's height is a minimum over moves, so it is the final stock at
//!   that cell centre, and the earliest move that reached it is blamed. Memory is one tile and
//!   the log, never the region at once.
//! * **Judgement.** A fine cell that some move cut, below the part by more than `tol.gouge`
//!   (its top, or the floor of a hollow a necked cutter's flutes cut under it, #41), is
//!   a gouge unless the cut point and the point halfway up to the part both lie within
//!   `tol.gouge` of the part surface: the rule of the main grid (§2 step 4). Leftover and
//!   coverage stay on the main grid.
//! * **Bounds.** At most [`MAX_PIECES`] logged pieces and the cell cap of `tolerances.json`
//!   over the region's tiles; past either the region is judged on the main grid alone, and the
//!   report says so (`grid_coarsened`, a warning, as the main grid's coarsening).
//!
//! Source: the heightmap of Jerard, Drysdale et al. (see [`crate::heightmap`]), sampled on a
//! finer lattice where the tool needs it; tiling to bound memory is the usual out-of-core
//! raster practice (no particular paper).

use crate::exact::ExactPart;
use crate::fk::PoseSegment;
use crate::heightmap::Grid;
use crate::heightmap::Heightmap;
use crate::heightmap::part_surface_of;
use crate::input::StockShape;
use crate::profile::CutterShape;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Fine cells along a tile's side.
pub const TILE: usize = 256;
/// The most tiles in the box of one move that are tested against it (a bound on the loop;
/// the region's own bound is the cell cap).
const MAX_BOX_TILES: f64 = (1u64 << 22) as f64;
/// The most feed-move pieces logged for the fine region (about 64 bytes each).
pub const MAX_PIECES: usize = 1 << 22;

/// One logged piece of a feed move.
#[derive(Debug, Clone, Copy)]
struct Piece {
    shape: usize,
    tag: u32,
    a: Vec3,
    b: Vec3,
}

/// The log of a run's feed moves and the tiles of its engraving region.
#[derive(Debug, Clone)]
pub struct FineLog {
    cell: f64,
    cap: u64,
    shapes: Vec<CutterShape>,
    pieces: Vec<Piece>,
    region: BTreeSet<(i64, i64)>,
    /// Why the region cannot be judged on fine cells, once a bound is passed.
    overflow: Option<String>,
}

/// What the fine judgement found.
#[derive(Debug, Clone, Default)]
pub struct FineResult {
    pub cell: f64,
    /// Fine cells judged (the region's tiles times the cells of a tile).
    pub cells: u64,
    /// Per blame tag: the deepest gouge and where (cell centre, stock height).
    pub gouges: BTreeMap<u32, (f64, [f64; 3])>,
    /// Set when the region was not judged on fine cells, with the reason.
    pub skipped: Option<String>,
}

impl FineLog {
    /// A log for fine cells of `cell` mm, at most `cap` of them over the region.
    pub fn new(cell: f64, cap: u64) -> FineLog {
        let overflow = (!(cell.is_finite() && cell > 0.0))
            .then(|| format!("the fine cell size {cell} mm is not finite and above 0"));
        FineLog {
            cell,
            cap,
            shapes: Vec::new(),
            pieces: Vec::new(),
            region: BTreeSet::new(),
            overflow,
        }
    }

    /// The side of a tile (mm).
    fn side(&self) -> f64 {
        TILE as f64 * self.cell
    }

    /// Tiles whose squares a box `[x0, x1] × [y0, y1]` meets, if their number is bounded.
    fn tiles_of(&self, x0: f64, x1: f64, y0: f64, y1: f64) -> Option<(i64, i64, i64, i64)> {
        let s = self.side();
        let (a, b, c, d) = (
            (x0 / s).floor(),
            (x1 / s).floor(),
            (y0 / s).floor(),
            (y1 / s).floor(),
        );
        let n = (b - a + 1.0) * (d - c + 1.0);
        if !((1.0..=MAX_BOX_TILES).contains(&n) && a.abs() < 1e15 && c.abs() < 1e15) {
            return None;
        }
        Some((a as i64, b as i64, c as i64, d as i64))
    }

    /// Logs one piece the main heightmap swept; a cone cutter's piece adds its tiles to the
    /// region.
    pub fn record(&mut self, shape: &CutterShape, a: Vec3, b: Vec3, tag: u32) {
        if self.overflow.is_some() {
            return;
        }
        if self.pieces.len() >= MAX_PIECES {
            self.overflow = Some(format!(
                "the program has more than {MAX_PIECES} feed-move pieces"
            ));
            self.pieces = Vec::new();
            return;
        }
        let k = match self.shapes.iter().position(|s| s == shape) {
            Some(k) => k,
            None => {
                self.shapes.push(*shape);
                self.shapes.len() - 1
            }
        };
        self.pieces.push(Piece {
            shape: k,
            tag,
            a,
            b,
        });
        if shape.cone().is_none() {
            return;
        }
        let r = shape.radius();
        let Some((tx0, tx1, ty0, ty1)) = self.tiles_of(
            a.x.min(b.x) - r,
            a.x.max(b.x) + r,
            a.y.min(b.y) - r,
            a.y.max(b.y) + r,
        ) else {
            self.overflow = Some(format!(
                "a cone cutter's move spans more than {MAX_BOX_TILES} tiles of fine cells"
            ));
            return;
        };
        let s = self.side();
        let reach = r + s * std::f64::consts::FRAC_1_SQRT_2;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let (cx, cy) = ((tx as f64 + 0.5) * s, (ty as f64 + 0.5) * s);
                if xy_distance(cx, cy, a, b) <= reach {
                    self.region.insert((tx, ty));
                }
            }
        }
        let cells = (self.region.len() as u64).saturating_mul((TILE * TILE) as u64);
        if cells > self.cap {
            self.overflow = Some(format!(
                "the engraving region needs more than {} cells at {} mm",
                self.cap, self.cell
            ));
            self.region = BTreeSet::new();
        }
    }

    /// Whether any cone cutter cut (the region is not empty), or a bound was passed.
    pub fn active(&self) -> bool {
        !self.region.is_empty() || self.overflow.is_some()
    }

    /// The fine judgement after the run (module docs). `Err` only when cancelled.
    pub fn judge(
        &self,
        stock: &StockShape,
        exact: &ExactPart,
        gouge_tol: f64,
        cancel: &Cancel,
    ) -> Result<FineResult, Cancelled> {
        let mut out = FineResult {
            cell: self.cell,
            ..FineResult::default()
        };
        if let Some(why) = &self.overflow {
            out.skipped = Some(why.clone());
            return Ok(out);
        }
        let (Some(rx0), Some(rx1), Some(ry0), Some(ry1)) = (
            self.region.iter().map(|t| t.0).min(),
            self.region.iter().map(|t| t.0).max(),
            self.region.iter().map(|t| t.1).min(),
            self.region.iter().map(|t| t.1).max(),
        ) else {
            return Ok(out);
        };
        // The pieces that can reach each tile of the region, in program order.
        let mut buckets: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        for (n, p) in self.pieces.iter().enumerate() {
            if n % 4096 == 4095 {
                cancel.check()?;
            }
            let Some(shape) = self.shapes.get(p.shape) else {
                continue;
            };
            let r = shape.radius();
            let s = self.side();
            let clampf = |v: f64, lo: i64, hi: i64| (v / s).floor().clamp(lo as f64, hi as f64);
            let (x0, x1) = (
                clampf(p.a.x.min(p.b.x) - r, rx0, rx1),
                clampf(p.a.x.max(p.b.x) + r, rx0, rx1),
            );
            let (y0, y1) = (
                clampf(p.a.y.min(p.b.y) - r, ry0, ry1),
                clampf(p.a.y.max(p.b.y) + r, ry0, ry1),
            );
            if !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
                continue;
            }
            let reach = r + s * std::f64::consts::FRAC_1_SQRT_2;
            for ty in y0 as i64..=y1 as i64 {
                for tx in x0 as i64..=x1 as i64 {
                    if !self.region.contains(&(tx, ty)) {
                        continue;
                    }
                    let (cx, cy) = ((tx as f64 + 0.5) * s, (ty as f64 + 0.5) * s);
                    if xy_distance(cx, cy, p.a, p.b) <= reach {
                        buckets.entry((tx, ty)).or_default().push(n);
                    }
                }
            }
        }
        let z = UnitVec3::Z;
        for &(tx, ty) in &self.region {
            cancel.check()?;
            out.cells = out.cells.saturating_add((TILE * TILE) as u64);
            let grid = Grid {
                cell: self.cell,
                i0: tx.saturating_mul(TILE as i64),
                j0: ty.saturating_mul(TILE as i64),
                nx: TILE,
                ny: TILE,
            };
            let Ok(mut hm) = Heightmap::tile(stock, grid) else {
                continue;
            };
            for (k, &n) in buckets.get(&(tx, ty)).into_iter().flatten().enumerate() {
                if k % 1024 == 1023 {
                    cancel.check()?;
                }
                let (Some(p), Some(shape)) = (
                    self.pieces.get(n),
                    self.pieces.get(n).and_then(|p| self.shapes.get(p.shape)),
                ) else {
                    continue;
                };
                let seg = PoseSegment {
                    from: Pose::new(p.a, z),
                    to: Pose::new(p.b, z),
                };
                // The main grid swept the same piece, so it is +Z here too.
                let _ = hm.cut(shape, &seg, p.tag, 0.0);
            }
            let s = self.side();
            let (x0, y0) = (tx as f64 * s, ty as f64 * s);
            let mut tris = Vec::new();
            exact.bvh().for_each_overlapping(
                Vec3::new(x0 - self.cell, y0 - self.cell, f64::NEG_INFINITY),
                Vec3::new(x0 + s + self.cell, y0 + s + self.cell, f64::INFINITY),
                |t| tris.push(*t),
            );
            let (part_h, _) = part_surface_of(tris, &grid);
            for j in 0..grid.ny {
                for i in 0..grid.nx {
                    let Some((h32, tag)) = hm.cell(i, j) else {
                        continue;
                    };
                    let ph = part_h
                        .get(j * grid.nx + i)
                        .map_or(f64::NEG_INFINITY, |&v| v as f64);
                    // The column's top, and the floor of a hollow a necked cutter's flutes cut
                    // under it (#41): either below the part is a gouge.
                    for (h, tag) in std::iter::once((h32, tag)).chain(hm.hollow(i, j)) {
                        let h = h as f64;
                        if tag == 0 || !ph.is_finite() || h >= ph - gouge_tol {
                            continue;
                        }
                        let (x, y) = (grid.cx(i), grid.cy(j));
                        let d = |zz: f64| exact.bvh().distance(Vec3::new(x, y, zz));
                        if d(h).max(d((h + ph) / 2.0)) <= gouge_tol {
                            continue;
                        }
                        let e = out.gouges.entry(tag).or_insert((0.0, [0.0; 3]));
                        if ph - h > e.0 {
                            *e = (ph - h, [x, y, h]);
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

/// Distance in XY from `(x, y)` to the segment `a b`.
fn xy_distance(x: f64, y: f64, a: Vec3, b: Vec3) -> f64 {
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let ee = ex * ex + ey * ey;
    let t = if ee > 0.0 {
        (((x - a.x) * ex + (y - a.y) * ey) / ee).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (a.x + t * ex - x, a.y + t * ey - y);
    (dx * dx + dy * dy).sqrt()
}
