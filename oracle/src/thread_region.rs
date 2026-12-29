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
//!   ask how the column stood before the move. A tile's replay is [`TileStock`]: the
//!   judgement watches its steps ([`Watch`]), a snapshot does not, and a watcher only reads
//!   the stock, so both hold the same columns.
//! * **Snapshots** (M5.48, oracle.md §2 step 3): [`RegionLog::stock`] gives the region's
//!   columns after the moves logged so far, from tiles it keeps and steps forward; it is bit
//!   for bit the replay of every tile from the start, as the judgement replays them. The
//!   stock and the kept tiles are held to a budget (`RegionBudget`).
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
//!     A runout band one pitch wide at each thread end inside material is left out of the
//!     search (D103, [`runout_bands`]): a disc tooth cannot finish the groove there.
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
use crate::thread_achievable::Achievable;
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

/// Most (move, tile) pairs the region keeps for [`RegionLog::contains`]; more is `unsupported`.
pub const MAX_TILE_REFS: usize = 1 << 24;

/// Most distance evaluations one judgement may spend; past it the region is `unsupported`, so
/// a faulty program ends with findings in bounded time.
pub const MAX_EVALS: u64 = 50_000_000;

/// Most distance evaluations one horizontal ray may spend; past it the region is
/// `unsupported`. A fixed budget per ray keeps the result independent of the threads.
pub const RAY_EVALS: u64 = 200_000;

/// Bisection steps one distance search may take; past it the search is undecided and empties
/// the budget, which the region reports as `unsupported`.
const MAX_STEPS: usize = 100_000;

/// Slack of the certified distance searches (mm), plus 1 % of how far a value already passed
/// the threshold, the thread check's resolution: a gouge between `tol.gouge` and
/// `tol.gouge + DIST_EPS` can go unreported (oracle.md §3, D95).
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
    /// The thread-mill moves that reach each tile (indices into `entries`), so that
    /// [`RegionLog::contains`] looks at those alone.
    by_tile: BTreeMap<(i64, i64), Vec<usize>>,
    /// The entries of `by_tile`, all tiles together; past `tile_cap` ([`MAX_TILE_REFS`]) the
    /// region is `unsupported`.
    tile_refs: usize,
    tile_cap: usize,
    overflow: Option<String>,
    drift: f64,
    /// The tiles [`RegionLog::stock`] keeps between calls.
    cache: Option<Box<RegionCache>>,
    /// The entries the tiles kept between calls of [`RegionLog::stock`] may hold
    /// ([`RegionBudget`]): [`crate::MAX_SNAPSHOT_CELLS`].
    keep_cap: u64,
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
    /// The move the region could not judge, where one is to blame (the exact check's move past
    /// its budget), for the finding's location.
    pub unsupported_tag: Option<u32>,
    /// The exact check's gouges by tag (oracle.md §2c item 4, [`crate::thread_exact`]):
    /// (depth of the part's surface in the tool, point).
    pub exact_gouges: BTreeMap<u32, (f64, [f64; 3])>,
    /// Moves whose exact gouge only continues the previous move's from their shared endpoint
    /// ([`crate::thread_exact::ExactResult::continued`]).
    pub exact_continued: BTreeSet<u32>,
    /// The exact check's depth evaluations.
    pub exact_evals: u64,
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
            by_tile: BTreeMap::new(),
            tile_refs: 0,
            tile_cap: MAX_TILE_REFS,
            overflow,
            drift: 0.0,
            cache: None,
            keep_cap: crate::verify::MAX_SNAPSHOT_CELLS,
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
        self.tile_refs = self.tile_refs.saturating_add(n as usize);
        if self.tile_refs > self.tile_cap {
            self.overflow = Some(format!(
                "the thread mill's moves reach tiles more than {} times in all",
                self.tile_cap
            ));
            self.region = BTreeSet::new();
            self.by_tile = BTreeMap::new();
            return;
        }
        let index = self.entries.len().saturating_sub(1);
        for ty in ty0 as i64..=ty1 as i64 {
            for tx in tx0 as i64..=tx1 as i64 {
                self.region.insert((tx, ty));
                self.by_tile.entry((tx, ty)).or_default().push(index);
            }
        }
        let cells = (self.region.len() as u64).saturating_mul((TILE * TILE) as u64);
        if cells > self.cap {
            self.overflow = Some(format!(
                "the thread region needs more than {} cells at {} mm",
                self.cap, self.cell
            ));
            self.region = BTreeSet::new();
            self.by_tile = BTreeMap::new();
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
        let s = self.side();
        let key = ((x / s).floor() as i64, (y / s).floor() as i64);
        let Some(moves) = self.by_tile.get(&key) else {
            return false;
        };
        moves.iter().any(|&n| match self.entries.get(n) {
            Some(Entry::Mill { tool, path, .. }) => self.mills.get(tool).is_some_and(|sh| {
                let grow = match path {
                    MillPath::Helix(_, d) => 0.5 * d,
                    MillPath::Line(..) => 0.0,
                };
                column_near(path, sh.crest_radius.max(sh.shank_radius) + grow, x, y)
            }),
            _ => false,
        })
    }

    /// The replay and judgement (module docs), then the exact check (oracle.md §2c item 4,
    /// [`crate::thread_exact`]) of the moves the rays did not blame.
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
        let mut out = self.judge_rays(
            stock,
            bvh,
            threads,
            gouge_tol,
            leftover_tol,
            allowance,
            noise,
            cancel,
        )?;
        if out.unsupported.is_some() {
            return Ok(out);
        }
        let moves: Vec<crate::thread_exact::MillMove> = self
            .entries
            .iter()
            .filter_map(|e| match *e {
                Entry::Mill {
                    tool, path, tag, ..
                } => Some(crate::thread_exact::MillMove { tool, path, tag }),
                Entry::Convex { .. } => None,
            })
            .collect();
        let blamed: BTreeSet<u32> = out
            .gouges
            .keys()
            .chain(out.neck_gouges.keys())
            .chain(out.shank_gouges.keys())
            .copied()
            .collect();
        let exact = crate::thread_exact::exact_gouges(
            &self.mills,
            &moves,
            &blamed,
            threads,
            bvh,
            gouge_tol,
            cancel,
        )?;
        out.exact_gouges = exact.gouges;
        out.exact_continued = exact.continued;
        out.exact_evals = exact.evals;
        if let Some(why) = exact.unsupported {
            out.unsupported = Some(why);
            out.unsupported_tag = exact.unsupported_tag;
        }
        Ok(out)
    }

    /// The replay and the rays' judgement (module docs).
    #[allow(clippy::too_many_arguments)]
    fn judge_rays(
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
        // The groove each thread's teeth can reach, from every thread mill the program uses
        // (oracle.md §2c item 5).
        let used: BTreeSet<u32> = self
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Mill { tool, .. } => Some(*tool),
                Entry::Convex { .. } => None,
            })
            .collect();
        let teeth: Vec<&Piece> = used
            .iter()
            .filter_map(|n| self.mills.get(n).and_then(|sh| sh.teeth.first()))
            .collect();
        let reach: Vec<Option<Achievable>> =
            threads.iter().map(|t| Achievable::new(t, &teeth)).collect();
        // Each thread's ends inside material, whose runout bands excuse leftover (D103).
        let runout: Vec<[bool; 2]> = threads.iter().map(|t| runout_ends(t, bvh)).collect();
        let stock_top = stock_top(stock);
        let budget = Cell::new(MAX_EVALS);
        let s = self.side();
        let c = self.cell;
        // The region's X and Y rays first (oracle.md §2c item 2): they name the columns a gouge
        // seen only sideways uncovers, which the Z loop below then does not count.
        let mut uncovered = Uncovered::default();
        if let (Some(&(tx0, _)), Some(&(tx1, _))) = (
            self.region.iter().min_by_key(|t| t.0),
            self.region.iter().max_by_key(|t| t.0),
        ) && let (Some(ty0), Some(ty1)) = (
            self.region.iter().map(|t| t.1).min(),
            self.region.iter().map(|t| t.1).max(),
        ) {
            let span =
                |a: i64, b: i64| usize::try_from(b - a + 1).unwrap_or(0).saturating_mul(TILE);
            match self.horizontal(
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
                cancel,
            ) {
                Ok(u) => uncovered = u,
                Err(RayStop::Cancelled(c)) => return Err(c),
                Err(RayStop::Unsupported(m)) => {
                    out.unsupported = Some(m);
                    return Ok(out);
                }
            }
        }
        // The covered columns: neither leftover nor gouged (on any ray).
        // The columns, tile by tile: the replay (one stepping code for the judgement and the
        // snapshots, [`TileStock`]) with the judgement watching it.
        let mut judge = Judge {
            threads,
            bvh,
            gouge_tol,
            leftover_tol,
            allowance,
            noise,
            stock_bottom,
            stock_top,
            max_intervals: self.max_intervals as usize,
            reach: &reach,
            runout: &runout,
            uncovered: &uncovered,
            budget: &budget,
            cell: c,
            out: &mut out,
            good: 0,
            parts: Vec::new(),
            gouged: Vec::new(),
            i0: 0,
            j0: 0,
        };
        let mut failed: Option<String> = None;
        for &(tx, ty) in &self.region {
            cancel.check()?;
            if budget.get() == 0 {
                failed = Some(format!(
                    "the thread region's distance searches passed their budget of {MAX_EVALS} evaluations"
                ));
                break;
            }
            if let Err(m) = self.replay_tile(stock, (tx, ty), stock_bottom, &mut judge, cancel)? {
                failed = Some(m);
                break;
            }
        }
        let good = judge.good;
        if let Some(m) = failed {
            out.unsupported = Some(m);
            return Ok(out);
        }
        out.good_columns = good;
        if budget.get() == 0 {
            out.unsupported = Some(format!(
                "the thread region's distance searches passed their budget of {MAX_EVALS} evaluations"
            ));
        }
        Ok(out)
    }
    /// The region's X and Y rays (oracle.md §2c item 2): every move in order on the rays its
    /// box reaches (convex tools by their exact chord, a thread mill's teeth by
    /// [`x_ray_intervals_in`]), with the ramp and spindle checks of the Z rays and the gouge
    /// check where the Z columns are blind (the mesh's material outside the rings, bands on the
    /// minor and major cylinders). Leftover, the volume, the neck and the shank are the Z
    /// rays'. Each ray is a pure function of its index with its own evaluation budget, run on
    /// [`crate::par::map`] and merged in ray order, so the result does not depend on the
    /// threads.
    #[allow(clippy::too_many_arguments)]
    fn horizontal(
        &self,
        (x0, y0, nxc, nyc): (f64, f64, usize, usize),
        stock: &StockShape,
        bvh: &Bvh,
        threads: &[ThreadSpec],
        (gouge_tol, noise): (f64, f64),
        out: &mut RegionResult,
        cancel: &pathcraft_geom::Cancel,
    ) -> Result<Uncovered, RayStop> {
        let mut uncovered = Uncovered::default();
        let StockShape::Box { min, max } = *stock else {
            return Ok(uncovered);
        };
        let c = self.cell;
        let k_lo = ((min.z / c - 0.5).ceil() as i64).max(i64::MIN / 4);
        let k_hi = (max.z / c - 0.5).floor() as i64;
        if k_hi < k_lo || k_hi - k_lo > 1_000_000 {
            return Err(RayStop::Unsupported(format!(
                "the stock from z = {} to {} holds no row of horizontal rays at {c} mm, or too many",
                min.z, max.z
            )));
        }
        let nz = (k_hi - k_lo + 1) as usize;
        let n = (nxc + nyc).saturating_mul(nz);
        if n > self.cap as usize {
            return Err(RayStop::Unsupported(format!(
                "the thread region needs more than {} horizontal rays",
                self.cap
            )));
        }
        // Each entry's box: XY reach and the tip heights it can cut at (cutters reach up
        // without end; a thread mill's teeth reach `teeth_top` above the tip).
        let boxes: Vec<Option<[f64; 6]>> = self
            .entries
            .iter()
            .map(|e| match *e {
                Entry::Convex { shape, a, b, .. } => {
                    let r = shape.radius();
                    Some([
                        a[0].min(b[0]) - r,
                        a[0].max(b[0]) + r,
                        a[1].min(b[1]) - r,
                        a[1].max(b[1]) + r,
                        a[2].min(b[2]),
                        f64::INFINITY,
                    ])
                }
                Entry::Mill { tool, path, .. } => {
                    let sh = self.mills.get(&tool)?;
                    let (lo, hi, zlo, zhi) = path_box(&path);
                    let r = sh.crest_radius + path_drift(&path);
                    Some([
                        lo[0] - r,
                        hi[0] + r,
                        lo[1] - r,
                        hi[1] + r,
                        zlo,
                        zhi + sh.teeth_top,
                    ])
                }
            })
            .collect();
        let ray = |ri: usize| -> (usize, i64, RayOut) {
            let (axis, j, k) = if ri < nyc * nz {
                (0usize, ri / nz, ri % nz)
            } else {
                (1usize, (ri - nyc * nz) / nz, (ri - nyc * nz) % nz)
            };
            let z = ((k_lo + k as i64) as f64 + 0.5) * c;
            let across = if axis == 0 { y0 } else { x0 } + (j as f64 + 0.5) * c;
            let (lo, hi) = if axis == 0 {
                (x0.max(min.x), (x0 + nxc as f64 * c).min(max.x))
            } else {
                (y0.max(min.y), (y0 + nyc as f64 * c).min(max.y))
            };
            let (amin, amax) = if axis == 0 {
                (min.y, max.y)
            } else {
                (min.x, max.x)
            };
            let budget = Cell::new(RAY_EVALS);
            let row = (across / c).floor() as i64;
            let r = ray_judge(
                self,
                &boxes,
                (axis, across, z),
                (lo, hi),
                (amin..=amax).contains(&across),
                (min, max),
                bvh,
                threads,
                (gouge_tol, noise),
                &budget,
            );
            (axis, row, r)
        };
        // In chunks, with the token checked between them on this thread.
        const CHUNK: usize = 8192;
        let mut done = 0usize;
        while done < n {
            cancel.check().map_err(RayStop::Cancelled)?;
            let len = CHUNK.min(n - done);
            let results = crate::par::map(len, 64, |i| ray(done + i));
            for (axis, row, r) in results {
                if let Some(m) = r.error {
                    return Err(RayStop::Unsupported(m));
                }
                if r.exhausted {
                    return Err(RayStop::Unsupported(format!(
                        "a horizontal ray's distance searches passed their budget of {RAY_EVALS} evaluations"
                    )));
                }
                uncovered
                    .add(axis, row, &r.uncovered)
                    .map_err(RayStop::Unsupported)?;
                for (tag, d, at) in r.gouges {
                    let g = out.gouges.entry(tag).or_insert((0.0, at));
                    if d > g.0 {
                        *g = (d, at);
                    }
                }
                for (tag, descent, limit, at) in r.ramps {
                    out.ramps.entry(tag).or_insert((descent, limit, at));
                }
                for (tag, ov, at) in r.spindle_off {
                    let e = out.spindle_off.entry(tag).or_insert((0.0, at));
                    e.0 = e.0.max(ov);
                }
            }
            done += len;
        }
        Ok(uncovered)
    }
}

/// What the replay of a tile ([`TileStock`]) shows the code that watches it: the judgement
/// ([`Judge`]) or nothing (a snapshot, [`Quiet`]). A watcher sees each step before the replay
/// applies it and never changes the stock, so every watcher sees the same stock. An `Err` is
/// the region's `unsupported`.
trait Watch {
    /// A tile's replay starts.
    fn start_tile(&mut self, grid: &Grid);
    /// Whether the neck and shank of a thread-mill move are swept (they remove nothing).
    fn wants_neck(&self) -> bool;
    /// Whether [`Watch::neck`] and [`Watch::tooth`] do nothing for a span that meets no
    /// material of the column (the replay then leaves out a sweep that cannot meet any,
    /// [`Reach`]).
    fn idle_off_material(&self) -> bool;
    /// Column `k` at `(x, y)` is about to be capped or cut, or is final.
    fn column(&mut self, k: usize, x: f64, y: f64) -> Result<(), String>;
    /// Column `k` is about to be capped at the tile's height `h` (blame `htag`).
    fn cap(&mut self, k: usize, col: &Column, h: f64, htag: u32, x: f64, y: f64);
    /// The neck or shank of move `m` meets `[lo, hi]` of column `k` (nothing is removed).
    fn neck(&mut self, k: usize, piece: NeckPiece<'_>, x: f64, y: f64);
    /// A tooth of move `m` is about to remove `[lo, hi]` from column `k`.
    fn tooth(&mut self, k: usize, col: &Column, span: (f64, f64), m: &MillStep, x: f64, y: f64);
    /// Column `k` (cell `(i, j)` of the tile) is final.
    fn finish(&mut self, k: usize, i: usize, col: &Column, j: usize, x: f64, y: f64);
}

/// A thread-mill move as the replay applies it.
#[derive(Debug, Clone, Copy)]
struct MillStep {
    tag: u32,
    spindle_on: bool,
    descent: f64,
    max_ramp: f64,
}

/// A neck or shank sweep through a column, for [`Watch::neck`].
struct NeckPiece<'a> {
    name: &'static str,
    col: &'a Column,
    lo: f64,
    hi: f64,
    tag: u32,
}

/// The watcher of a snapshot: it sees nothing.
pub(crate) struct Quiet;

impl Watch for Quiet {
    fn start_tile(&mut self, _: &Grid) {}
    fn wants_neck(&self) -> bool {
        false
    }
    fn idle_off_material(&self) -> bool {
        true
    }
    fn column(&mut self, _: usize, _: f64, _: f64) -> Result<(), String> {
        Ok(())
    }
    fn cap(&mut self, _: usize, _: &Column, _: f64, _: u32, _: f64, _: f64) {}
    fn neck(&mut self, _: usize, _: NeckPiece<'_>, _: f64, _: f64) {}
    fn tooth(&mut self, _: usize, _: &Column, _: (f64, f64), _: &MillStep, _: f64, _: f64) {}
    fn finish(&mut self, _: usize, _: usize, _: &Column, _: usize, _: f64, _: f64) {}
}

/// One tile of the region's stock during the replay (module docs, "The replay, per tile"):
/// its heightmap tile, which takes the convex pieces as the main grid did, and its Z columns.
#[derive(Debug, Clone)]
pub(crate) struct TileStock {
    pub(crate) grid: Grid,
    hm: Heightmap,
    /// The stock's height at each cell before any move (`None` outside the stock's XY).
    h0: Vec<Option<f64>>,
    /// The columns a thread-mill move has reached so far, by `j · TILE + i`.
    cols: Vec<Option<Column>>,
    /// Entries of the log applied, from the first.
    pub(crate) applied: usize,
    /// Columns a thread-mill move reached while [`RegionLog::contains`] did not hold them yet
    /// (a move on a tile edge the log filed under the next tile). A later move can bring them
    /// into the region; the replay from the start then gives them that move's cut, so a cache
    /// holding such a column replays the tile again ([`RegionCache::sync`]).
    skipped: BTreeSet<usize>,
}

impl TileStock {
    /// Tile `(tx, ty)` of `log` before any move.
    fn new(log: &RegionLog, stock: &StockShape, (tx, ty): (i64, i64)) -> Result<TileStock, String> {
        let grid = Grid {
            cell: log.cell,
            i0: tx.saturating_mul(TILE as i64),
            j0: ty.saturating_mul(TILE as i64),
            nx: TILE,
            ny: TILE,
        };
        let hm = Heightmap::tile(stock, grid).map_err(|u| u.message)?;
        // A cell outside the stock's XY is no column (the main grid skips it too).
        let h0 = (0..TILE * TILE)
            .map(|k| {
                hm.cell(k % TILE, k / TILE)
                    .map(|(h, _)| f64::from(h))
                    .filter(|h| h.is_finite())
            })
            .collect();
        Ok(TileStock {
            grid,
            hm,
            h0,
            cols: vec![None; TILE * TILE],
            applied: 0,
            skipped: BTreeSet::new(),
        })
    }

    /// The intervals of the columns reached so far.
    fn intervals(&self) -> u64 {
        self.cols
            .iter()
            .flatten()
            .map(|c| c.len() as u64)
            .fold(0u64, u64::saturating_add)
    }

    /// Applies the log's next entry; `Ok(Ok(true))` when it reached the tile (its heightmap
    /// or a column may have changed). A column first reached by a thread-mill move starts as
    /// the stock from its bottom to its height before any move, as every column of the region
    /// does: no earlier move touched it.
    fn step<W: Watch>(
        &mut self,
        log: &RegionLog,
        stock_bottom: f64,
        w: &mut W,
        cancel: &pathcraft_geom::Cancel,
    ) -> Result<Result<bool, String>, pathcraft_geom::Cancelled> {
        let n = self.applied;
        let Some(e) = log.entries.get(n) else {
            return Ok(Ok(false));
        };
        self.applied += 1;
        if n % 4096 == 4095 {
            cancel.check()?;
        }
        let s = log.side();
        let grid = self.grid;
        let (x0, y0) = (grid.i0 as f64 * log.cell, grid.j0 as f64 * log.cell);
        match *e {
            Entry::Convex { shape, a, b, tag } => {
                let r = shape.radius();
                if !box_near(a, b, r, x0, y0, s) {
                    return Ok(Ok(false));
                }
                let z = UnitVec3::Z;
                let seg = PoseSegment {
                    from: Pose::new(Vec3::new(a[0], a[1], a[2]), z),
                    to: Pose::new(Vec3::new(b[0], b[1], b[2]), z),
                };
                match self.hm.cut(&shape, &seg, tag, 0.0) {
                    Err(u) => return Ok(Err(u.message)),
                    // The region's columns take the heightmap's tops, not a hollow below one.
                    Ok(c) if c.undercut.is_some() => {
                        return Ok(Err(
                            "a necked tool's flutes cut under stock in a thread's region, whose \
                             columns do not hold that hollow (#41)"
                                .to_owned(),
                        ));
                    }
                    Ok(_) => {}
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
                let Some(shape) = log.mills.get(&tool) else {
                    return Ok(Ok(false));
                };
                let reach = shape.crest_radius.max(shape.shank_radius);
                if !path_near(&path, reach, x0, y0, s) {
                    return Ok(Ok(false));
                }
                let grow = match path {
                    MillPath::Helix(_, d) => 0.5 * d,
                    MillPath::Line(..) => 0.0,
                };
                let teeth: Vec<Piece> = shape.teeth.iter().map(|p| p.grown_radial(grow)).collect();
                let neck = shape.neck.grown_radial(grow);
                let shank = Piece {
                    bot: vec![
                        (0.0, shape.neck_top),
                        (shape.shank_radius + grow, shape.neck_top),
                    ],
                    top: vec![(0.0, 1e6), (shape.shank_radius + grow, 1e6)],
                    crest: None,
                };
                let step = MillStep {
                    tag,
                    spindle_on,
                    descent,
                    max_ramp,
                };
                // What each piece's sweep can reach at most, to leave out the sweeps that
                // cannot meet a column's material ([`Reach`]).
                #[cfg(not(test))]
                let idle = w.idle_off_material();
                #[cfg(test)]
                let idle = w.idle_off_material() && !tests::EVERY_SWEEP.get();
                let reach_of = |p: &Piece| idle.then(|| Reach::new(p, &path)).flatten();
                let (neck_reach, shank_reach) = (reach_of(&neck), reach_of(&shank));
                let teeth_reach: Vec<Option<Reach>> = teeth.iter().map(reach_of).collect();
                for j in 0..TILE {
                    // A checkpoint a row: a helix of many turns gives a column many candidates.
                    cancel.check()?;
                    for i in 0..TILE {
                        let k = j * TILE + i;
                        let (x, y) = (grid.cx(i), grid.cy(j));
                        if !column_near(&path, reach + grow, x, y) {
                            continue;
                        }
                        let Some(slot) = self.cols.get_mut(k) else {
                            continue;
                        };
                        // A column of the region (as the log holds it now) not reached
                        // before.
                        if slot.is_none() {
                            let Some(h0) = self.h0.get(k).copied().flatten() else {
                                continue;
                            };
                            if !log.contains(x, y) {
                                self.skipped.insert(k);
                                continue;
                            }
                            *slot = Some(Column::full(stock_bottom, h0));
                        }
                        let Some(col) = slot.as_mut() else {
                            continue;
                        };
                        if let Err(m) = w.column(k, x, y) {
                            return Ok(Err(m));
                        }
                        if let Some((h, htag)) = self.hm.cell(i, j) {
                            w.cap(k, col, f64::from(h), htag, x, y);
                            col.cap(f64::from(h));
                        }
                        // Neck and shank, against the column as it stands.
                        if w.wants_neck() {
                            for (name, piece, far) in [
                                ("neck", &neck, &neck_reach),
                                ("shank", &shank, &shank_reach),
                            ] {
                                if far.as_ref().is_some_and(|r| r.misses(col, x, y)) {
                                    continue;
                                }
                                let swept = match sweep(piece, &path, x, y) {
                                    Ok(v) => v,
                                    Err(m) => return Ok(Err(m)),
                                };
                                for (lo, hi) in swept {
                                    let p = NeckPiece {
                                        name,
                                        col,
                                        lo,
                                        hi,
                                        tag,
                                    };
                                    w.neck(k, p, x, y);
                                }
                            }
                        }
                        for (tooth, far) in teeth.iter().zip(&teeth_reach) {
                            if far.as_ref().is_some_and(|r| r.misses(col, x, y)) {
                                continue;
                            }
                            let swept = match sweep(tooth, &path, x, y) {
                                Ok(v) => v,
                                Err(m) => return Ok(Err(m)),
                            };
                            for (lo, hi) in swept {
                                w.tooth(k, col, (lo, hi), &step, x, y);
                                col.cut(lo, hi);
                            }
                        }
                        if col.len() > log.max_intervals as usize {
                            return Ok(Err(format!(
                                "a thread-region column needs more than {} intervals",
                                log.max_intervals
                            )));
                        }
                    }
                }
            }
        }
        Ok(Ok(true))
    }

    /// The final columns: every column of the region in the tile (those
    /// [`RegionLog::contains`] holds) capped at the tile's height, each shown to `w` as final.
    /// A column no thread-mill move has reached is the stock below the tile's height.
    fn finish<W: Watch>(
        &mut self,
        log: &RegionLog,
        stock_bottom: f64,
        w: &mut W,
    ) -> Result<(), String> {
        let grid = self.grid;
        for j in 0..TILE {
            for i in 0..TILE {
                let k = j * TILE + i;
                let (x, y) = (grid.cx(i), grid.cy(j));
                let Some(slot) = self.cols.get_mut(k) else {
                    continue;
                };
                if slot.is_none() {
                    if !log.contains(x, y) {
                        continue;
                    }
                    let Some(h0) = self.h0.get(k).copied().flatten() else {
                        continue;
                    };
                    *slot = Some(Column::full(stock_bottom, h0));
                }
                let Some(col) = slot.as_mut() else {
                    continue;
                };
                w.column(k, x, y)?;
                if let Some((h, htag)) = self.hm.cell(i, j) {
                    w.cap(k, col, f64::from(h), htag, x, y);
                    col.cap(f64::from(h));
                }
                w.finish(k, i, col, j, x, y);
            }
        }
        Ok(())
    }
}

impl RegionLog {
    /// The replay of tile `(tx, ty)` over the whole log, watched by `w`, and its final columns.
    /// `Ok(Err)`: the region's `unsupported`.
    fn replay_tile<W: Watch>(
        &self,
        stock: &StockShape,
        tile: (i64, i64),
        stock_bottom: f64,
        w: &mut W,
        cancel: &pathcraft_geom::Cancel,
    ) -> Result<Result<TileStock, String>, pathcraft_geom::Cancelled> {
        let mut t = match TileStock::new(self, stock, tile) {
            Ok(t) => t,
            Err(m) => return Ok(Err(m)),
        };
        w.start_tile(&t.grid);
        while t.applied < self.entries.len() {
            if let Err(m) = t.step(self, stock_bottom, w, cancel)? {
                return Ok(Err(m));
            }
        }
        if let Err(m) = t.finish(self, stock_bottom, w) {
            return Ok(Err(m));
        }
        Ok(Ok(t))
    }
}

/// A rectangle of the region's cells: columns `i0..i1` and rows `j0..j1` (ends excluded), in
/// cell indices of the `cell_thread_mm` lattice (cell `(i, j)` has its centre at
/// `((i + ½)·cell, (j + ½)·cell)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionRect {
    pub i0: i64,
    pub j0: i64,
    pub i1: i64,
    pub j1: i64,
}

impl RegionRect {
    pub(crate) fn union(self, o: RegionRect) -> RegionRect {
        RegionRect {
            i0: self.i0.min(o.i0),
            j0: self.j0.min(o.j0),
            i1: self.i1.max(o.i1),
            j1: self.j1.max(o.j1),
        }
    }

    fn of_tile(grid: &Grid) -> RegionRect {
        RegionRect {
            i0: grid.i0,
            j0: grid.j0,
            i1: grid.i0.saturating_add(TILE as i64),
            j1: grid.j0.saturating_add(TILE as i64),
        }
    }
}

/// The thread region's stock at a point of the run (oracle.md §2 step 3, "Snapshots"): its Z
/// columns, each the material along Z at a cell centre of the region, as the judgement's
/// replay holds them after the run's last move, capped at the convex tools' height. Outside
/// the region the stock is the heightmap's.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionStock {
    cell: f64,
    /// The region's columns by cell index `(i, j)`; empty where it could not be followed.
    columns: BTreeMap<(i64, i64), Column>,
    unsupported: Option<String>,
}

impl RegionStock {
    /// The cell size (`cell_thread_mm`).
    pub fn cell(&self) -> f64 {
        self.cell
    }

    /// The material intervals `(z_lo, z_hi)` along Z of column `(i, j)`, rising; `None` where
    /// the cell is not in the region.
    pub fn column(&self, i: i64, j: i64) -> Option<&[(f64, f64)]> {
        self.columns.get(&(i, j)).map(|c| c.iv.as_slice())
    }

    /// Every column of the region, by cell index, rows then columns rising.
    pub fn columns(&self) -> impl Iterator<Item = ((i64, i64), &[(f64, f64)])> {
        self.columns.iter().map(|(&k, c)| (k, c.iv.as_slice()))
    }

    /// Why the region's stock could not be followed (the region's `unsupported`); its columns
    /// are then empty.
    pub fn unsupported(&self) -> Option<&str> {
        self.unsupported.as_deref()
    }

    /// The number of intervals of all columns.
    pub fn intervals(&self) -> u64 {
        self.columns.values().map(|c| c.len() as u64).sum()
    }

    fn failed(cell: f64, why: String) -> RegionStock {
        RegionStock {
            cell,
            columns: BTreeMap::new(),
            unsupported: Some(why),
        }
    }

    /// The final columns of `tiles` (each a clone finished on its own), held to `budget`
    /// entries (a column and each of its intervals one entry, [`RegionBudget`]). A tile is
    /// counted at its bound before it is cloned and at its columns after, so nothing past the
    /// budget is allocated.
    fn of_tiles<'t>(
        log: &RegionLog,
        stock_bottom: f64,
        tiles: impl Iterator<Item = &'t TileStock>,
        budget: &mut RegionBudget,
    ) -> Result<RegionStock, String> {
        let mut columns = BTreeMap::new();
        for t in tiles {
            // Finishing gives every region cell of the tile a column of at most one interval;
            // a reached column keeps its intervals.
            budget.check(t.intervals().saturating_add(3 * (TILE * TILE) as u64))?;
            let mut t = t.clone();
            // `Quiet` never fails a column.
            let _ = t.finish(log, stock_bottom, &mut Quiet);
            let mut used = 0u64;
            for (k, c) in t.cols.into_iter().enumerate() {
                if let Some(c) = c {
                    used = used.saturating_add(1 + c.len() as u64);
                    let (i, j) = ((k % TILE) as i64, (k / TILE) as i64);
                    columns.insert((t.grid.i0 + i, t.grid.j0 + j), c);
                }
            }
            budget.spend(used);
        }
        Ok(RegionStock {
            cell: log.cell,
            columns,
            unsupported: None,
        })
    }
}

/// The entries a region's stock may hold (oracle.md §2 step 3, "The thread region's stock"):
/// [`crate::MAX_SNAPSHOT_CELLS`] for one call, over all its snapshots. A column is one entry
/// (its map node, about 48 bytes) and each of its intervals one more (16 bytes); the cache a
/// playback keeps counts each tile's 4096 cells (48 bytes each) and its intervals.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RegionBudget {
    pub(crate) left: u64,
}

impl RegionBudget {
    pub(crate) fn new() -> RegionBudget {
        RegionBudget {
            left: crate::verify::MAX_SNAPSHOT_CELLS,
        }
    }

    /// An error when `n` more entries would pass the budget.
    fn check(&self, n: u64) -> Result<(), String> {
        if n > self.left {
            return Err(format!(
                "the thread region's stock would hold more than {} entries (columns and \
                 their intervals)",
                crate::verify::MAX_SNAPSHOT_CELLS
            ));
        }
        Ok(())
    }

    fn spend(&mut self, n: u64) {
        self.left = self.left.saturating_sub(n);
    }
}

/// Why [`RegionLog::stock`] stopped without a stock.
#[derive(Debug)]
pub(crate) enum RegionStop {
    Cancelled(pathcraft_geom::Cancelled),
    /// The stock, or the tiles kept for it, would pass the [`RegionBudget`].
    TooLarge(String),
}

impl From<pathcraft_geom::Cancelled> for RegionStop {
    fn from(c: pathcraft_geom::Cancelled) -> RegionStop {
        RegionStop::Cancelled(c)
    }
}

/// The region's tiles kept between calls of [`RegionLog::stock`], stepped forward as the log
/// grows. It lives in the log, so a clone of the run (a playback keyframe, the stock before a
/// file that stops reading) carries the tiles that match its log.
#[derive(Debug, Clone, Default)]
struct RegionCache {
    tiles: BTreeMap<(i64, i64), TileStock>,
    changed: Option<RegionRect>,
}

impl RegionCache {
    /// Steps every tile of the region to the log's end; a tile the region gained replays the
    /// log from the start, as does a tile with a skipped column the region now holds.
    ///
    /// The kept tiles are held to the [`RegionBudget`]: each tile's cells and every interval
    /// of its columns count, checked before a tile is made and after it is stepped.
    fn sync(
        &mut self,
        log: &RegionLog,
        stock: &StockShape,
        stock_bottom: f64,
        cancel: &pathcraft_geom::Cancel,
    ) -> Result<Result<(), String>, RegionStop> {
        let slots = (TILE * TILE) as u64;
        let mut cost: u64 = self
            .tiles
            .values()
            .map(|t| t.intervals().saturating_add(slots))
            .fold(0u64, u64::saturating_add);
        let budget = RegionBudget { left: log.keep_cap };
        for &key in &log.region {
            let stale = self.tiles.get(&key).is_none_or(|t| {
                t.applied > log.entries.len()
                    || t.skipped
                        .iter()
                        .any(|&k| log.contains(t.grid.cx(k % TILE), t.grid.cy(k / TILE)))
            });
            if stale {
                match self.tiles.get(&key) {
                    Some(old) => cost = cost.saturating_sub(old.intervals()),
                    None => {
                        budget
                            .check(cost.saturating_add(slots))
                            .map_err(RegionStop::TooLarge)?;
                        cost = cost.saturating_add(slots);
                    }
                }
                let t = match TileStock::new(log, stock, key) {
                    Ok(t) => t,
                    Err(m) => return Ok(Err(m)),
                };
                self.changed = Some(match self.changed {
                    Some(c) => c.union(RegionRect::of_tile(&t.grid)),
                    None => RegionRect::of_tile(&t.grid),
                });
                self.tiles.insert(key, t);
            }
            let Some(t) = self.tiles.get_mut(&key) else {
                continue;
            };
            let mut touched = false;
            let before = t.intervals();
            while t.applied < log.entries.len() {
                match t.step(log, stock_bottom, &mut Quiet, cancel)? {
                    Ok(hit) => touched |= hit,
                    Err(m) => return Ok(Err(m)),
                }
            }
            cost = cost.saturating_sub(before).saturating_add(t.intervals());
            budget.check(cost).map_err(RegionStop::TooLarge)?;
            if touched {
                let r = RegionRect::of_tile(&t.grid);
                self.changed = Some(self.changed.map_or(r, |c| c.union(r)));
            }
        }
        Ok(Ok(()))
    }
}

/// The bytes [`RegionLog::memory_bytes`] counts per cell of a kept tile and per interval of
/// its columns ([`RegionBudget`]'s sizes).
const TILE_CELL_BYTES: usize = 48;
const INTERVAL_BYTES: usize = 16;

impl RegionLog {
    /// The bytes the log holds: its entries (the moves logged), the tile references that file
    /// them, and the tiles kept between calls of [`RegionLog::stock`], each tile's cells at
    /// [`TILE_CELL_BYTES`] and each interval at [`INTERVAL_BYTES`], as [`RegionBudget`] counts
    /// them against [`crate::MAX_SNAPSHOT_CELLS`].
    pub(crate) fn memory_bytes(&self) -> usize {
        let log = self
            .entries
            .len()
            .saturating_mul(std::mem::size_of::<Entry>())
            .saturating_add(self.tile_refs.saturating_mul(std::mem::size_of::<usize>()));
        let tiles = self.cache.as_ref().map_or(0usize, |c| {
            c.tiles
                .values()
                .map(|t| {
                    (TILE * TILE)
                        .saturating_mul(TILE_CELL_BYTES)
                        .saturating_add(
                            usize::try_from(t.intervals())
                                .unwrap_or(usize::MAX)
                                .saturating_mul(INTERVAL_BYTES),
                        )
                })
                .fold(0usize, usize::saturating_add)
        });
        log.saturating_add(tiles)
    }

    /// The region's stock after the moves logged so far (`None` when no thread mill has cut):
    /// bit for bit a replay of every tile from the start, as the judgement replays them, from
    /// the tiles kept since the last call, stepped by the moves logged since (simulation
    /// playback and snapshots). The stock is held
    /// to `budget` and the kept tiles to a [`RegionBudget`] of their own; past either it stops
    /// with [`RegionStop::TooLarge`] and drops the tiles.
    pub(crate) fn stock(
        &mut self,
        stock: &StockShape,
        cancel: &pathcraft_geom::Cancel,
        budget: &mut RegionBudget,
    ) -> Result<Option<RegionStock>, RegionStop> {
        if !self.active() {
            return Ok(None);
        }
        if let Some(why) = &self.overflow {
            self.cache = None;
            return Ok(Some(RegionStock::failed(self.cell, why.clone())));
        }
        let bottom = stock_bottom(stock);
        let mut cache = self.cache.take().map(|b| *b).unwrap_or_default();
        let synced = cache.sync(self, stock, bottom, cancel);
        let out = match synced {
            Err(RegionStop::TooLarge(m)) => {
                self.cache = None;
                return Err(RegionStop::TooLarge(m));
            }
            Err(c) => {
                // A cancelled sync may stop inside an entry (a mill move checks the token at
                // every row) after counting it applied, so its tiles are no replay prefix: drop
                // them. The next call replays every tile, and its changed rectangle covers them.
                self.cache = None;
                return Err(c);
            }
            Ok(Err(m)) => RegionStock::failed(self.cell, m),
            Ok(Ok(())) => match RegionStock::of_tiles(
                self,
                bottom,
                self.region.iter().filter_map(|k| cache.tiles.get(k)),
                budget,
            ) {
                Ok(r) => r,
                Err(m) => {
                    self.cache = Some(Box::new(cache));
                    return Err(RegionStop::TooLarge(m));
                }
            },
        };
        self.cache = Some(Box::new(cache));
        Ok(Some(out))
    }

    /// The smallest rectangle of the region's cells holding every column [`RegionLog::stock`]
    /// may have changed since this was last called; then it forgets them.
    pub fn take_changed(&mut self) -> Option<RegionRect> {
        self.cache.as_mut().and_then(|c| c.changed.take())
    }

    /// The smallest rectangle holding every tile of the region; `None` when it has none.
    pub(crate) fn rect(&self) -> Option<RegionRect> {
        let n = TILE as i64;
        self.region
            .iter()
            .map(|&(tx, ty)| RegionRect {
                i0: tx.saturating_mul(n),
                j0: ty.saturating_mul(n),
                i1: tx.saturating_mul(n).saturating_add(n),
                j1: ty.saturating_mul(n).saturating_add(n),
            })
            .reduce(RegionRect::union)
    }

    /// Adds `r` to the rectangle [`RegionLog::take_changed`] reports next (a playback that
    /// puts back an earlier run reports the columns that went back).
    pub(crate) fn mark_changed(&mut self, r: RegionRect) {
        let c = self.cache.get_or_insert_with(Box::default);
        c.changed = Some(c.changed.map_or(r, |c| c.union(r)));
    }
}

/// The judgement of the region's columns (module docs, "The judgement, per column"), as it
/// watches the replay.
struct Judge<'a> {
    threads: &'a [ThreadSpec],
    bvh: &'a Bvh,
    gouge_tol: f64,
    leftover_tol: f64,
    allowance: f64,
    noise: f64,
    stock_bottom: f64,
    stock_top: f64,
    max_intervals: usize,
    reach: &'a [Option<Achievable>],
    runout: &'a [[bool; 2]],
    uncovered: &'a Uncovered,
    budget: &'a Cell<u64>,
    cell: f64,
    out: &'a mut RegionResult,
    /// The covered columns: neither leftover nor gouged (on any ray).
    good: u64,
    /// Per column of the tile, the part's material along it, computed once when first needed.
    parts: Vec<Option<Vec<(f64, f64)>>>,
    /// Per column of the tile, whether a gouge was found in it (it is then not covered).
    gouged: Vec<bool>,
    i0: i64,
    j0: i64,
}

impl Judge<'_> {
    fn part(&self, k: usize) -> &[(f64, f64)] {
        self.parts.get(k).and_then(|p| p.as_deref()).unwrap_or(&[])
    }

    fn gouged(&self, k: usize) -> bool {
        self.gouged.get(k).copied().unwrap_or(false)
    }

    fn set_gouged(&mut self, k: usize, g: bool) {
        if g && let Some(f) = self.gouged.get_mut(k) {
            *f = true;
        }
    }
}

impl Watch for Judge<'_> {
    fn start_tile(&mut self, grid: &Grid) {
        self.parts = vec![None; TILE * TILE];
        self.gouged = vec![false; TILE * TILE];
        self.i0 = grid.i0;
        self.j0 = grid.j0;
    }

    fn wants_neck(&self) -> bool {
        true
    }

    /// An overlap of 0 is a finding only under a negative noise: `neck` and `tooth` compare
    /// it with `noise`, and everything else they do starts from the material the span meets.
    fn idle_off_material(&self) -> bool {
        self.noise >= 0.0
    }

    fn column(&mut self, k: usize, x: f64, y: f64) -> Result<(), String> {
        // Already computed: nothing to do (and no copy of it to make).
        if matches!(self.parts.get(k), Some(Some(_))) {
            return Ok(());
        }
        cached_part(
            &mut self.parts,
            k,
            self.threads,
            self.bvh,
            x,
            y,
            (self.stock_bottom, self.stock_top),
            self.max_intervals,
        )
        .map(|_| ())
    }

    fn cap(&mut self, k: usize, col: &Column, h: f64, htag: u32, x: f64, y: f64) {
        let removed = intersect(&col.iv, h, f64::INFINITY);
        let already = self.gouged(k);
        let mut gouges = std::mem::take(&mut self.out.gouges);
        let g = htag != 0
            && !removed.is_empty()
            && gouge_check(
                &removed,
                x,
                y,
                self.part(k),
                self.threads,
                self.bvh,
                self.gouge_tol,
                htag,
                &mut gouges,
                self.budget,
                already,
            );
        self.out.gouges = gouges;
        self.out.removed_mm3 +=
            self.cell * self.cell * removed.iter().map(|(a, b)| b - a).sum::<f64>();
        self.set_gouged(k, g);
    }

    fn neck(&mut self, k: usize, p: NeckPiece<'_>, x: f64, y: f64) {
        let met = intersect(&p.col.iv, p.lo, p.hi);
        let already = self.gouged(k);
        let mut map = std::mem::take(if p.name == "neck" {
            &mut self.out.neck_gouges
        } else {
            &mut self.out.shank_gouges
        });
        let g = gouge_check(
            &met,
            x,
            y,
            self.part(k),
            self.threads,
            self.bvh,
            self.gouge_tol,
            p.tag,
            &mut map,
            self.budget,
            already,
        );
        if p.name == "neck" {
            self.out.neck_gouges = map;
        } else {
            self.out.shank_gouges = map;
        }
        self.set_gouged(k, g);
        let ov = p.col.overlap(p.lo, p.hi);
        if ov > self.noise {
            let e = self
                .out
                .contacts
                .entry(p.tag)
                .or_insert((p.name, 0.0, [x, y, p.lo]));
            if ov > e.1 {
                *e = (p.name, ov, [x, y, p.lo]);
            }
        }
    }

    fn tooth(
        &mut self,
        k: usize,
        col: &Column,
        (lo, hi): (f64, f64),
        m: &MillStep,
        x: f64,
        y: f64,
    ) {
        let c = self.cell;
        let ov = col.overlap(lo, hi);
        // Every removal counts toward the volume and is judged for a gouge; the ramp and
        // spindle findings wait for more than the height noise (a split groove leaves the next
        // helix a sliver).
        self.out.removed_mm3 += total_overlap(col, lo, hi) * c * c;
        if ov > self.noise {
            if m.descent > 0.0 && m.descent > m.max_ramp {
                self.out
                    .ramps
                    .entry(m.tag)
                    .or_insert((m.descent, m.max_ramp, [x, y, lo]));
            }
            if !m.spindle_on {
                let e = self
                    .out
                    .spindle_off
                    .entry(m.tag)
                    .or_insert((0.0, [x, y, lo]));
                e.0 = e.0.max(ov);
            }
        }
        // A gouge this move makes: removed part material.
        let removed = intersect(&col.iv, lo, hi);
        let already = self.gouged(k);
        let mut gouges = std::mem::take(&mut self.out.gouges);
        let g = gouge_check(
            &removed,
            x,
            y,
            self.part(k),
            self.threads,
            self.bvh,
            self.gouge_tol,
            m.tag,
            &mut gouges,
            self.budget,
            already,
        );
        self.out.gouges = gouges;
        self.set_gouged(k, g);
    }

    fn finish(&mut self, k: usize, i: usize, col: &Column, j: usize, x: f64, y: f64) {
        let c = self.cell;
        self.out.columns += 1;
        let zt = col.iv.last().map_or(self.stock_bottom, |v| v.1);
        // Stock in a runout band is excused (D103): the band is not searched.
        let outside = difference(
            &difference(&col.iv, self.part(k)),
            &runout_bands(self.threads, self.runout, x, y),
        );
        let mut worst: f64 = 0.0;
        let mut at = [x, y, zt];
        // Each column is decided against the leftover limit itself (its area counts); past
        // it, only a worse value within the column matters.
        let floor = self.allowance + self.leftover_tol;
        let global = self.out.leftover.map_or(0.0, |(w, _)| w + self.allowance);
        for &(lo, hi) in &outside {
            let thr = if worst > floor {
                worst.max(global)
            } else {
                floor
            };
            let (d, zz) = max_distance(lo, hi, thr, 1.0, self.budget, &|zz| {
                leftover_distance(self.threads, self.reach, self.bvh, [x, y, zz])
            });
            if d > worst {
                worst = d;
                at = [x, y, zz];
            }
        }
        let excess = worst - self.allowance;
        if excess > self.leftover_tol {
            self.out.leftover_area_mm2 += c * c;
            if self.out.leftover.is_none_or(|(w, _)| excess > w) {
                self.out.leftover = Some((excess, at));
            }
        } else if !self.gouged(k) && !self.uncovered.holds(self.i0 + i as i64, self.j0 + j as i64) {
            self.good += 1;
        }
    }
}

/// An outer bound of what one piece's sweep along one move can reach, to tell without the
/// sweep that it meets no material of a column. Leaving such a sweep out changes nothing: a
/// span that meets no material removes nothing, and a watcher that is
/// [`Watch::idle_off_material`] does nothing for it. A posted program without arcs makes a
/// helix a run of short lines, each of which reaches only a few of the columns near it (#285).
///
/// * **Heights.** [`sweep`]'s intervals lie between the lowest tip height plus the piece's
///   lowest point and the highest tip height plus its highest point: an end is a surface
///   height at a tool position, or on a crest arc a certified bound at most
///   [`crate::thread::ARC_EPS`] beyond one. [`REACH_SLACK`] covers that and the rounding.
/// * **In XY, on a line.** [`line_intervals`] gives no interval when the column is farther
///   from the segment than the piece's radius: it asks `ρ(t) ≤ R` at its candidates and
///   between them, and `ρ(t)` is at least the distance to the segment, give or take rounding
///   far below [`REACH_REL`] of the lengths involved.
///
/// There is a `Reach` only where [`sweep`] cannot fail (finite numbers, a helix of at most
/// [`crate::thread::MAX_TURNS`] turns): an error is never left out.
#[derive(Debug, Clone, Copy)]
struct Reach {
    /// The heights the piece can reach over the move.
    z: (f64, f64),
    /// A line move's ends in XY and the piece's radius.
    line: Option<([f64; 2], [f64; 2], f64)>,
}

/// The slack of [`Reach`]'s heights (mm), plus [`REACH_REL`] of their size.
const REACH_SLACK: f64 = 1.0e-6;

/// The relative slack of [`Reach`].
const REACH_REL: f64 = 1.0e-9;

impl Reach {
    fn new(piece: &Piece, path: &MillPath) -> Option<Reach> {
        let hs = || piece.bot.iter().chain(&piece.top).map(|p| p.1);
        let rs = || piece.bot.iter().chain(&piece.top).map(|p| p.0);
        let r = piece.radius();
        if piece.bot.is_empty() || !hs().chain(rs()).all(f64::is_finite) {
            return None;
        }
        let (mut lo, mut hi) = hs().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| {
            (lo.min(h), hi.max(h))
        });
        if let Some(c) = piece.crest {
            if !(c.h_c.is_finite() && c.r.is_finite() && c.r >= 0.0) {
                return None;
            }
            lo = lo.min(c.h_c - c.r);
            hi = hi.max(c.h_c + c.r);
        }
        let (z0, z1, line) = match *path {
            MillPath::Line(a, b) => {
                if !a.iter().chain(&b).all(|v| v.is_finite()) {
                    return None;
                }
                (a[2], b[2], Some(([a[0], a[1]], [b[0], b[1]], r)))
            }
            MillPath::Helix(h, _) => {
                let fin = [h.cx, h.cy, h.e, h.alpha0, h.sweep, h.z0, h.k];
                let turns = h.sweep.abs() / TAU;
                if !fin.iter().all(|v| v.is_finite())
                    || h.e < 0.0
                    || turns > crate::thread::MAX_TURNS
                {
                    return None;
                }
                (h.z0, h.z0 + h.k * h.sweep.abs(), None)
            }
        };
        let (zl, zh) = (z0.min(z1) + lo, z0.max(z1) + hi);
        let slack = REACH_SLACK + REACH_REL * (z0.abs().max(z1.abs()) + lo.abs().max(hi.abs()));
        let z = (zl - slack, zh + slack);
        (z.0.is_finite() && !z.1.is_nan()).then_some(Reach { z, line })
    }

    /// Whether the sweep surely meets no material of `col`, the column at `(x, y)`.
    fn misses(&self, col: &Column, x: f64, y: f64) -> bool {
        if !(x.is_finite() && y.is_finite()) {
            return false;
        }
        if col
            .iv
            .iter()
            .all(|&(lo, hi)| hi <= self.z.0 || lo >= self.z.1)
        {
            return true;
        }
        let Some((a, b, r)) = self.line else {
            return false;
        };
        let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
        let (wx, wy) = (a[0] - x, a[1] - y);
        let uu = ux * ux + uy * uy;
        let t = if uu > 0.0 {
            (-(wx * ux + wy * uy) / uu).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dy) = (wx + t * ux, wy + t * uy);
        let size = ux.abs() + uy.abs() + wx.abs() + wy.abs();
        dx * dx + dy * dy > r * r + REACH_REL * (size * size + r * r)
    }
}

/// The intervals a piece on `path` removes from the column at `(x, y)`; an error is the
/// region's `unsupported`, never "nothing removed".
fn sweep(piece: &Piece, path: &MillPath, x: f64, y: f64) -> Result<Vec<(f64, f64)>, String> {
    match *path {
        MillPath::Line(a, b) => line_intervals(piece, a, b, x, y),
        MillPath::Helix(h, _) => helix_intervals(piece, &h, x, y),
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

/// The part's material along the column, within `[z0, z1]`; an error where a thread's wall
/// crosses the column more than `max` times.
#[allow(clippy::too_many_arguments)]
fn part_material(
    threads: &[ThreadSpec],
    bvh: &Bvh,
    x: f64,
    y: f64,
    z0: f64,
    z1: f64,
    max: usize,
) -> Result<Vec<(f64, f64)>, String> {
    let mesh = bvh.column_material(x, y, z0, z1);
    let mut out = mesh;
    for t in threads {
        let (r, _, _) = t.cylindrical([x, y, 0.0]);
        let (ring_lo, ring_hi) = t.ring_radii();
        if r < ring_lo || r > ring_hi {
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
        iv.extend(thread_material(t, x, y, lo, hi, max)?);
        iv.sort_by(|a, b| a.0.total_cmp(&b.0));
        out = iv;
    }
    Ok(out)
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
pub(crate) fn gouge_distance(threads: &[ThreadSpec], bvh: &Bvh, p: [f64; 3]) -> f64 {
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

/// The distance from leftover stock to the part's surface, never overstated: where a thread
/// decides, 0 on the target's material side (stock between the target and the wall is the root
/// a program may leave at basic, D116 (c)), else the distance in its axial half-plane times
/// `cos λ`, to the achievable surface where the thread mills' teeth leave a part of the groove
/// they cannot reach (0 in that part, [`crate::thread_achievable`]) and to the target
/// otherwise; the mesh's elsewhere (and never more than the mesh's, whose surface outside the
/// thread is real).
fn leftover_distance(
    threads: &[ThreadSpec],
    reach: &[Option<Achievable>],
    bvh: &Bvh,
    p: [f64; 3],
) -> f64 {
    let mesh = bvh.distance(Vec3::new(p[0], p[1], p[2]));
    let Some((i, t)) = threads.iter().enumerate().find(|(_, t)| t.decides(p)) else {
        return mesh;
    };
    if t.is_target_material(p) {
        return 0.0;
    }
    let axial = match reach.get(i).and_then(Option::as_ref) {
        Some(a) => {
            let (r, th, z) = t.cylindrical(p);
            a.leftover(r, t.phase(th, z))
        }
        None => t.target_axial_distance(p),
    };
    (axial * m::cos(t.max_lead_angle())).min(mesh)
}

/// The angles at which [`runout_ends`] probes the material beyond a thread's end.
const RUNOUT_PROBES: u32 = 16;

/// Which of a thread's ends, `[bottom, top]`, lie inside material (D103): an end whose ring
/// (the middle radius between minor and major) a quarter pitch beyond it is the mesh's
/// material at every one of [`RUNOUT_PROBES`] angles: the bottom of a blind thread, or a
/// top below the part's top. A disc tooth cannot finish the groove there without cutting past
/// the end. Where any probe is in air (the thread runs out of the part, or into a recess or a
/// chamfer) the end has no band.
fn runout_ends(t: &ThreadSpec, bvh: &Bvh) -> [bool; 2] {
    let r = 0.25 * (t.minor_d() + t.major_d);
    let beyond = 0.25 * t.pitch;
    let probe = |z: f64| {
        (0..RUNOUT_PROBES).all(|k| {
            let th = std::f64::consts::TAU * f64::from(k) / f64::from(RUNOUT_PROBES);
            bvh.inside(Vec3::new(
                t.axis_point[0] + r * m::cos(th),
                t.axis_point[1] + r * m::sin(th),
                z,
            ))
        })
    };
    [probe(t.z_lo - beyond), probe(t.z_hi + beyond)]
}

/// The runout bands (D103) along the column at `(x, y)`: for each thread whose ring holds the
/// column, one pitch from each of its ends inside material ([`runout_ends`]) into the thread.
/// The thread decides the whole band there, so all stock in it is stock in the groove, which
/// a disc tooth cannot finish without cutting past the end; the leftover search leaves it out.
/// Gouges are judged in the band as everywhere.
fn runout_bands(threads: &[ThreadSpec], ends: &[[bool; 2]], x: f64, y: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for (t, e) in threads.iter().zip(ends) {
        let (r, _, _) = t.cylindrical([x, y, 0.0]);
        let (ring_lo, ring_hi) = t.ring_radii();
        if !(ring_lo..=ring_hi).contains(&r) {
            continue;
        }
        if e[0] {
            out.push((t.z_lo, (t.z_lo + t.pitch).min(t.z_hi)));
        }
        if e[1] {
            out.push(((t.z_hi - t.pitch).max(t.z_lo), t.z_hi));
        }
    }
    out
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
        if budget.get() == 0 {
            break;
        }
        if steps > MAX_STEPS {
            // Undecided: the search ends without a certain answer, so the caller must not take
            // the best value so far as one. An empty budget is what every caller reports as
            // `unsupported`.
            budget.set(0);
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
    already: bool,
) -> bool {
    let mut found = false;
    for &(lo, hi) in removed {
        for (a, b) in intersect(part, lo, hi) {
            // A column not yet known to be gouged is decided against `tol` itself, so the
            // coverage counts it; past that, only a deeper gouge than the move's deepest so far
            // changes the report.
            let thr = if already || found {
                gouges.get(&tag).map_or(tol, |g| g.0.max(tol))
            } else {
                tol
            };
            let (d, zz) = max_distance(a, b, thr, 1.0, budget, &|zz| {
                gouge_distance(threads, bvh, [x, y, zz])
            });
            if d > tol {
                found = true;
                let e = gouges.entry(tag).or_insert((0.0, [x, y, zz]));
                if d > e.0 {
                    *e = (d, [x, y, zz]);
                }
            }
        }
    }
    found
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
    (z0, z1): (f64, f64),
    max: usize,
) -> Result<Vec<(f64, f64)>, String> {
    match parts.get_mut(k) {
        Some(Some(v)) => Ok(v.clone()),
        Some(slot) => {
            let v = part_material(threads, bvh, x, y, z0, z1, max)?;
            *slot = Some(v.clone());
            Ok(v)
        }
        None => part_material(threads, bvh, x, y, z0, z1, max),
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
        let (r1, r2) = th.ring_radii();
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

/// How a horizontal ray stage ends early: cancelled (passed on as such) or unable to judge (the
/// region's `unsupported`).
enum RayStop {
    Cancelled(pathcraft_geom::Cancelled),
    Unsupported(String),
}

/// How far a piece split at a ring edge ends short of it, so that each piece's end is
/// evaluated on its own side of the edge (where `decides` would put the edge point itself on
/// one side only). The depth is Lipschitz within a piece, so the `2·EDGE_GAP` left out changes
/// a depth by at most `L·EDGE_GAP`, far inside `DIST_EPS`.
const EDGE_GAP: f64 = 1e-9;

/// `[u, v]` split at the cut points inside it, each piece ending [`EDGE_GAP`] short of a cut.
fn split_at(u: f64, v: f64, cuts: &[f64]) -> Vec<(f64, f64)> {
    let mut at: Vec<f64> = cuts
        .iter()
        .copied()
        .filter(|&t| u + EDGE_GAP < t && t < v - EDGE_GAP)
        .collect();
    at.sort_by(f64::total_cmp);
    let mut out = Vec::with_capacity(at.len() + 1);
    let mut from = u;
    for t in at {
        if t - EDGE_GAP > from {
            out.push((from, t - EDGE_GAP));
        }
        from = t + EDGE_GAP;
    }
    if v >= from {
        out.push((from, v));
    }
    out
}

/// More runs of uncovered cells than this make the region `unsupported`.
const MAX_UNCOVERED_RUNS: usize = 1 << 22;

/// The columns the X and Y rays found gouged, as runs of cell indices per ray row: X rays by
/// their row `j` (runs of `i`), Y rays by their column `i` (runs of `j`); each run is kept as
/// its first index mapped to its last.
#[derive(Debug, Default)]
struct Uncovered {
    rows: [BTreeMap<i64, BTreeMap<i64, i64>>; 2],
    runs: usize,
}

impl Uncovered {
    /// Adds a ray's cells.
    fn add(&mut self, axis: usize, row: i64, cells: &[i64]) -> Result<(), String> {
        let Some(rows) = self.rows.get_mut(axis) else {
            return Ok(());
        };
        for &i in cells {
            let runs = rows.entry(row).or_default();
            let before = runs.range(..=i).next_back().map(|(&lo, &hi)| (lo, hi));
            if before.is_some_and(|(_, hi)| hi >= i) {
                continue;
            }
            let after = runs.remove(&(i.saturating_add(1)));
            let (lo, hi) = match before {
                Some((lo, hi)) if hi.saturating_add(1) == i => (lo, after.unwrap_or(i)),
                _ => {
                    self.runs += 1;
                    (i, after.unwrap_or(i))
                }
            };
            if after.is_some() {
                self.runs = self.runs.saturating_sub(1);
            }
            runs.insert(lo, hi);
            if self.runs > MAX_UNCOVERED_RUNS {
                return Err(format!(
                    "the thread region's horizontal rays found more than {MAX_UNCOVERED_RUNS} runs of gouged columns"
                ));
            }
        }
        Ok(())
    }

    /// Whether a ray found the column `(i, j)` gouged.
    fn holds(&self, i: i64, j: i64) -> bool {
        let has = |axis: usize, row: i64, k: i64| {
            self.rows
                .get(axis)
                .and_then(|r| r.get(&row))
                .and_then(|runs| runs.range(..=k).next_back())
                .is_some_and(|(_, &hi)| hi >= k)
        };
        has(0, j, i) || has(1, i, j)
    }
}

/// What one horizontal ray found, merged in ray order by [`RegionLog::horizontal`].
#[derive(Debug, Default)]
struct RayOut {
    gouges: Vec<(u32, f64, [f64; 3])>,
    ramps: Vec<(u32, f64, f64, [f64; 3])>,
    spindle_off: Vec<(u32, f64, [f64; 3])>,
    /// The cells along the ray (by index `⌊t / cell⌋`) where a removed stretch lies deeper
    /// than the gouge limit: their columns are not covered.
    uncovered: Vec<i64>,
    error: Option<String>,
    exhausted: bool,
}

/// One horizontal ray at `(axis, across, z)` over `[lo, hi]` along it: its stock where the X
/// and Y rays see what the Z columns cannot, every move in order, and its findings.
#[allow(clippy::too_many_arguments)]
fn ray_judge(
    log: &RegionLog,
    boxes: &[Option<[f64; 6]>],
    (axis, a, z): (usize, f64, f64),
    (lo, hi): (f64, f64),
    in_stock: bool,
    (min, max): (Vec3, Vec3),
    bvh: &Bvh,
    threads: &[ThreadSpec],
    (gouge_tol, noise): (f64, f64),
    budget: &Cell<u64>,
) -> RayOut {
    let mut out = RayOut::default();
    if !in_stock || hi <= lo || z < min.z || z > max.z {
        return out;
    }
    let point = |t: f64| if axis == 0 { [t, a, z] } else { [a, t, z] };
    // The stock where it matters (oracle.md §2c item 5): the mesh's material outside the
    // rings, and bands two cells wide on the minor and major cylinders.
    let (plo, phi) = if axis == 0 {
        (min.x, max.x)
    } else {
        (min.y, max.y)
    };
    let p = if axis == 0 { [0.0, a, z] } else { [a, 0.0, z] };
    let part = bvh.line_material(axis, p, plo - 1.0, phi + 1.0);
    let mut may = part.clone();
    for (u, v) in ring_spans(threads, axis, a, z, None) {
        cut_ray(&mut may, u, v);
    }
    may.extend(ring_spans(threads, axis, a, z, Some(2.0 * log.cell)));
    let may = merge(may);
    let mut ray: Vec<(f64, f64)> = may
        .iter()
        .flat_map(|&(u, v)| intersect(&[(lo, hi)], u, v))
        .collect();
    if ray.is_empty() {
        return out;
    }
    let lip = threads.iter().fold(1.0f64, |l, th| {
        let c_across = if axis == 0 {
            th.axis_point[1]
        } else {
            th.axis_point[0]
        };
        let d = (a - c_across).abs().max(1e-3);
        let q = th.pitch / (TAU * d);
        l.max((1.0 + q * q).sqrt())
    });
    // The ring radii along the ray: the part's material changes its source there (thread or
    // mesh), so a search never spans one.
    // At every height: beyond the thread's Z range the wall bound of `gouge_distance` still
    // changes form at the radii (whether the range's end point is air in the ring).
    let edges: Vec<f64> = threads
        .iter()
        .flat_map(|th| ring_spans(std::slice::from_ref(th), axis, a, th.z_lo, None))
        .flat_map(|(u, v)| [u, v])
        .collect();
    let c = log.cell;
    for (e, b) in log.entries.iter().zip(boxes) {
        if ray.is_empty() {
            break;
        }
        let Some([bx0, bx1, by0, by1, bz0, bz1]) = *b else {
            continue;
        };
        let (alo, ahi, llo, lhi) = if axis == 0 {
            (by0, by1, bx0, bx1)
        } else {
            (bx0, bx1, by0, by1)
        };
        if a < alo || a > ahi || z < bz0 || z > bz1 || lhi < lo || llo > hi {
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
                // A necked tool sweeps its flutes and its shank (#41).
                for (u, v) in crate::tridexel::tool_chords(&shape, va, vb, a, z) {
                    cut_ray(&mut ray, u, v);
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
                let Some(sh) = log.mills.get(&tool) else {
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
                    let swept = match x_ray_intervals_in(&tooth, &tp, a, z, &ray) {
                        Ok(s) => s,
                        Err(m) => {
                            out.error = Some(m);
                            return out;
                        }
                    };
                    for (u, v) in swept {
                        let removed = intersect(&ray, u, v);
                        if removed.is_empty() {
                            continue;
                        }
                        cut_ray(&mut ray, u, v);
                        let ov = removed.iter().map(|r| r.1 - r.0).fold(0.0, f64::max);
                        let at = point(removed.first().map_or(u, |r| r.0));
                        if ov > noise {
                            if descent > 0.0 && descent > max_ramp {
                                out.ramps.push((tag, descent, max_ramp, at));
                            }
                            if !spindle_on {
                                out.spindle_off.push((tag, ov, at));
                            }
                        }
                        let depth = |t: f64| {
                            let p = point(t);
                            if is_part(threads, &part, p, t) {
                                gouge_distance(threads, bvh, p)
                            } else {
                                0.0
                            }
                        };
                        for &(ru, rv) in &removed {
                            // Each side of a ring edge is decided against the limit itself, as
                            // the Z columns are; a gouge then uncovers every cell in which it
                            // passes the limit.
                            for (su, sv) in split_at(ru, rv, &edges) {
                                let (d, t) = max_distance(su, sv, gouge_tol, lip, budget, &depth);
                                if d <= gouge_tol {
                                    continue;
                                }
                                out.gouges.push((tag, d, point(t)));
                                let (i0, i1) = ((su / c).floor() as i64, (sv / c).floor() as i64);
                                for i in i0..=i1 {
                                    let (u, v) = (su.max(i as f64 * c), sv.min((i + 1) as f64 * c));
                                    if v >= u
                                        && out.uncovered.last() != Some(&i)
                                        && max_distance(u, v, gouge_tol, lip, budget, &depth).0
                                            > gouge_tol
                                    {
                                        out.uncovered.push(i);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out.exhausted = budget.get() == 0;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Set by a test to have the replay make every sweep, as it did before it left out
        /// those that cannot meet material ([`Reach`]).
        pub(super) static EVERY_SWEEP: Cell<bool> = const { Cell::new(false) };
    }

    /// A closed box `[0, 20]² × [z0, z1]`, outward-facing.
    fn slab(z0: f64, z1: f64) -> Bvh {
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let verts = vec![
            v(0.0, 0.0, z0),
            v(20.0, 0.0, z0),
            v(20.0, 20.0, z0),
            v(0.0, 20.0, z0),
            v(0.0, 0.0, z1),
            v(20.0, 0.0, z1),
            v(20.0, 20.0, z1),
            v(0.0, 20.0, z1),
        ];
        let tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        Bvh::new(&pathcraft_mesh::Mesh::new(verts, tris).expect("a valid mesh"))
    }

    fn m6_mill(crest_flat: Option<f64>, crest_r: Option<f64>) -> MillShape {
        crate::thread::MillData {
            d: 3.2,
            form_angle: 60.0,
            crest_flat,
            crest_r,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 4.0,
            shank_d: 6.0,
        }
        .shape()
        .expect("a valid mill")
    }

    /// A small deterministic generator (no dependency, the same numbers on every platform).
    struct Lcg(u64);

    impl Lcg {
        fn unit(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, a: f64, b: f64) -> f64 {
            a + (b - a) * self.unit()
        }
    }

    /// #285: a sweep [`Reach::misses`] leaves out meets no material of the column: over random
    /// lines and helices, columns and pieces (a flat and a round crest's tooth, the neck, a
    /// shank), a missed sweep's intervals overlap none of the column's by any length, so
    /// nothing is removed and no overlap is found. A missed line by its distance alone has no
    /// interval at all. The test is not vacuous: sweeps are missed by height, missed by
    /// distance, and made.
    #[test]
    fn a_sweep_the_reach_misses_meets_no_material() {
        let mut g = Lcg(285);
        let mut pieces: Vec<Piece> = Vec::new();
        for shape in [m6_mill(Some(0.125), None), m6_mill(None, Some(0.1))] {
            pieces.extend(shape.teeth.iter().cloned());
            pieces.push(shape.neck.grown_radial(0.01));
            pieces.push(Piece {
                bot: vec![(0.0, shape.neck_top), (shape.shank_radius, shape.neck_top)],
                top: vec![(0.0, 1e6), (shape.shank_radius, 1e6)],
                crest: None,
            });
        }
        let (mut by_height, mut by_distance, mut made) = (0u32, 0u32, 0u32);
        for n in 0..60_000 {
            let piece = &pieces[n % pieces.len()];
            let a = [g.range(-1.0, 1.0), g.range(-1.0, 1.0), g.range(-6.0, 0.0)];
            let path = if n % 3 == 0 {
                MillPath::Helix(
                    Helix {
                        cx: a[0],
                        cy: a[1],
                        e: g.range(0.0, 2.0),
                        alpha0: g.range(-4.0, 4.0),
                        sweep: g.range(-14.0, 14.0),
                        z0: a[2],
                        k: g.range(-0.3, 0.3),
                    },
                    0.0,
                )
            } else {
                // Short chords, long lines and plunges.
                let len = if n % 2 == 0 { 0.2 } else { 3.0 };
                let b = [
                    a[0] + g.range(-len, len),
                    a[1] + g.range(-len, len),
                    a[2] + g.range(-1.0, 1.0),
                ];
                MillPath::Line(a, b)
            };
            let (x, y) = (g.range(-5.0, 5.0), g.range(-5.0, 5.0));
            // A column of one to three stretches of material.
            let mut col = Column::full(-10.0, g.range(-9.0, 6.0));
            for _ in 0..n % 3 {
                let z = g.range(-10.0, 6.0);
                col.cut(z, z + g.range(0.0, 2.0));
            }
            let reach = Reach::new(piece, &path).expect("finite numbers");
            let swept = sweep(piece, &path, x, y).expect("finite numbers");
            if !reach.misses(&col, x, y) {
                made += 1;
                continue;
            }
            for &(lo, hi) in &swept {
                assert_eq!(col.overlap(lo, hi), 0.0, "{n}: {path:?} at ({x}, {y})");
                assert!(intersect(&col.iv, lo, hi).is_empty(), "{n}");
                let mut cut = col.clone();
                cut.cut(lo, hi);
                assert_eq!(cut, col, "{n}");
            }
            let clear = col
                .iv
                .iter()
                .all(|&(lo, hi)| hi <= reach.z.0 || lo >= reach.z.1);
            if clear {
                by_height += 1;
            } else {
                by_distance += 1;
                assert!(swept.is_empty(), "{n}: {path:?} at ({x}, {y})");
            }
        }
        assert!(by_height > 1000 && by_distance > 1000 && made > 1000);
    }

    /// The reach is an outer bound with little to spare: a column that ends just under the
    /// piece's lowest point over the move is missed, one that reaches just into it is not; a
    /// column just outside the piece's radius from a line is missed, one just inside is not.
    /// There is no reach, so no sweep is left out, where the sweep itself would fail.
    #[test]
    fn the_reach_is_tight_and_never_hides_an_error() {
        let shape = m6_mill(Some(0.125), None);
        let tooth = shape.teeth.first().expect("a tooth");
        let line = MillPath::Line([0.0, 0.0, -2.0], [0.1, 0.0, -1.9]);
        let reach = Reach::new(tooth, &line).expect("finite numbers");
        // The tooth's lowest point is its tip's height: the move's lowest tip is at −2.
        let under = Column::full(-10.0, -2.0 - 1e-5);
        let into = Column::full(-10.0, -2.0 + 0.3);
        assert!(reach.misses(&under, 1.0, 0.0));
        assert!(!reach.misses(&into, 1.0, 0.0));
        // A column that reaches 0.01 µm into what the tooth sweeps is not missed, and the
        // sweep removes that much of it.
        let swept = sweep(tooth, &line, 1.0, 0.0).expect("finite");
        let &[(lo, hi)] = swept.as_slice() else {
            panic!("one interval: {swept:?}");
        };
        let mut just = Column::full(-10.0, lo + 1e-5);
        assert!(!reach.misses(&just, 1.0, 0.0));
        assert!(just.overlap(lo, hi) > 0.0);
        just.cut(lo, hi);
        assert_eq!(just, Column::full(-10.0, lo));
        assert!(reach.misses(&Column::full(-10.0, reach.z.0), 1.0, 0.0));
        assert!(lo - reach.z.0 < 1.0, "{lo} against {}", reach.z.0);
        let r = tooth.radius();
        assert!(reach.misses(&into, 0.1 + r + 1e-6, 0.0));
        assert!(!reach.misses(&into, 0.1 + r - 1e-6, 0.0));
        assert!(
            sweep(tooth, &line, 0.1 + r + 1e-6, 0.0)
                .expect("finite")
                .is_empty()
        );
        assert!(
            !sweep(tooth, &line, 0.1 + r - 1e-6, 0.0)
                .expect("finite")
                .is_empty()
        );
        // Where the sweep fails there is no reach.
        let nan = MillPath::Line([0.0, 0.0, f64::NAN], [0.1, 0.0, -1.9]);
        assert!(sweep(tooth, &nan, 1.0, 0.0).is_err());
        assert!(Reach::new(tooth, &nan).is_none());
        let turns = MillPath::Helix(
            Helix {
                cx: 0.0,
                cy: 0.0,
                e: 1.0,
                alpha0: 0.0,
                sweep: TAU * 2.0 * crate::thread::MAX_TURNS,
                z0: 0.0,
                k: 0.0,
            },
            0.0,
        );
        assert!(sweep(tooth, &turns, 1.0, 0.0).is_err());
        assert!(Reach::new(tooth, &turns).is_none());
        // A column at a non-finite place is never missed.
        assert!(!reach.misses(&under, f64::NAN, 0.0));
    }

    /// #285: leaving out the sweeps that meet no material changes nothing. A program that
    /// mills an M6×1 thread as short chords (a controller without arcs) after a drilled bore,
    /// then gouges the wall with an arc, cuts with the spindle off and plunges past the
    /// tool's ramp limit: the judgement with every sweep made is field for field the
    /// judgement without the left-out ones (every float to its last bit: the volume is a sum
    /// in replay order), and so is the snapshot of the stock. The findings are there to
    /// compare.
    #[test]
    fn leaving_out_sweeps_that_meet_no_material_changes_nothing() {
        let build = || {
            let mut log = RegionLog::new(
                0.1,
                u64::MAX,
                256,
                BTreeMap::from([(2, m6_mill(Some(0.125), None))]),
            );
            // The bore: a flat drill of the minor diameter, pecked down the axis.
            let drill = CutterShape::Flat {
                radius: 2.46,
                flute_length: 20.0,
                shank_radius: 2.46,
            };
            log.record_convex(
                &drill,
                Vec3::new(10.0, 10.0, 1.0),
                Vec3::new(10.0, 10.0, -6.0),
                1,
            );
            // The thread from the bottom up, 24 chords a turn, 3 turns, at 1.4 mm from the axis.
            let at = |i: u32| {
                let a = TAU * f64::from(i) / 24.0;
                [
                    10.0 + 1.4 * m::cos(a),
                    10.0 + 1.4 * m::sin(a),
                    -4.0 + f64::from(i) / 24.0,
                ]
            };
            log.record_mill(2, MillPath::Line([10.0, 10.0, -4.0], at(0)), 10, true, 20.0);
            for i in 0..72 {
                log.record_mill(2, MillPath::Line(at(i), at(i + 1)), 11 + i, true, 20.0);
            }
            // An arc too far out (a gouge), a cut with the spindle off, a plunge into the wall.
            let h = Helix {
                cx: 10.0,
                cy: 10.0,
                e: 1.7,
                alpha0: 0.3,
                sweep: 1.0,
                z0: -1.0,
                k: 0.05,
            };
            log.record_mill(2, MillPath::Helix(h, 0.0), 200, true, 20.0);
            log.record_mill(
                2,
                MillPath::Line([8.6, 10.0, -1.5], [8.45, 10.0, -1.5]),
                201,
                false,
                20.0,
            );
            log.record_mill(
                2,
                MillPath::Line([10.0, 11.5, -1.0], [10.0, 11.7, -2.5]),
                202,
                true,
                20.0,
            );
            log
        };
        let stock = StockShape::Box {
            min: Vec3::new(0.0, 0.0, -10.0),
            max: Vec3::new(20.0, 20.0, 0.0),
        };
        let bvh = slab(-10.0, 0.0);
        let thread = ThreadSpec {
            crest_d: crate::thread::basic_crest_d(6.0, 1.0, crate::thread::ThreadKind::Internal),
            root_d: crate::thread::basic_root_d(6.0, 1.0, crate::thread::ThreadKind::Internal),
            axis_point: [10.0, 10.0, 0.0],
            axis_dir: [0.0, 0.0, 1.0],
            major_d: 6.0,
            pitch: 1.0,
            hand: crate::thread::Hand::Right,
            kind: crate::thread::ThreadKind::Internal,
            z_lo: -4.0,
            z_hi: 0.0,
            phase_z: 0.0,
        };
        let never = pathcraft_geom::Cancel::never();
        let run = |every: bool| {
            EVERY_SWEEP.set(every);
            let mut log = build();
            let out = log
                .judge_rays(&stock, &bvh, &[thread], 0.01, 0.01, 0.0, 0.0005, &never)
                .expect("not cancelled");
            let snap = log.stock(&stock, &never, &mut RegionBudget::new());
            EVERY_SWEEP.set(false);
            (out, format!("{snap:?}"))
        };
        let (all, all_stock) = run(true);
        let (fast, fast_stock) = run(false);
        assert_eq!(format!("{fast:?}"), format!("{all:?}"));
        assert_eq!(fast_stock, all_stock);
        assert_eq!(fast.unsupported, None);
        assert!(fast.removed_mm3 > 1.0, "{}", fast.removed_mm3);
        assert!(fast.gouges.contains_key(&200), "{:?}", fast.gouges);
        assert!(
            fast.spindle_off.contains_key(&201),
            "{:?}",
            fast.spindle_off
        );
        assert!(fast.ramps.contains_key(&202), "{:?}", fast.ramps);
        assert!(fast.good_columns > 0 && fast.good_columns < fast.columns);
    }

    /// The runout bands (D103) lie at a thread's ends inside material, one pitch into the
    /// thread, and only along columns in its ring: an M6×1 thread from −3 to −1 in a block from
    /// −10 to 0 has both; one up to the block's top has none there; one down to the block's
    /// bottom none at its bottom. The columns at the axis and outside the major radius have
    /// none.
    #[test]
    fn runout_bands_lie_at_the_ends_inside_material() {
        let t = ThreadSpec {
            crest_d: crate::thread::basic_crest_d(6.0, 1.0, crate::thread::ThreadKind::Internal),
            root_d: crate::thread::basic_root_d(6.0, 1.0, crate::thread::ThreadKind::Internal),
            axis_point: [10.0, 10.0, 0.0],
            axis_dir: [0.0, 0.0, 1.0],
            major_d: 6.0,
            pitch: 1.0,
            hand: crate::thread::Hand::Right,
            kind: crate::thread::ThreadKind::Internal,
            z_lo: -3.0,
            z_hi: -1.0,
            phase_z: 0.0,
        };
        let block = slab(-10.0, 0.0);
        assert_eq!(runout_ends(&t, &block), [true, true]);
        let ring = 10.0 + 0.25 * (t.minor_d() + t.major_d);
        assert_eq!(
            runout_bands(&[t], &[[true, true]], ring, 10.0),
            vec![(-3.0, -2.0), (-2.0, -1.0)]
        );
        assert!(runout_bands(&[t], &[[true, true]], 10.0, 10.0).is_empty());
        assert!(runout_bands(&[t], &[[true, true]], 13.01, 10.0).is_empty());
        let top = ThreadSpec { z_hi: 0.0, ..t };
        assert_eq!(runout_ends(&top, &block), [true, false]);
        let through = ThreadSpec { z_lo: -10.0, ..top };
        assert_eq!(runout_ends(&through, &block), [false, false]);
        // A thread shorter than a pitch: its bands stay within it.
        let short = ThreadSpec { z_lo: -1.5, ..t };
        assert_eq!(
            runout_bands(&[short], &[[true, true]], ring, 10.0),
            vec![(-1.5, -1.0), (-1.5, -1.0)]
        );
    }

    /// A search that needs more than `MAX_STEPS` bisections does not return its best value as
    /// an answer: it empties the budget, which the region reports as `unsupported`. Here the
    /// function is 0 over a stretch so long that the 1-Lipschitz bound cannot settle it.
    /// One X ray through a gouge that runs along it over several cells (review of #459): a
    /// tooth of crest radius 1.6 on an arc of radius 1.45 reaches x = 13.05, 0.05 mm into a slab
    /// from x = 13. The ray at the crest's height finds the gouge and names every cell along it
    /// in which the gouge passes the limit (x from 13.00 to 13.06: cells 650 to 652), not only
    /// the cell of its deepest point.
    #[test]
    fn a_ray_uncovers_every_cell_its_gouge_passes_the_limit_in() {
        let mill = crate::thread::MillData {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 15.0,
            shank_d: 4.0,
        };
        let mut log = RegionLog::new(
            0.02,
            u64::MAX,
            256,
            BTreeMap::from([(2, mill.shape().expect("a valid mill"))]),
        );
        let h = Helix {
            cx: 10.0,
            cy: 10.0,
            e: 1.45,
            alpha0: -0.3,
            sweep: 0.6,
            z0: -2.0,
            k: 0.0,
        };
        log.record_mill(2, MillPath::Helix(h, 0.0), 1, true, 90.0);
        // The slab x ∈ [13, 20], y ∈ [0, 20], z ∈ [−5, 0].
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let verts = vec![
            v(13.0, 0.0, -5.0),
            v(20.0, 0.0, -5.0),
            v(20.0, 20.0, -5.0),
            v(13.0, 20.0, -5.0),
            v(13.0, 0.0, 0.0),
            v(20.0, 0.0, 0.0),
            v(20.0, 20.0, 0.0),
            v(13.0, 20.0, 0.0),
        ];
        let tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let bvh = Bvh::new(&pathcraft_mesh::Mesh::new(verts, tris).expect("a valid mesh"));
        let all = f64::INFINITY;
        let boxes = [Some([-all, all, -all, all, -all, all])];
        let budget = Cell::new(RAY_EVALS);
        // The crest's middle lies 0.0625 + 0.6·tan 30° ≈ 0.409 mm above the tip.
        let out = ray_judge(
            &log,
            &boxes,
            (0, 10.01, -1.6),
            (0.0, 20.0),
            true,
            (Vec3::new(0.0, 0.0, -5.0), Vec3::new(20.0, 20.0, 0.0)),
            &bvh,
            &[],
            (0.01, 0.001),
            &budget,
        );
        assert!(out.error.is_none() && !out.exhausted, "{out:?}");
        assert_eq!(out.gouges.len(), 1, "{out:?}");
        assert!((0.045..=0.05).contains(&out.gouges[0].1), "{out:?}");
        assert_eq!(out.uncovered, vec![650, 651, 652], "{out:?}");
    }

    /// The (move, tile) pairs are capped: a log past its cap ([`MAX_TILE_REFS`], here 144) is
    /// `unsupported` and keeps no tile lists (review of #459). A circle of radius 5, grown by the
    /// shank's 2 mm, reaches 12 × 12 tiles of 1.28 mm, so the second passes the cap.
    #[test]
    fn the_tile_lists_are_capped() {
        let mill = crate::thread::MillData {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 15.0,
            shank_d: 4.0,
        };
        let mut log = RegionLog::new(
            0.02,
            u64::MAX,
            256,
            BTreeMap::from([(2, mill.shape().expect("a valid mill"))]),
        );
        let h = Helix {
            cx: 0.0,
            cy: 0.0,
            e: 5.0,
            alpha0: 0.0,
            sweep: 1.0,
            z0: 0.0,
            k: 0.0,
        };
        log.tile_cap = 144;
        log.record_mill(2, MillPath::Helix(h, 0.0), 1, true, 90.0);
        assert!(log.overflow.is_none() && log.tile_refs == 144);
        log.record_mill(2, MillPath::Helix(h, 0.0), 2, true, 90.0);
        let why = log.overflow.clone().expect("an overflow");
        assert!(why.contains("more than 144 times"), "{why}");
        assert!(log.by_tile.is_empty() && log.region.is_empty());
        assert!(log.active());
    }

    /// A stretch split at ring edges ends short of each edge on both sides, so each piece is
    /// evaluated on its own side; cuts outside the stretch or at its ends change nothing.
    #[test]
    fn a_split_at_an_edge_keeps_each_piece_on_its_side() {
        assert_eq!(split_at(0.0, 1.0, &[]), vec![(0.0, 1.0)]);
        assert_eq!(split_at(0.0, 1.0, &[-1.0, 0.0, 1.0, 2.0]), vec![(0.0, 1.0)]);
        let p = split_at(0.0, 1.0, &[0.7, 0.25]);
        assert_eq!(
            p,
            vec![
                (0.0, 0.25 - EDGE_GAP),
                (0.25 + EDGE_GAP, 0.7 - EDGE_GAP),
                (0.7 + EDGE_GAP, 1.0)
            ]
        );
    }

    /// A cancel during the ray stage, which runs first in the judgement, is returned as
    /// `Cancelled`, never as an `unsupported` result (review of #459).
    #[test]
    fn a_cancel_in_the_ray_stage_is_a_cancel() {
        let mill = crate::thread::MillData {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 15.0,
            shank_d: 4.0,
        };
        let mut log = RegionLog::new(
            0.02,
            u64::MAX,
            256,
            BTreeMap::from([(2, mill.shape().expect("a valid mill"))]),
        );
        let h = Helix {
            cx: 10.0,
            cy: 10.0,
            e: 1.4,
            alpha0: 0.0,
            sweep: 1.0,
            z0: -2.0,
            k: 0.0,
        };
        log.record_mill(2, MillPath::Helix(h, 0.0), 1, true, 90.0);
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let verts = vec![
            v(0.0, 0.0, -5.0),
            v(1.0, 0.0, -5.0),
            v(0.0, 1.0, -5.0),
            v(0.0, 0.0, -4.0),
        ];
        let tris = vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        let bvh = Bvh::new(&pathcraft_mesh::Mesh::new(verts, tris).expect("a valid mesh"));
        let stock = StockShape::Box {
            min: Vec3::new(0.0, 0.0, -5.0),
            max: Vec3::new(20.0, 20.0, 0.0),
        };
        let r = log.judge(
            &stock,
            &bvh,
            &[],
            0.01,
            0.01,
            0.0,
            0.001,
            &pathcraft_geom::Cancel::after(0),
        );
        assert!(
            matches!(r, Err(pathcraft_geom::Cancelled)),
            "{:?}",
            r.map(|o| o.unsupported)
        );
    }

    /// Runs of uncovered cells merge when they touch, and a lookup finds every cell of a run
    /// and no other.
    #[test]
    fn uncovered_runs_merge_and_answer_lookups() {
        let mut u = Uncovered::default();
        u.add(0, 7, &[3, 5, 4, 9, 4]).expect("within the cap");
        u.add(1, 2, &[-1]).expect("within the cap");
        assert_eq!(u.runs, 3);
        for i in 0..12 {
            assert_eq!(u.holds(i, 7), (3..=5).contains(&i) || i == 9, "{i}");
            assert!(!u.holds(i, 8));
        }
        assert!(u.holds(2, -1) && !u.holds(2, 0) && !u.holds(3, -1));
    }

    #[test]
    fn a_search_past_its_step_cap_empties_the_budget() {
        let budget = Cell::new(u64::MAX);
        let (d, _) = max_distance(0.0, 1.0e6, 0.5, 1.0, &budget, &|_| 0.0);
        assert_eq!(d, 0.0);
        assert_eq!(budget.get(), 0);
        // A short stretch settles within the cap and keeps its budget.
        let budget = Cell::new(u64::MAX);
        let _ = max_distance(0.0, 1.0, 0.5, 1.0, &budget, &|_| 0.0);
        assert!(budget.get() > 0);
    }

    /// The region's stock and the tiles kept for it are held to their budgets (review of #599,
    /// B3): a stock that would pass its budget, or tiles that would pass theirs, stop with
    /// `TooLarge` before they are allocated, and the kept tiles are dropped. Within its budget
    /// the stock spends one entry for each column and each interval.
    #[test]
    fn the_region_stock_and_its_kept_tiles_are_bounded() {
        let mill = crate::thread::MillData {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 15.0,
            shank_d: 4.0,
        };
        let shape = mill.shape().expect("a valid mill");
        let make = || {
            let mut log = RegionLog::new(0.02, u64::MAX, 256, BTreeMap::from([(2, shape.clone())]));
            let h = Helix {
                cx: 10.0,
                cy: 10.0,
                e: 1.45,
                alpha0: -0.3,
                sweep: 0.6,
                z0: -2.0,
                k: 0.0,
            };
            log.record_mill(2, MillPath::Helix(h, 0.0), 1, true, 90.0);
            log
        };
        let stock = StockShape::Box {
            min: Vec3::new(0.0, 0.0, -5.0),
            max: Vec3::new(20.0, 20.0, 0.0),
        };
        let never = pathcraft_geom::Cancel::never();
        let mut log = make();
        let mut budget = RegionBudget::new();
        let r = log.stock(&stock, &never, &mut budget);
        let Ok(Some(r)) = r else {
            panic!("a region stock: {r:?}");
        };
        let entries: u64 = r.columns().map(|(_, iv)| 1 + iv.len() as u64).sum();
        assert!(entries > 0);
        assert_eq!(budget.left, crate::verify::MAX_SNAPSHOT_CELLS - entries);
        // A budget too small for one tile's bound: no stock, and the call says why.
        let mut small = RegionBudget { left: 4096 };
        assert!(matches!(
            log.stock(&stock, &never, &mut small),
            Err(RegionStop::TooLarge(_))
        ));
        assert_eq!(small.left, 4096);
        // Kept tiles one cell short of a tile: none is made, and nothing is kept.
        let mut log = make();
        log.keep_cap = (TILE * TILE) as u64 - 1;
        assert!(matches!(
            log.stock(&stock, &never, &mut RegionBudget::new()),
            Err(RegionStop::TooLarge(_))
        ));
        assert!(log.cache.is_none());
    }

    /// One small thread's judgement pinned field for field (review of #599, nit): a helix of the
    /// thread mill reaching 0.05 mm into a slab from x = 13. `f64`'s `Debug` form gives back its
    /// bits, so the string pins every value bit for bit, as the A/B run of the review showed
    /// the snapshot work leaves the judgement.
    #[test]
    fn a_small_threads_judgement_is_pinned_field_for_field() {
        let mill = crate::thread::MillData {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 15.0,
            shank_d: 4.0,
        };
        let mut log = RegionLog::new(
            0.05,
            u64::MAX,
            256,
            BTreeMap::from([(2, mill.shape().expect("a valid mill"))]),
        );
        let h = Helix {
            cx: 10.0,
            cy: 10.0,
            e: 1.45,
            alpha0: -0.3,
            sweep: 0.6,
            z0: -2.0,
            k: 0.0,
        };
        log.record_mill(2, MillPath::Helix(h, 0.0), 1, true, 90.0);
        let stock = StockShape::Box {
            min: Vec3::new(0.0, 0.0, -5.0),
            max: Vec3::new(20.0, 20.0, 0.0),
        };
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let verts = vec![
            v(13.0, 0.0, -5.0),
            v(20.0, 0.0, -5.0),
            v(20.0, 20.0, -5.0),
            v(13.0, 20.0, -5.0),
            v(13.0, 0.0, 0.0),
            v(20.0, 0.0, 0.0),
            v(20.0, 20.0, 0.0),
            v(13.0, 20.0, 0.0),
        ];
        let tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let bvh = Bvh::new(&pathcraft_mesh::Mesh::new(verts, tris).expect("a valid mesh"));
        let out = log
            .judge(
                &stock,
                &bvh,
                &[],
                0.01,
                0.01,
                0.0,
                0.0005,
                &pathcraft_geom::Cancel::never(),
            )
            .expect("not cancelled");
        assert_eq!(format!("{out:?}"), PINNED);
    }

    const PINNED: &str = concat!(
        "RegionResult { cell: 0.05, columns: 14964, good_columns: 394, ",
        "gouges: {1: (0.04989754999999896, [13.049897549999999, 9.975000000000001, ",
        "-1.625])}, contacts: {1: (\"neck\", 2.0, [11.325000000000001, 8.575000000000001, ",
        "-2.0])}, neck_gouges: {}, shank_gouges: {}, spindle_off: {}, ramps: {}, ",
        "leftover: Some((6.425, [6.575, 9.625, -5.0])), ",
        "leftover_area_mm2: 36.37500000000316, removed_mm3: 6.665139352048203, ",
        "sweep_error_mm: 0.0, unsupported: None, unsupported_tag: None, exact_gouges: {}, ",
        "exact_continued: {}, exact_evals: 0 }",
    );
}
