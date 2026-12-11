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
        let z = UnitVec3::Z;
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
        let mut good: u64 = 0;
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
            let mut hm = match Heightmap::tile(stock, grid) {
                Ok(h) => h,
                Err(u) => {
                    out.unsupported = Some(u.message);
                    return Ok(out);
                }
            };
            let (x0, y0) = (tx as f64 * s, ty as f64 * s);
            // The columns, from the stock: its bottom up to the tile's top.
            let mut cols: Vec<Option<Column>> = (0..TILE * TILE)
                .map(|k| {
                    let (i, j) = (k % TILE, k / TILE);
                    if !self.contains(grid.cx(i), grid.cy(j)) {
                        return None;
                    }
                    // A cell outside the stock's XY is no column (the main grid skips it too).
                    hm.cell(i, j)
                        .map(|(h, _)| f64::from(h))
                        .filter(|h| h.is_finite())
                        .map(|h| Column::full(stock_bottom, h))
                })
                .collect();
            // Per column, the part's material along it, computed once when first needed.
            let mut parts: Vec<Option<Vec<(f64, f64)>>> = vec![None; TILE * TILE];
            // Per column, whether a gouge was found in it (it is then not covered).
            let mut gouged = vec![false; TILE * TILE];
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
                        if let Err(u) = hm.cut(&shape, &seg, tag, 0.0) {
                            out.unsupported = Some(u.message);
                            return Ok(out);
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
                            // A checkpoint a row: a helix of many turns gives a column many candidates.
                            cancel.check()?;
                            for i in 0..TILE {
                                let k = j * TILE + i;
                                let Some(Some(col)) = cols.get_mut(k) else {
                                    continue;
                                };
                                let (x, y) = (grid.cx(i), grid.cy(j));
                                if !column_near(&path, reach + grow, x, y) {
                                    continue;
                                }
                                let part = match cached_part(
                                    &mut parts,
                                    k,
                                    threads,
                                    bvh,
                                    x,
                                    y,
                                    (stock_bottom, stock_top),
                                    self.max_intervals as usize,
                                ) {
                                    Ok(p) => p,
                                    Err(m) => {
                                        out.unsupported = Some(m);
                                        return Ok(out);
                                    }
                                };
                                if let Some((h, htag)) = hm.cell(i, j) {
                                    let (len, g) = cap_checked(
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
                                        gouged.get(k).copied().unwrap_or(false),
                                    );
                                    out.removed_mm3 += c * c * len;
                                    if g && let Some(f) = gouged.get_mut(k) {
                                        *f = true;
                                    }
                                }
                                // Neck and shank, against the column as it stands: contact
                                // with stock, and the part's material inside them.
                                for (name, piece) in [("neck", &neck), ("shank", &shank)] {
                                    let swept = match sweep(piece, &path, x, y) {
                                        Ok(v) => v,
                                        Err(m) => {
                                            out.unsupported = Some(m);
                                            return Ok(out);
                                        }
                                    };
                                    for (lo, hi) in swept {
                                        let met = intersect(&col.iv, lo, hi);
                                        if gouge_check(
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
                                            gouged.get(k).copied().unwrap_or(false),
                                        ) && let Some(g) = gouged.get_mut(k)
                                        {
                                            *g = true;
                                        }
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
                                    let swept = match sweep(tooth, &path, x, y) {
                                        Ok(v) => v,
                                        Err(m) => {
                                            out.unsupported = Some(m);
                                            return Ok(out);
                                        }
                                    };
                                    for (lo, hi) in swept {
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
                                        if gouge_check(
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
                                            gouged.get(k).copied().unwrap_or(false),
                                        ) && let Some(g) = gouged.get_mut(k)
                                        {
                                            *g = true;
                                        }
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
                    let part = match cached_part(
                        &mut parts,
                        k,
                        threads,
                        bvh,
                        x,
                        y,
                        (stock_bottom, stock_top),
                        self.max_intervals as usize,
                    ) {
                        Ok(p) => p,
                        Err(m) => {
                            out.unsupported = Some(m);
                            return Ok(out);
                        }
                    };
                    if let Some((h, htag)) = hm.cell(i, j) {
                        let (len, g) = cap_checked(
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
                            gouged.get(k).copied().unwrap_or(false),
                        );
                        out.removed_mm3 += c * c * len;
                        if g && let Some(f) = gouged.get_mut(k) {
                            *f = true;
                        }
                    }
                    out.columns += 1;
                    let zt = col.iv.last().map_or(stock_bottom, |v| v.1);
                    // Stock in a runout band is excused (D103): the band is not searched.
                    let outside = difference(
                        &difference(&col.iv, &part),
                        &runout_bands(threads, &runout, x, y),
                    );
                    let mut worst: f64 = 0.0;
                    let mut at = [x, y, zt];
                    // Each column is decided against the leftover limit itself (its area
                    // counts); past it, only a worse value within the column matters.
                    let floor = allowance + leftover_tol;
                    let global = out.leftover.map_or(0.0, |(w, _)| w + allowance);
                    for &(lo, hi) in &outside {
                        let thr = if worst > floor {
                            worst.max(global)
                        } else {
                            floor
                        };
                        let (d, zz) = max_distance(lo, hi, thr, 1.0, &budget, &|zz| {
                            leftover_distance(threads, &reach, bvh, [x, y, zz])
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
                    } else if !gouged.get(k).copied().unwrap_or(false)
                        && !uncovered.holds(grid.i0 + i as i64, grid.j0 + j as i64)
                    {
                        good += 1;
                    }
                }
            }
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
/// decides, the distance in its axial half-plane times `cos λ`, to the achievable surface where
/// the thread mills' teeth leave a part of the groove they cannot reach (0 in that part,
/// [`crate::thread_achievable`]) and to the wall otherwise; the mesh's elsewhere (and never
/// more than the mesh's, whose surface outside the thread is real).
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
    let axial = match reach.get(i).and_then(Option::as_ref) {
        Some(a) => {
            let (r, th, z) = t.cylindrical(p);
            a.leftover(r, t.phase(th, z))
        }
        None => t.axial_distance(p),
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
        if !(0.5 * t.minor_d()..=0.5 * t.major_d).contains(&r) {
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

/// Caps the column at the convex tools' height `h` and judges what that removed as a gouge of
/// the move `tag` (the earliest move that left the cell there): the main grid leaves the
/// region's cells, so a convex tool's gouge there is judged here. Returns the length removed and
/// whether it was a gouge.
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
    already: bool,
) -> (f64, bool) {
    let removed = intersect(&col.iv, h, f64::INFINITY);
    col.cap(h);
    let gouged = tag != 0
        && !removed.is_empty()
        && gouge_check(
            &removed, x, y, part, threads, bvh, tol, tag, gouges, budget, already,
        );
    (removed.iter().map(|(a, b)| b - a).sum(), gouged)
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
                if let Some((u, v)) = line_chord(&shape, va, vb, a, z) {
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

    /// The runout bands (D103) lie at a thread's ends inside material, one pitch into the
    /// thread, and only along columns in its ring: an M6×1 thread from −3 to −1 in a block from
    /// −10 to 0 has both; one up to the block's top has none there; one down to the block's
    /// bottom none at its bottom. The columns at the axis and outside the major radius have
    /// none.
    #[test]
    fn runout_bands_lie_at_the_ends_inside_material() {
        let t = ThreadSpec {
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
}
