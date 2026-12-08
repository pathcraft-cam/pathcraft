//! The thread region (docs/oracle.md §2c items 2, 5 and 6, D89): where a thread mill's pieces
//! reach, the stock is kept as Z-dexel columns on `cell_thread_mm` cells, replayed from a log
//! of the run's feed moves, and judged against the part (the analytic thread where it decides,
//! the mesh elsewhere).
//!
//! * **The log.** Every feed move of every tool is logged in program order:
//!   - a convex tool's moves as the pieces (lines, arc chords) the main heightmap swept;
//!   - a thread mill's moves as exact lines and helices (the arc of a G17 move at its mean
//!     radius, with the radius drift as a radial growth of its pieces).
//!
//!   A thread mill's moves add the tiles they can reach, within the larger of its crest and
//!   shank radius, to the region.
//! * **The replay, per tile.** A heightmap tile takes the convex pieces in order, exactly as
//!   the main grid did. Before each thread-mill move:
//!   - the columns it reaches are capped at the tile's height there: a convex cut removes
//!     everything above its lowest point, and stock above would only touch its shank, which
//!     the main grid reports;
//!   - its neck and shank, which do not cut, are checked against the column as it stands. Stock
//!     meeting them by more than `height_noise_mm` is `shank_contact` (§2c item 6, D89);
//!   - its teeth cut their intervals. Removal with the spindle off is `spindle_off_cut`.
//!
//!   Removal is a union, so the final stock does not depend on the order. Only these checks
//!   ask how the column stood before the move.
//! * **The judgement, per column.** The part's material along the column comes from
//!   [`crate::dexel::thread_material`] inside a thread's ring and Z range, and from
//!   [`crate::solid::Bvh::column_material`] elsewhere.
//!   - **Gouge.** A removed stretch inside the part reaches deeper than `tol.gouge` when its
//!     largest distance to the part surface does: the smaller of the mesh distance and an
//!     upper bound of the distance to each thread's wall (`gouge_distance`), so material past
//!     the root measures from the root. The search is a certified bisection, since the distance is
//!     1-Lipschitz along the column. The gouge is blamed on the move that removed it.
//!   - **Leftover.** Stock outside the part, beyond the allowance, by more than `tol.leftover`,
//!     measured as the axial distance times `cos λ` (never overstated) or the mesh distance.
//!   - **Coverage** counts the region's columns as the main grid counts its cells. The main
//!     grid does not judge its cells inside the region.
//! * **Bounds.** A column of more than `dexel_intervals_max` intervals, more than the cell cap
//!   of region columns, or more than [`MAX_ENTRIES`] logged moves is reported as `unsupported`,
//!   never judged more coarsely.
//!
//! Source: the dexel stock model (T. Van Hook, "Real-time shaded NC milling display", SIGGRAPH
//! 1986); the exact per-column sweeps of [`crate::thread`]; a certified maximum of a
//! 1-Lipschitz function by bisection with the bound `max(f(u), f(v)) + (v − u)/2` (Piyavskii,
//! "An algorithm for finding the absolute extremum of a function", USSR Comput. Math. 12(4),
//! 1972).

use crate::StockShape;
use crate::dexel::Column;
use crate::dexel::thread_material;
use crate::fk::PoseSegment;
use crate::heightmap::Grid;
use crate::heightmap::Heightmap;
use crate::profile::CutterShape;
use crate::ray_sweep::TipPath;
use crate::ray_sweep::x_ray_intervals_in;
use crate::solid::Bvh;
use crate::thread::Helix;
use crate::thread::MillShape;
use crate::thread::Piece;
use crate::thread::ThreadSpec;
use crate::thread::helix_intervals;
use crate::thread::line_intervals;
use crate::tridexel::line_chord;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::f64::consts::TAU;

/// The side of a region tile in cells.
const TILE: usize = 64;

/// Most logged moves; past it the region is `unsupported`.
pub const MAX_ENTRIES: usize = 4_000_000;

/// Most distance evaluations one judgement may spend; past it the region is `unsupported`, so
/// a faulty program ends with findings in bounded time.
pub const MAX_EVALS: u64 = 5_000_000;

/// Accuracy of the certified distance maxima along a column (mm).
const DIST_EPS: f64 = 1e-4;

/// A thread mill move's path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MillPath {
    Line([f64; 3], [f64; 3]),
    /// The helix at the mean radius and the radius drift (the pieces grow by half of it).
    Helix(Helix, f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Entry {
    Convex {
        shape: CutterShape,
        a: [f64; 3],
        b: [f64; 3],
        tag: u32,
    },
    Mill {
        tool: u32,
        path: MillPath,
        tag: u32,
        spindle_on: bool,
        /// The move's steepest descent (degrees from the plane normal to the axis; negative when
        /// it does not descend) and the tool's `max_ramp_angle`.
        descent: f64,
        max_ramp: f64,
    },
}

/// The log of the run and the region's tiles.
#[derive(Debug, Clone)]
pub struct RegionLog {
    cell: f64,
    cap: u64,
    max_intervals: u32,
    mills: BTreeMap<u32, MillShape>,
    entries: Vec<Entry>,
    region: BTreeSet<(i64, i64)>,
    overflow: Option<String>,
    drift: f64,
}

/// What the region's judgement found, keyed by blame tag where a move is to blame.
#[derive(Debug, Clone, Default)]
pub struct RegionResult {
    pub cell: f64,
    pub columns: u64,
    pub good_columns: u64,
    pub gouges: BTreeMap<u32, (f64, [f64; 3])>,
    /// `shank_contact` by tag: (`neck` or `shank`, overlap, point).
    pub contacts: BTreeMap<u32, (&'static str, f64, [f64; 3])>,
    /// Neck and shank inside the part, by tag (§2c item 6): (depth, point), as the teeth's
    /// `gouges` but from the stock the neck or shank meets, which they do not remove.
    pub neck_gouges: BTreeMap<u32, (f64, [f64; 3])>,
    pub shank_gouges: BTreeMap<u32, (f64, [f64; 3])>,
    /// `spindle_off_cut` by tag: (overlap, point).
    pub spindle_off: BTreeMap<u32, (f64, [f64; 3])>,
    /// `ramp_angle` by tag: (descent, the tool's limit, point).
    pub ramps: BTreeMap<u32, (f64, f64, [f64; 3])>,
    /// The worst leftover (distance beyond the allowance) and where.
    pub leftover: Option<(f64, [f64; 3])>,
    pub leftover_area_mm2: f64,
    pub removed_mm3: f64,
    /// The largest radial growth used for a spiral's drift (mm).
    pub sweep_error_mm: f64,
    /// Set when the region could not be judged, with the reason.
    pub unsupported: Option<String>,
}

impl RegionLog {
    pub fn new(cell: f64, cap: u64, max_intervals: u32, mills: BTreeMap<u32, MillShape>) -> Self {
        let overflow = (!(cell.is_finite() && cell > 0.0))
            .then(|| format!("the thread-region cell size {cell} mm is not finite and above 0"));
        RegionLog {
            cell,
            cap,
            max_intervals,
            mills,
            entries: Vec::new(),
            region: BTreeSet::new(),
            overflow,
            drift: 0.0,
        }
    }

    fn side(&self) -> f64 {
        TILE as f64 * self.cell
    }

    fn push(&mut self, e: Entry) -> bool {
        if self.overflow.is_some() {
            return false;
        }
        if self.entries.len() >= MAX_ENTRIES {
            self.overflow = Some(format!(
                "the program has more than {MAX_ENTRIES} feed moves"
            ));
            self.entries = Vec::new();
            return false;
        }
        self.entries.push(e);
        true
    }

    /// Logs a convex tool's piece (as the main heightmap swept it).
    pub fn record_convex(&mut self, shape: &CutterShape, a: Vec3, b: Vec3, tag: u32) {
        self.push(Entry::Convex {
            shape: *shape,
            a: [a.x, a.y, a.z],
            b: [b.x, b.y, b.z],
            tag,
        });
    }

    /// Logs a thread mill's move and adds the tiles it can reach to the region.
    pub fn record_mill(
        &mut self,
        tool: u32,
        path: MillPath,
        tag: u32,
        spindle_on: bool,
        max_ramp: f64,
    ) {
        let Some(shape) = self.mills.get(&tool) else {
            return;
        };
        let reach = shape.crest_radius.max(shape.shank_radius);
        let descent = match path {
            MillPath::Helix(h, _) if h.k < 0.0 && h.e > 0.0 => {
                m::atan2(-h.k, h.e) * (180.0 / std::f64::consts::PI)
            }
            MillPath::Helix(h, _) if h.k < 0.0 => 90.0,
            MillPath::Helix(..) => f64::NEG_INFINITY,
            MillPath::Line(a, b) if b[2] < a[2] => {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let horiz = (dx * dx + dy * dy).sqrt();
                m::atan2(a[2] - b[2], horiz) * (180.0 / std::f64::consts::PI)
            }
            MillPath::Line(..) => f64::NEG_INFINITY,
        };
        if !self.push(Entry::Mill {
            tool,
            path,
            tag,
            spindle_on,
            descent,
            max_ramp,
        }) {
            return;
        }
        let (x0, x1, y0, y1) = match path {
            MillPath::Line(a, b) => (
                a[0].min(b[0]),
                a[0].max(b[0]),
                a[1].min(b[1]),
                a[1].max(b[1]),
            ),
            MillPath::Helix(h, drift) => {
                self.drift = self.drift.max(0.5 * drift);
                let r = h.e + 0.5 * drift;
                (h.cx - r, h.cx + r, h.cy - r, h.cy + r)
            }
        };
        let s = self.side();
        let pad = reach;
        let (tx0, tx1, ty0, ty1) = (
            ((x0 - pad) / s).floor(),
            ((x1 + pad) / s).floor(),
            ((y0 - pad) / s).floor(),
            ((y1 + pad) / s).floor(),
        );
        let n = (tx1 - tx0 + 1.0) * (ty1 - ty0 + 1.0);
        if !(n.is_finite() && (1.0..=1e6).contains(&n) && tx0.abs() < 1e12 && ty0.abs() < 1e12) {
            self.overflow = Some("a thread mill's move spans too many tiles".to_string());
            return;
        }
        for ty in ty0 as i64..=ty1 as i64 {
            for tx in tx0 as i64..=tx1 as i64 {
                self.region.insert((tx, ty));
            }
        }
        let cells = (self.region.len() as u64).saturating_mul((TILE * TILE) as u64);
        if cells > self.cap {
            self.overflow = Some(format!(
                "the thread region needs more than {} cells at {} mm",
                self.cap, self.cell
            ));
            self.region = BTreeSet::new();
        }
    }

    /// Whether a thread mill cut (or a bound was passed).
    pub fn active(&self) -> bool {
        !self.region.is_empty() || self.overflow.is_some()
    }

    /// Whether the column at `(x, y)` lies in the region: within reach of a thread mill's
    /// move (its crest or shank, whichever is wider, grown by a spiral's drift). The region
    /// judges exactly these columns, and the main grid leaves its cells there.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        if self.overflow.is_some() {
            return false;
        }
        self.entries.iter().any(|e| match e {
            Entry::Mill { tool, path, .. } => self.mills.get(tool).is_some_and(|sh| {
                let grow = match path {
                    MillPath::Helix(_, d) => 0.5 * d,
                    MillPath::Line(..) => 0.0,
                };
                column_near(path, sh.crest_radius.max(sh.shank_radius) + grow, x, y)
            }),
            Entry::Convex { .. } => false,
        })
    }

    /// The replay and judgement (module docs).
    #[allow(clippy::too_many_arguments)]
    pub fn judge(
        &self,
        stock: &StockShape,
        bvh: &Bvh,
        threads: &[ThreadSpec],
        gouge_tol: f64,
        leftover_tol: f64,
        allowance: f64,
        noise: f64,
        cancel: &pathcraft_geom::Cancel,
    ) -> Result<RegionResult, pathcraft_geom::Cancelled> {
        let mut out = RegionResult {
            cell: self.cell,
            sweep_error_mm: self.drift,
            ..RegionResult::default()
        };
        if let Some(why) = &self.overflow {
            out.unsupported = Some(why.clone());
            return Ok(out);
        }
        let stock_bottom = stock_bottom(stock);
        let stock_top = stock_top(stock);
        let budget = Cell::new(MAX_EVALS);
        let z = UnitVec3::Z;
        let s = self.side();
        let c = self.cell;
        for &(tx, ty) in &self.region {
            cancel.check()?;
            if budget.get() == 0 {
                out.unsupported = Some(format!(
                    "the thread region's distance searches passed their budget of {MAX_EVALS} evaluations"
                ));
                return Ok(out);
            }
            let grid = Grid {
                cell: c,
                i0: tx.saturating_mul(TILE as i64),
                j0: ty.saturating_mul(TILE as i64),
                nx: TILE,
                ny: TILE,
            };
            let Ok(mut hm) = Heightmap::tile(stock, grid) else {
                continue;
            };
            let (x0, y0) = (tx as f64 * s, ty as f64 * s);
            // The columns, from the stock: its bottom up to the tile's top.
            let mut cols: Vec<Option<Column>> = (0..TILE * TILE)
                .map(|k| {
                    let (i, j) = (k % TILE, k / TILE);
                    if !self.contains(grid.cx(i), grid.cy(j)) {
                        return None;
                    }
                    hm.cell(i, j)
                        .map(|(h, _)| Column::full(stock_bottom, f64::from(h)))
                })
                .collect();
            // Per column, the part's material along it, computed once when first needed.
            let mut parts: Vec<Option<Vec<(f64, f64)>>> = vec![None; TILE * TILE];
            for (n, e) in self.entries.iter().enumerate() {
                if n % 4096 == 4095 {
                    cancel.check()?;
                }
                match *e {
                    Entry::Convex { shape, a, b, tag } => {
                        let r = shape.radius();
                        if !box_near(a, b, r, x0, y0, s) {
                            continue;
                        }
                        let seg = PoseSegment {
                            from: Pose::new(Vec3::new(a[0], a[1], a[2]), z),
                            to: Pose::new(Vec3::new(b[0], b[1], b[2]), z),
                        };
                        let _ = hm.cut(&shape, &seg, tag, 0.0);
                    }
                    Entry::Mill {
                        tool,
                        path,
                        tag,
                        spindle_on,
                        descent,
                        max_ramp,
                    } => {
                        let Some(shape) = self.mills.get(&tool) else {
                            continue;
                        };
                        let reach = shape.crest_radius.max(shape.shank_radius);
                        if !path_near(&path, reach, x0, y0, s) {
                            continue;
                        }
                        let grow = match path {
                            MillPath::Helix(_, d) => 0.5 * d,
                            MillPath::Line(..) => 0.0,
                        };
                        let teeth: Vec<Piece> =
                            shape.teeth.iter().map(|p| p.grown_radial(grow)).collect();
                        let neck = shape.neck.grown_radial(grow);
                        let shank = Piece {
                            bot: vec![
                                (0.0, shape.neck_top),
                                (shape.shank_radius + grow, shape.neck_top),
                            ],
                            top: vec![(0.0, 1e6), (shape.shank_radius + grow, 1e6)],
                            crest: None,
                        };
                        for j in 0..TILE {
                            for i in 0..TILE {
                                let k = j * TILE + i;
                                let Some(Some(col)) = cols.get_mut(k) else {
                                    continue;
                                };
                                let (x, y) = (grid.cx(i), grid.cy(j));
                                if !column_near(&path, reach + grow, x, y) {
                                    continue;
                                }
                                let part = cached_part(
                                    &mut parts,
                                    k,
                                    threads,
                                    bvh,
                                    x,
                                    y,
                                    stock_bottom,
                                    stock_top,
                                );
                                if let Some((h, htag)) = hm.cell(i, j) {
                                    out.removed_mm3 += c
                                        * c
                                        * cap_checked(
                                            col,
                                            f64::from(h),
                                            htag,
                                            x,
                                            y,
                                            &part,
                                            threads,
                                            bvh,
                                            gouge_tol,
                                            &mut out.gouges,
                                            &budget,
                                        );
                                }
                                // Neck and shank, against the column as it stands: contact
                                // with stock, and the part's material inside them.
                                for (name, piece) in [("neck", &neck), ("shank", &shank)] {
                                    for (lo, hi) in sweep(piece, &path, x, y) {
                                        let met = intersect(&col.iv, lo, hi);
                                        gouge_check(
                                            &met,
                                            x,
                                            y,
                                            &part,
                                            threads,
                                            bvh,
                                            gouge_tol,
                                            tag,
                                            if name == "neck" {
                                                &mut out.neck_gouges
                                            } else {
                                                &mut out.shank_gouges
                                            },
                                            &budget,
                                        );
                                        let ov = col.overlap(lo, hi);
                                        if ov > noise {
                                            let e = out.contacts.entry(tag).or_insert((
                                                name,
                                                0.0,
                                                [x, y, lo],
                                            ));
                                            if ov > e.1 {
                                                *e = (name, ov, [x, y, lo]);
                                            }
                                        }
                                    }
                                }
                                for tooth in &teeth {
                                    for (lo, hi) in sweep(tooth, &path, x, y) {
                                        let ov = col.overlap(lo, hi);
                                        // Every removal counts toward the volume and is
                                        // judged for a gouge; the ramp and spindle findings
                                        // wait for more than the height noise (a split
                                        // groove leaves the next helix a sliver).
                                        out.removed_mm3 += total_overlap(col, lo, hi) * c * c;
                                        if ov > noise {
                                            if descent > 0.0 && descent > max_ramp {
                                                out.ramps.entry(tag).or_insert((
                                                    descent,
                                                    max_ramp,
                                                    [x, y, lo],
                                                ));
                                            }
                                            if !spindle_on {
                                                let e = out
                                                    .spindle_off
                                                    .entry(tag)
                                                    .or_insert((0.0, [x, y, lo]));
                                                e.0 = e.0.max(ov);
                                            }
                                        }
                                        // A gouge this move made: removed part material.
                                        let removed = intersect(&col.iv, lo, hi);
                                        col.cut(lo, hi);
                                        gouge_check(
                                            &removed,
                                            x,
                                            y,
                                            &part,
                                            threads,
                                            bvh,
                                            gouge_tol,
                                            tag,
                                            &mut out.gouges,
                                            &budget,
                                        );
                                    }
                                }
                                if col.len() > self.max_intervals as usize {
                                    out.unsupported = Some(format!(
                                        "a thread-region column needs more than {} intervals",
                                        self.max_intervals
                                    ));
                                    return Ok(out);
                                }
                            }
                        }
                    }
                }
            }
            // The final columns: cap at the tile's height, then judge.
            for j in 0..TILE {
                for i in 0..TILE {
                    let k = j * TILE + i;
                    let Some(Some(col)) = cols.get_mut(k) else {
                        continue;
                    };
                    let (x, y) = (grid.cx(i), grid.cy(j));
                    let part =
                        cached_part(&mut parts, k, threads, bvh, x, y, stock_bottom, stock_top);
                    if let Some((h, htag)) = hm.cell(i, j) {
                        out.removed_mm3 += c
                            * c
                            * cap_checked(
                                col,
                                f64::from(h),
                                htag,
                                x,
                                y,
                                &part,
                                threads,
                                bvh,
                                gouge_tol,
                                &mut out.gouges,
                                &budget,
                            );
                    }
                    out.columns += 1;
                    let zt = col.iv.last().map_or(stock_bottom, |v| v.1);
                    let outside = difference(&col.iv, &part);
                    let mut worst: f64 = 0.0;
                    let mut at = [x, y, zt];
                    // The column is judged against the leftover limit; its worst value only
                    // matters past the worst found so far, or past this column's own.
                    let floor = out
                        .leftover
                        .map_or(0.0, |(w, _)| w + allowance)
                        .max(allowance + leftover_tol);
                    for &(lo, hi) in &outside {
                        let thr = floor.max(worst);
                        let (d, zz) = max_distance(lo, hi, thr, 1.0, &budget, &|zz| {
                            leftover_distance(threads, bvh, [x, y, zz])
                        });
                        if d > worst {
                            worst = d;
                            at = [x, y, zz];
                        }
                    }
                    let excess = worst - allowance;
                    if excess > leftover_tol {
                        out.leftover_area_mm2 += c * c;
                        if out.leftover.is_none_or(|(w, _)| excess > w) {
                            out.leftover = Some((excess, at));
                        }
                    } else {
                        out.good_columns += 1;
                    }
                }
            }
        }
        // The region's X and Y rays (oracle.md §2c item 2).
        if let (Some(&(tx0, _)), Some(&(tx1, _))) = (
            self.region.iter().min_by_key(|t| t.0),
            self.region.iter().max_by_key(|t| t.0),
        ) && let (Some(ty0), Some(ty1)) = (
            self.region.iter().map(|t| t.1).min(),
            self.region.iter().map(|t| t.1).max(),
        ) {
            let s = self.side();
            let span =
                |a: i64, b: i64| usize::try_from(b - a + 1).unwrap_or(0).saturating_mul(TILE);
            if let Err(m) = self.horizontal(
                (
                    tx0 as f64 * s,
                    ty0 as f64 * s,
                    span(tx0, tx1),
                    span(ty0, ty1),
                ),
                stock,
                bvh,
                threads,
                (gouge_tol, noise),
                &mut out,
                &budget,
                cancel,
            ) {
                out.unsupported = Some(m);
                return Ok(out);
            }
        }
        if budget.get() == 0 {
            out.unsupported = Some(format!(
                "the thread region's distance searches passed their budget of {MAX_EVALS} evaluations"
            ));
        }
        Ok(out)
    }
    /// The X and Y rays of tile `(tx, ty)`: every move in order on the rays its box reaches
    /// (convex tools by their exact chord, a thread mill's teeth by [`x_ray_intervals_in`]), with
    /// the ramp and spindle checks of the Z rays and the gouge check where the Z columns are
    /// blind (the mesh's material outside the rings, bands on the minor and major cylinders).
    /// Leftover, the volume, the neck and the shank are the Z rays'.
    #[allow(clippy::too_many_arguments)]
    fn horizontal(
        &self,
        (x0, y0, nxc, nyc): (f64, f64, usize, usize),
        stock: &StockShape,
        bvh: &Bvh,
        threads: &[ThreadSpec],
        (gouge_tol, noise): (f64, f64),
        out: &mut RegionResult,
        budget: &Cell<u64>,
        cancel: &pathcraft_geom::Cancel,
    ) -> Result<(), String> {
        let StockShape::Box { min, max } = *stock else {
            return Ok(());
        };
        let c = self.cell;
        let k_lo = ((min.z / c - 0.5).ceil() as i64).max(i64::MIN / 4);
        let k_hi = (max.z / c - 0.5).floor() as i64;
        if k_hi < k_lo || k_hi - k_lo > 1_000_000 {
            return Ok(());
        }
        let nz = (k_hi - k_lo + 1) as usize;
        if (nxc + nyc).saturating_mul(nz) > self.cap as usize {
            return Err(format!(
                "the thread region needs more than {} horizontal rays",
                self.cap
            ));
        }
        let zk = |k: usize| ((k_lo + k as i64) as f64 + 0.5) * c;
        // Rays by (axis, lane, k): X rays in lanes along Y, Y rays in lanes along X, lane j at
        // across = origin + (j + ½)·c, spanning the region's extent along.
        let lanes = |axis: usize| if axis == 0 { nyc } else { nxc };
        let idx = |axis: usize, j: usize, k: usize| {
            if axis == 0 {
                j * nz + k
            } else {
                (nyc + j) * nz + k
            }
        };
        let n = (nxc + nyc) * nz;
        let mut rays: Vec<Vec<(f64, f64)>> = vec![Vec::new(); n];
        let mut parts: Vec<Option<Vec<(f64, f64)>>> = vec![None; n];
        let extent = [nxc as f64 * c, nyc as f64 * c];
        for axis in 0..2 {
            let across_base = if axis == 0 { y0 } else { x0 };
            let (lo, hi) = if axis == 0 {
                (x0.max(min.x), (x0 + extent[0]).min(max.x))
            } else {
                (y0.max(min.y), (y0 + extent[1]).min(max.y))
            };
            let (amin, amax) = if axis == 0 {
                (min.y, max.y)
            } else {
                (min.x, max.x)
            };
            if hi <= lo {
                continue;
            }
            for j in 0..lanes(axis) {
                let a = across_base + (j as f64 + 0.5) * c;
                if !(amin..=amax).contains(&a) {
                    continue;
                }
                for k in 0..nz {
                    if k % 64 == 0 {
                        cancel.check().map_err(|_| "cancelled".to_string())?;
                    }
                    let z = zk(k);
                    let ri = idx(axis, j, k);
                    // Only where the X and Y rays see what the Z columns cannot (oracle.md
                    // §2c item 5): the mesh's material outside the rings, and bands two cells
                    // wide on the minor and major cylinders, the flats the columns run along.
                    let mut may = ray_part(&mut parts, ri, bvh, axis, a, z, min, max);
                    for (u, v) in ring_spans(threads, axis, a, z, None) {
                        cut_ray(&mut may, u, v);
                    }
                    may.extend(ring_spans(threads, axis, a, z, Some(2.0 * c)));
                    let may = merge(may);
                    if let Some(r) = rays.get_mut(ri) {
                        *r = may
                            .iter()
                            .flat_map(|&(u, v)| intersect(&[(lo, hi)], u, v))
                            .collect();
                    }
                }
            }
        }
        let point = |axis: usize, across: f64, z: f64, t: f64| {
            if axis == 0 {
                [t, across, z]
            } else {
                [across, t, z]
            }
        };
        let lip = |axis: usize, across: f64| {
            threads.iter().fold(1.0f64, |l, th| {
                let d = (across
                    - if axis == 0 {
                        th.axis_point[1]
                    } else {
                        th.axis_point[0]
                    })
                .abs()
                .max(1e-3);
                let q = th.pitch / (TAU * d);
                l.max((1.0 + q * q).sqrt())
            })
        };
        for (n, e) in self.entries.iter().enumerate() {
            if n % 256 == 255 {
                cancel.check().map_err(|_| "cancelled".to_string())?;
            }
            // The entry's box: XY reach and lowest tip height (cutters reach up without end).
            let (bx0, bx1, by0, by1, bz0, bz1) = match *e {
                Entry::Convex { shape, a, b, .. } => {
                    let r = shape.radius();
                    (
                        a[0].min(b[0]) - r,
                        a[0].max(b[0]) + r,
                        a[1].min(b[1]) - r,
                        a[1].max(b[1]) + r,
                        a[2].min(b[2]),
                        f64::INFINITY,
                    )
                }
                Entry::Mill { tool, path, .. } => {
                    let Some(sh) = self.mills.get(&tool) else {
                        continue;
                    };
                    let (lo, hi, zlo, zhi) = path_box(&path);
                    let r = sh.crest_radius + path_drift(&path);
                    (
                        lo[0] - r,
                        hi[0] + r,
                        lo[1] - r,
                        hi[1] + r,
                        zlo,
                        zhi + sh.teeth_top,
                    )
                }
            };
            if bx1 < x0 || bx0 > x0 + extent[0] || by1 < y0 || by0 > y0 + extent[1] {
                continue;
            }
            for axis in 0..2 {
                let (alo, ahi) = if axis == 0 { (by0, by1) } else { (bx0, bx1) };
                let across_base = if axis == 0 { y0 } else { x0 };
                for j in 0..lanes(axis) {
                    let a = across_base + (j as f64 + 0.5) * c;
                    if a < alo || a > ahi {
                        continue;
                    }
                    for k in 0..nz {
                        let z = zk(k);
                        if z < bz0 || z > bz1 {
                            continue;
                        }
                        let ri = idx(axis, j, k);
                        let Some(ray) = rays.get(ri) else { continue };
                        if ray.is_empty() {
                            continue;
                        }
                        match *e {
                            Entry::Convex {
                                shape,
                                a: pa,
                                b: pb,
                                ..
                            } => {
                                let (va, vb) = if axis == 0 {
                                    (
                                        Vec3::new(pa[0], pa[1], pa[2]),
                                        Vec3::new(pb[0], pb[1], pb[2]),
                                    )
                                } else {
                                    (
                                        Vec3::new(pa[1], pa[0], pa[2]),
                                        Vec3::new(pb[1], pb[0], pb[2]),
                                    )
                                };
                                if let Some((lo, hi)) = line_chord(&shape, va, vb, a, z)
                                    && let Some(r) = rays.get_mut(ri)
                                {
                                    cut_ray(r, lo, hi);
                                }
                            }
                            Entry::Mill {
                                tool,
                                path,
                                tag,
                                spindle_on,
                                descent,
                                max_ramp,
                            } => {
                                let Some(sh) = self.mills.get(&tool) else {
                                    continue;
                                };
                                let grow = path_drift(&path);
                                let tp = match path {
                                    MillPath::Helix(h, _) => TipPath::Helix(h),
                                    MillPath::Line(p, q) => TipPath::Line(p, q),
                                };
                                let tp = if axis == 0 { tp } else { tp.swapped() };
                                for tooth in &sh.teeth {
                                    let tooth = tooth.grown_radial(grow);
                                    let Some(ray) = rays.get(ri) else { break };
                                    let swept = x_ray_intervals_in(&tooth, &tp, a, z, ray)?;
                                    for (lo, hi) in swept {
                                        let Some(ray) = rays.get_mut(ri) else { break };
                                        let removed = intersect(ray, lo, hi);
                                        if removed.is_empty() {
                                            continue;
                                        }
                                        cut_ray(ray, lo, hi);
                                        let ov =
                                            removed.iter().map(|v| v.1 - v.0).fold(0.0, f64::max);
                                        let at =
                                            point(axis, a, z, removed.first().map_or(lo, |r| r.0));
                                        if ov > noise {
                                            if descent > 0.0 && descent > max_ramp {
                                                out.ramps
                                                    .entry(tag)
                                                    .or_insert((descent, max_ramp, at));
                                            }
                                            if !spindle_on {
                                                let e =
                                                    out.spindle_off.entry(tag).or_insert((0.0, at));
                                                e.0 = e.0.max(ov);
                                            }
                                        }
                                        let part =
                                            ray_part(&mut parts, ri, bvh, axis, a, z, min, max);
                                        let l = lip(axis, a);
                                        for &(u, v) in &removed {
                                            let thr = out
                                                .gouges
                                                .get(&tag)
                                                .map_or(gouge_tol, |g| g.0.max(gouge_tol));
                                            let (d, t) = max_distance(u, v, thr, l, budget, &|t| {
                                                let p = point(axis, a, z, t);
                                                if is_part(threads, &part, p, t) {
                                                    gouge_distance(threads, bvh, p)
                                                } else {
                                                    0.0
                                                }
                                            });
                                            if d > gouge_tol {
                                                let g = out
                                                    .gouges
                                                    .entry(tag)
                                                    .or_insert((0.0, point(axis, a, z, t)));
                                                if d > g.0 {
                                                    *g = (d, point(axis, a, z, t));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// The intervals a piece on `path` removes from the column at `(x, y)`.
fn sweep(piece: &Piece, path: &MillPath, x: f64, y: f64) -> Vec<(f64, f64)> {
    match *path {
        MillPath::Line(a, b) => line_intervals(piece, a, b, x, y).unwrap_or_default(),
        MillPath::Helix(h, _) => helix_intervals(piece, &h, x, y).unwrap_or_default(),
    }
}

/// The stock's lowest Z. A cylinder stock has no heightmap (`unsupported_axis_mode` before
/// any region exists), so its value here is never used to judge.
fn stock_bottom(stock: &StockShape) -> f64 {
    match *stock {
        StockShape::Box { min, .. } => min.z,
        StockShape::Cylinder { base, radius, .. } => base.z - radius,
    }
}

/// Whether the swept box of a piece of radius `r` from `a` to `b` meets the tile square.
fn box_near(a: [f64; 3], b: [f64; 3], r: f64, x0: f64, y0: f64, s: f64) -> bool {
    a[0].min(b[0]) - r <= x0 + s
        && a[0].max(b[0]) + r >= x0
        && a[1].min(b[1]) - r <= y0 + s
        && a[1].max(b[1]) + r >= y0
}

fn path_near(path: &MillPath, reach: f64, x0: f64, y0: f64, s: f64) -> bool {
    match *path {
        MillPath::Line(a, b) => box_near(a, b, reach, x0, y0, s),
        MillPath::Helix(h, d) => {
            let r = h.e + 0.5 * d + reach;
            h.cx - r <= x0 + s && h.cx + r >= x0 && h.cy - r <= y0 + s && h.cy + r >= y0
        }
    }
}

/// Whether the column at `(x, y)` lies within `reach` of the path in XY.
fn column_near(path: &MillPath, reach: f64, x: f64, y: f64) -> bool {
    match *path {
        MillPath::Line(a, b) => {
            let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
            let ee = ex * ex + ey * ey;
            let t = if ee > 0.0 {
                (((x - a[0]) * ex + (y - a[1]) * ey) / ee).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (dx, dy) = (a[0] + t * ex - x, a[1] + t * ey - y);
            dx * dx + dy * dy <= reach * reach
        }
        MillPath::Helix(h, d) => {
            let rr = ((x - h.cx) * (x - h.cx) + (y - h.cy) * (y - h.cy)).sqrt();
            (rr - h.e).abs() <= reach + 0.5 * d
        }
    }
}

/// `iv ∩ [lo, hi]`.
fn intersect(iv: &[(f64, f64)], lo: f64, hi: f64) -> Vec<(f64, f64)> {
    iv.iter()
        .filter_map(|&(a, b)| {
            let (a, b) = (a.max(lo), b.min(hi));
            (b > a).then_some((a, b))
        })
        .collect()
}

fn total_overlap(col: &Column, lo: f64, hi: f64) -> f64 {
    intersect(&col.iv, lo, hi).iter().map(|(a, b)| b - a).sum()
}

/// `a \ b` for sorted disjoint interval lists.
fn difference(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for &(lo, hi) in a {
        let mut col = Column::full(lo, hi);
        for &(c0, c1) in b {
            col.cut(c0, c1);
        }
        out.extend(col.iv);
    }
    out
}

/// The part's material along the column, within `[z0, z1]`.
fn part_material(
    threads: &[ThreadSpec],
    bvh: &Bvh,
    x: f64,
    y: f64,
    z0: f64,
    z1: f64,
) -> Vec<(f64, f64)> {
    let mesh = bvh.column_material(x, y, z0, z1);
    let mut out = mesh;
    for t in threads {
        let (r, _, _) = t.cylindrical([x, y, 0.0]);
        if r < 0.5 * t.minor_d() || r > 0.5 * t.major_d {
            continue;
        }
        let (lo, hi) = (t.z_lo.max(z0), t.z_hi.min(z1));
        if hi <= lo {
            continue;
        }
        // Inside the thread's range the wall decides: replace the mesh there.
        let mut keep = Column { iv: out };
        keep.cut(lo, hi);
        let mut iv = keep.iv;
        iv.extend(thread_material(t, x, y, lo, hi));
        iv.sort_by(|a, b| a.0.total_cmp(&b.0));
        out = iv;
    }
    out
}

/// The distance from a removed point inside the part to the part's surface, as the gouge rule
/// takes it, never understated: the smaller of the mesh distance and, per thread, a bound of
/// the distance to its wall. Within the thread's Z range that bound is the axial distance (an
/// upper bound of the distance to the wall). Beyond it, with `q` the point moved along the axis
/// onto the range's end: `|z − z_q|` when `q` is air inside the ring (the thread's end face
/// lies between), else `|z − z_q|` plus the axial distance at `q`. The mesh's own surface
/// inside the ring (an internal thread's minor bore, an external one's major cylinder) is not
/// the part's, but it lies in air on the far side of the wall from any material point, so it
/// is never nearer than the wall and the minimum stays an upper bound. Without the wall term a
/// point past the root would measure from that surface. Every term is 1-Lipschitz along Z.
fn gouge_distance(threads: &[ThreadSpec], bvh: &Bvh, p: [f64; 3]) -> f64 {
    let wall = threads.iter().fold(f64::INFINITY, |d, t| {
        let zq = p[2].clamp(t.z_lo, t.z_hi);
        let q = [p[0], p[1], zq];
        let off = (p[2] - zq).abs();
        let bound = if off > 0.0 && t.decides(q) && !t.is_material(q) {
            off
        } else {
            off + t.axial_distance(q)
        };
        d.min(bound)
    });
    bvh.distance_within(Vec3::new(p[0], p[1], p[2]), wall)
}

/// The distance from leftover stock to the part's surface, never overstated: the axial
/// distance times `cos λ` where a thread decides, the mesh's elsewhere (and never more than
/// the mesh's, whose surface outside the thread is real).
fn leftover_distance(threads: &[ThreadSpec], bvh: &Bvh, p: [f64; 3]) -> f64 {
    let mesh = bvh.distance(Vec3::new(p[0], p[1], p[2]));
    match threads.iter().find(|t| t.decides(p)) {
        Some(t) => (t.axial_distance(p) * m::cos(t.lead_angle())).min(mesh),
        None => mesh,
    }
}

/// The largest value of a 1-Lipschitz function on `[a, b]` and where, as far as a decision
/// against `threshold` needs it. Bisection prunes a sub-interval whose bound
/// `max(f(u), f(v)) + (v − u)/2` is at most `max(best, threshold) + ε`:
/// - below the threshold the search ends as soon as no value can pass it;
/// - above it the value is kept to `ε`, which grows in proportion to how far it already passed,
///   since a reported depth needs no more.
///
/// `ε` is [`DIST_EPS`] near the threshold. The returned value never exceeds the true maximum.
/// The true maximum exceeds the threshold only if the returned value does, to within `ε`.
fn max_distance(
    a: f64,
    b: f64,
    threshold: f64,
    lip: f64,
    budget: &Cell<u64>,
    f: &dyn Fn(f64) -> f64,
) -> (f64, f64) {
    let f = |z: f64| {
        budget.set(budget.get().saturating_sub(1));
        f(z)
    };
    let (fa, fb) = (f(a), f(b));
    let mut best = if fa >= fb { (fa, a) } else { (fb, b) };
    let mut stack = vec![(a, fa, b, fb)];
    let mut steps = 0usize;
    while let Some((u, fu, v, fv)) = stack.pop() {
        let eps = DIST_EPS + 0.01 * (best.0 - threshold).max(0.0);
        if fu.max(fv) + 0.5 * lip * (v - u) <= best.0.max(threshold) + eps {
            continue;
        }
        steps += 1;
        if steps > 100_000 || budget.get() == 0 {
            break;
        }
        let mid = 0.5 * (u + v);
        let fm = f(mid);
        if fm > best.0 {
            best = (fm, mid);
        }
        stack.push((u, fu, mid, fm));
        stack.push((mid, fm, v, fv));
    }
    (best.0, best.1)
}

/// Records a gouge for `tag` where a removed stretch inside the part lies deeper than `tol`.
#[allow(clippy::too_many_arguments)]
fn gouge_check(
    removed: &[(f64, f64)],
    x: f64,
    y: f64,
    part: &[(f64, f64)],
    threads: &[ThreadSpec],
    bvh: &Bvh,
    tol: f64,
    tag: u32,
    gouges: &mut BTreeMap<u32, (f64, [f64; 3])>,
    budget: &Cell<u64>,
) {
    for &(lo, hi) in removed {
        for (a, b) in intersect(part, lo, hi) {
            // Only a deeper gouge than this move's deepest so far changes the report.
            let thr = gouges.get(&tag).map_or(tol, |g| g.0.max(tol));
            let (d, zz) = max_distance(a, b, thr, 1.0, budget, &|zz| {
                gouge_distance(threads, bvh, [x, y, zz])
            });
            if d > tol {
                let e = gouges.entry(tag).or_insert((0.0, [x, y, zz]));
                if d > e.0 {
                    *e = (d, [x, y, zz]);
                }
            }
        }
    }
}

/// Caps the column at the convex tools' height `h` and judges what that removed as a gouge of
/// the move `tag` (the earliest move that left the cell there): the main grid leaves the
/// region's cells, so a convex tool's gouge there is judged here. Returns the length removed.
#[allow(clippy::too_many_arguments)]
fn cap_checked(
    col: &mut Column,
    h: f64,
    tag: u32,
    x: f64,
    y: f64,
    part: &[(f64, f64)],
    threads: &[ThreadSpec],
    bvh: &Bvh,
    tol: f64,
    gouges: &mut BTreeMap<u32, (f64, [f64; 3])>,
    budget: &Cell<u64>,
) -> f64 {
    let removed = intersect(&col.iv, h, f64::INFINITY);
    col.cap(h);
    if tag != 0 && !removed.is_empty() {
        gouge_check(&removed, x, y, part, threads, bvh, tol, tag, gouges, budget);
    }
    removed.iter().map(|(a, b)| b - a).sum()
}

/// The part's material along column `k`, computed on first use and kept.
#[allow(clippy::too_many_arguments)]
fn cached_part(
    parts: &mut [Option<Vec<(f64, f64)>>],
    k: usize,
    threads: &[ThreadSpec],
    bvh: &Bvh,
    x: f64,
    y: f64,
    z0: f64,
    z1: f64,
) -> Vec<(f64, f64)> {
    match parts.get_mut(k) {
        Some(slot) => slot
            .get_or_insert_with(|| part_material(threads, bvh, x, y, z0, z1))
            .clone(),
        None => part_material(threads, bvh, x, y, z0, z1),
    }
}

/// The stock's highest Z (see [`stock_bottom`] for a cylinder).
fn stock_top(stock: &StockShape) -> f64 {
    match *stock {
        StockShape::Box { max, .. } => max.z,
        StockShape::Cylinder { base, radius, .. } => base.z + radius,
    }
}

/// The tip's box over a path (XY low and high corners, lowest and highest tip).
fn path_box(path: &MillPath) -> ([f64; 2], [f64; 2], f64, f64) {
    match *path {
        MillPath::Line(a, b) => (
            [a[0].min(b[0]), a[1].min(b[1])],
            [a[0].max(b[0]), a[1].max(b[1])],
            a[2].min(b[2]),
            a[2].max(b[2]),
        ),
        MillPath::Helix(h, _) => {
            let z1 = h.z0 + h.k * h.sweep.abs();
            (
                [h.cx - h.e, h.cy - h.e],
                [h.cx + h.e, h.cy + h.e],
                h.z0.min(z1),
                h.z0.max(z1),
            )
        }
    }
}

/// The radial growth a path's pieces take for a spiral's drift.
fn path_drift(path: &MillPath) -> f64 {
    match *path {
        MillPath::Helix(_, d) => 0.5 * d,
        MillPath::Line(..) => 0.0,
    }
}

/// Removes `[lo, hi]` from sorted disjoint intervals.
fn cut_ray(iv: &mut Vec<(f64, f64)>, lo: f64, hi: f64) {
    let mut out = Vec::with_capacity(iv.len() + 1);
    for &(a, b) in iv.iter() {
        if b <= lo || a >= hi {
            out.push((a, b));
            continue;
        }
        if a < lo {
            out.push((a, lo));
        }
        if b > hi {
            out.push((hi, b));
        }
    }
    *iv = out;
}

/// The mesh's material along a horizontal ray of the tile, computed once.
#[allow(clippy::too_many_arguments)]
fn ray_part(
    parts: &mut [Option<Vec<(f64, f64)>>],
    ri: usize,
    bvh: &Bvh,
    axis: usize,
    across: f64,
    z: f64,
    min: Vec3,
    max: Vec3,
) -> Vec<(f64, f64)> {
    if let Some(Some(p)) = parts.get(ri) {
        return p.clone();
    }
    let (lo, hi) = if axis == 0 {
        (min.x, max.x)
    } else {
        (min.y, max.y)
    };
    let p = if axis == 0 {
        [0.0, across, z]
    } else {
        [across, 0.0, z]
    };
    let v = bvh.line_material(axis, p, lo - 1.0, hi + 1.0);
    if let Some(slot) = parts.get_mut(ri) {
        *slot = Some(v.clone());
    }
    v
}

/// Whether the point (at `t` along its ray) is part material: the thread decides in its ring
/// and Z range, the mesh's material along the ray elsewhere.
fn is_part(threads: &[ThreadSpec], mesh: &[(f64, f64)], p: [f64; 3], t: f64) -> bool {
    match threads.iter().find(|th| th.decides(p)) {
        Some(th) => th.is_material(p),
        None => mesh.iter().any(|&(a, b)| a <= t && t <= b),
    }
}

/// Where a horizontal ray at `across` and height `z` crosses each thread's ring (the radii from
/// its minor to its major diameter, within its Z range), or with `band = Some(w)` the two
/// annuli of width `w` inside the ring at its minor and its major radius.
fn ring_spans(
    threads: &[ThreadSpec],
    axis: usize,
    across: f64,
    z: f64,
    band: Option<f64>,
) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for th in threads {
        if !(th.z_lo..=th.z_hi).contains(&z) {
            continue;
        }
        let (c_along, c_across) = if axis == 0 {
            (th.axis_point[0], th.axis_point[1])
        } else {
            (th.axis_point[1], th.axis_point[0])
        };
        let d = across - c_across;
        let (r1, r2) = (0.5 * th.minor_d(), 0.5 * th.major_d);
        let annuli = match band {
            None => vec![(r1, r2)],
            Some(w) => vec![(r1, (r1 + w).min(r2)), ((r2 - w).max(r1), r2)],
        };
        for (ri, ro) in annuli {
            if d.abs() > ro {
                continue;
            }
            let wo = (ro * ro - d * d).max(0.0).sqrt();
            if d.abs() >= ri {
                out.push((c_along - wo, c_along + wo));
            } else {
                let wi = (ri * ri - d * d).max(0.0).sqrt();
                out.push((c_along - wo, c_along - wi));
                out.push((c_along + wi, c_along + wo));
            }
        }
    }
    out
}

/// Sorts and merges intervals.
fn merge(mut v: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    v.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(v.len());
    for (a, b) in v {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}
