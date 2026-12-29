//! The material carried across the index positions of a rotary setup (architecture §12.1,
//! D174): what the operations at the other index positions removed, seen from one position's
//! operation frame, so that a plan there neither feeds through air the others cleared nor
//! reports material over its entries that is gone.
//!
//! Source: J. E. Petrzelka, M. C. Frank, "Advanced Process Planning for Subtractive Rapid
//! Prototyping", Solid Freeform Fabrication Symposium 2009. Taken from it: the in-process stock
//! of a part turned about one axis is held as **slices normal to that axis**, and a cut from
//! one angle leaves, in each slice, what lies beyond the depth the cutter reached as seen from
//! that angle (their half-plane at the cutting depth joined with what the part shadows); the
//! stock after several angles is the intersection of what each left. Not taken: their convex
//! hulls of the slices, the merging over a tool radius along the axis, and the part's
//! visibility shadow as the stand-in for a toolpath. Here the depth a position reached is read
//! from its own cuts: the bound of its Z-map (`heightfield`, after Choi and Jerard 1998), a
//! height per cell that no material anywhere in the cell passes. Per slice and per column
//! across it the result is a list of height intervals along the tool axis, the dexel of T. Van
//! Hook, "Real-time shaded NC milling display", SIGGRAPH 1986.
//!
//! **The model.** A frame's cross-plane coordinates are `s` along the joint's axis, `u` across
//! it and the tool axis, and `w` along the tool axis (+Z), all from the axis line; `s` is the
//! same in every operation frame, and `(u, w)` turn with the joint. One [`Position`] is what
//! the operations at one index position cut, in that position's frame: a grid of cells in
//! `(s, u′)` with a bound `b` each, so the material lies in the half-strips `w′ ≤ b` over the
//! cells. For a reader in another frame, every half-strip is a turned rectangle in the
//! reader's `(u, w)`; the heights of a reader's column that the rectangle meets are one
//! interval, the union over a position's cells is where that position may have left material
//! in the column, and the intersection over the positions is the column's [`Slices`] entry.
//!
//! **Conservative by construction** (the model holds at least the real material): a
//! position's bound is never below its material; a reader's column takes a height when *any*
//! point of the column at that height may hold material for a position, and the positions are
//! intersected only after that; grids that do not line up take the highest bound of the cells
//! they meet. So a view built on it may show material that is gone (a plan cuts air) and never
//! hides material that is there. How close it is: flat floors another position cut are exact
//! where the grids line up (index angles a multiple of 90° apart, the stock centred as round
//! stock is); walls and oblique angles stand up to about two cells ([`Slices::cell`]) proud.
//!
//! **Bounded, deterministic, cancellable.** The cell grows with the stock and with the number
//! of positions so that the work stays within [`MAX_PAIRS`] rectangle-column pairs and the
//! positions' heightfields within their own work bound; nothing depends on threads or time;
//! the reader's cancellation token is checked per slice. It is generator code and shares
//! nothing with the oracle's simulation (D33).
//!
//! Only a joint whose axis lies across the tool axis is implemented: any other is
//! `unsupported_axis_mode` (golden rule 7).

use super::Cut;
use super::InProcess;
use super::MAX_CELLS;
use super::Round;
use super::cut_paths;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Iso3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use std::sync::Arc;
use std::sync::Mutex;

/// The smallest cell (mm) of the slices and of a position's bounds.
pub const MIN_CELL: f64 = 0.2;
/// The most rectangle-column pairs one build of the slices looks at, over all positions.
pub const MAX_PAIRS: f64 = 2.0e7;
/// The most stations along the axis and columns across it.
const MAX_SIDE: usize = 4096;
/// The cell updates a position's heightfield is planned for, well below the heightfield's own
/// bound: past it the position's cell grows.
const POSITION_WORK: f64 = 1.0e8;
/// The tolerance (mm) of a position's heightfield above its true material.
const POSITION_TOL: f64 = 0.02;
/// Grids count as lined up, and intervals as touching, within this (mm).
const EPS: f64 = 1e-9;
/// A joint axis counts as lying across the tool axis within this (the sine of its tilt).
const ACROSS_TOL: f64 = 1e-9;

/// The rotary joint's axis in the setup's workpiece frame: a point on it and its direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointAxis {
    pub point: Vec3,
    pub dir: UnitVec3,
}

/// What the operations at one index position cut: the stock's box (and round stock) in that
/// position's operation frame and their cutting chains, in order. Its bounds are computed
/// once, when a reader first asks, and shared by every reader after it.
#[derive(Debug)]
pub struct Position {
    to_frame: Iso3,
    stock: Aabb3,
    round: Option<Round>,
    cuts: Vec<Arc<Cut>>,
    bounds: Mutex<Option<Arc<Bounds>>>,
}

impl PartialEq for Position {
    fn eq(&self, o: &Self) -> bool {
        self.to_frame == o.to_frame
            && self.stock == o.stock
            && self.round == o.round
            && self.cuts == o.cuts
    }
}

impl Position {
    /// The cuts `cuts` of the index position whose operation frame `to_frame` turns the
    /// workpiece frame into, on the stock box `stock` there (`round` the round stock in it).
    pub fn new(to_frame: Iso3, stock: Aabb3, round: Option<Round>, cuts: Vec<Arc<Cut>>) -> Self {
        Position {
            to_frame,
            stock,
            round,
            cuts,
            bounds: Mutex::new(None),
        }
    }

    /// The motion from the workpiece frame into this position's operation frame.
    pub fn to_frame(&self) -> Iso3 {
        self.to_frame
    }

    /// The position's cuts, first cut first.
    pub fn cuts(&self) -> &[Arc<Cut>] {
        &self.cuts
    }

    /// The cuts the bounds are built from: all but those of a cutter that does not clear
    /// everything above its lower envelope within its radius (a thread mill, a tool whose
    /// shank is narrower than its cutter). A heightfield would call the material beside such
    /// a tool's neck cut; leaving the cut out keeps more material, never less.
    fn modelled(&self) -> Vec<Arc<Cut>> {
        self.cuts
            .iter()
            .filter(|c| {
                !c.tool.cutter.is_undercut() && c.tool.shank_d >= c.tool.effective_diameter()
            })
            .cloned()
            .collect()
    }

    /// The position's bounds, built on first use. An error is located at `op_pointer` (the
    /// reader) or at the cut that caused it, and is not kept.
    fn bounds(
        &self,
        axis: JointAxis,
        op_pointer: &str,
        cancel: &Cancel,
    ) -> Result<Arc<Bounds>, StrategyError> {
        // A poisoned lock only means another reader panicked while it held the slot: the slot
        // is either empty or holds a finished result.
        let kept = match self.bounds.lock() {
            Ok(slot) => slot.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        if let Some(b) = kept {
            return Ok(b);
        }
        let built = Arc::new(Bounds::build(self, axis, op_pointer, cancel)?);
        if let Ok(mut slot) = self.bounds.lock() {
            *slot = Some(Arc::clone(&built));
        }
        Ok(built)
    }
}

/// A frame's cross-plane coordinates: the axis point and the unit directions along the joint's
/// axis and across it, in the frame's XY plane.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Basis {
    p: Vec3,
    d: Vec2,
    e: Vec2,
}

impl Basis {
    /// The basis of the frame `to_frame` turns the workpiece frame into; `None` when the
    /// joint's axis does not lie across the tool axis +Z there.
    fn new(axis: JointAxis, to_frame: &Iso3) -> Option<Basis> {
        let d3 = to_frame.vector(axis.dir.get());
        let p = to_frame.point(axis.point);
        let len = d3.xy().length();
        if !(d3.is_finite() && p.is_finite() && d3.z.abs() <= ACROSS_TOL && len > 0.5) {
            return None;
        }
        let d = d3.xy() * (1.0 / len);
        Some(Basis {
            p,
            d,
            e: Vec2::new(-d.y, d.x),
        })
    }

    fn su(&self, q: Vec2) -> (f64, f64) {
        let r = q - self.p.xy();
        (r.dot(self.d), r.dot(self.e))
    }

    fn xy(&self, s: f64, u: f64) -> Vec2 {
        self.p.xy() + self.d * s + self.e * u
    }

    /// The ranges of `s` and `u` over the box from `lo` to `hi` in the plane.
    fn ranges(&self, lo: Vec2, hi: Vec2) -> ((f64, f64), (f64, f64)) {
        let mut s = (f64::INFINITY, f64::NEG_INFINITY);
        let mut u = (f64::INFINITY, f64::NEG_INFINITY);
        for q in [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)] {
            let (qs, qu) = self.su(q);
            s = (s.0.min(qs), s.1.max(qs));
            u = (u.0.min(qu), u.1.max(qu));
        }
        (s, u)
    }
}

/// A uniform run of `n` cells of size `d` from `lo`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    lo: f64,
    d: f64,
    n: usize,
}

impl Run {
    /// `[lo, hi]` in whole cells no larger than `cell`, at most [`MAX_SIDE`] of them.
    fn over(lo: f64, hi: f64, cell: f64) -> Run {
        let len = (hi - lo).max(0.0);
        // A length that is a whole number of cells but for its rounding takes that number.
        let n = (len / cell - 1e-9).ceil().clamp(1.0, MAX_SIDE as f64) as usize;
        Run {
            lo,
            d: if len > 0.0 { len / n as f64 } else { cell },
            n,
        }
    }

    fn edge(&self, k: usize) -> f64 {
        self.lo + k as f64 * self.d
    }

    /// The cells whose interiors meet the open interval `(a, b)`; `None` when none do.
    fn meeting(&self, a: f64, b: f64) -> Option<(usize, usize)> {
        let first = ((a + EPS - self.lo) / self.d).floor().max(0.0);
        let last = ((b - EPS - self.lo) / self.d)
            .floor()
            .min(self.n as f64 - 1.0);
        (first <= last).then_some((first as usize, last as usize))
    }

    /// The cell that holds `x`; `None` outside the run.
    fn holding(&self, x: f64) -> Option<usize> {
        let f = (x - self.lo) / self.d;
        (f >= 0.0 && f <= self.n as f64).then(|| (f as usize).min(self.n.saturating_sub(1)))
    }
}

/// The cell (mm) for a model of length `len` along the axis and widths `w_a`, `w_b` across it,
/// built from `sides` positions: at least [`MIN_CELL`], and large enough that the pairs stay
/// within [`MAX_PAIRS`] and a grid within [`MAX_CELLS`].
fn cell_for(len: f64, w_a: f64, w_b: f64, sides: usize) -> f64 {
    let sides = sides.max(1) as f64;
    let by_grid = (len * w_a.max(w_b) / (MAX_CELLS as f64 / 2.0)).sqrt();
    let mut c = MIN_CELL.max(by_grid);
    if !c.is_finite() {
        return MIN_CELL;
    }
    // In steps of a quarter, never by a root: the same cell on every platform.
    for _ in 0..128 {
        let pairs = sides * len * w_a * w_b / (c * c * c);
        if pairs.is_nan() || pairs <= MAX_PAIRS {
            break;
        }
        c *= 1.25;
    }
    c
}

/// One position's material as bounds: over cell (k, j) of `s` × `u`, no material stands above
/// `b[k·nu + j]` (a height `w` above the axis line); at `floor` the cell holds none.
#[derive(Debug, PartialEq)]
struct Bounds {
    basis: Basis,
    s: Run,
    u: Run,
    floor: f64,
    b: Vec<f64>,
}

impl Bounds {
    fn build(
        pos: &Position,
        axis: JointAxis,
        op_pointer: &str,
        cancel: &Cancel,
    ) -> Result<Bounds, StrategyError> {
        let basis = Basis::new(axis, &pos.to_frame).ok_or_else(|| across(op_pointer))?;
        let stock = pos.stock;
        let (sr, ur) = basis.ranges(stock.min.xy(), stock.max.xy());
        let (len, width) = (sr.1 - sr.0, ur.1 - ur.0);
        let mut cell = cell_for(len, width, width, 1);
        // The heightfield's work grows with the cuts' moves: a cell large enough for them.
        let size = stock.max.xy() - stock.min.xy();
        let cuts = pos.modelled();
        let mut moves: Vec<(f64, f64, f64, f64)> = Vec::new();
        for cut in &cuts {
            let (big_r, paths) = cut_paths(cut)?;
            for p in &paths {
                if p.zmin() >= stock.max.z {
                    continue;
                }
                let b = p.bbox().size();
                let rise = p.zmax() - p.zmin();
                let pieces = if b.x.max(b.y) <= 1e-9 || rise <= POSITION_TOL {
                    1.0
                } else {
                    (rise / POSITION_TOL).ceil()
                };
                // Pieces of a sloped move share its box; each is at least a disc.
                moves.push((
                    (b.x / pieces + 2.0 * big_r).min(size.x),
                    (b.y / pieces + 2.0 * big_r).min(size.y),
                    pieces,
                    // A bounded heightfield pays once more per chord (at most 8 on an arc).
                    if matches!(p, super::Path::Arc { .. }) {
                        9.0
                    } else {
                        2.0
                    },
                ));
            }
        }
        for _ in 0..32 {
            let work: f64 = moves
                .iter()
                .map(|&(x, y, pieces, per)| (x / cell + 1.0) * (y / cell + 1.0) * pieces * per)
                .sum();
            if work.is_nan() || work <= POSITION_WORK {
                break;
            }
            cell *= 1.5;
        }
        cancel.check().map_err(|_| crate::cancelled(op_pointer))?;
        let ip = InProcess::new(op_pointer, stock, cuts);
        let ip = match pos.round {
            Some(r) => ip.with_round(r),
            None => ip,
        };
        let hf = ip.heightfield_bounded(UnitVec3::Z, cell, POSITION_TOL)?;
        cancel.check().map_err(|_| crate::cancelled(op_pointer))?;
        let (s, u) = (Run::over(sr.0, sr.1, cell), Run::over(ur.0, ur.1, cell));
        let mut b = Vec::with_capacity(s.n.saturating_mul(u.n));
        for k in 0..s.n {
            for j in 0..u.n {
                // The cell, a hair inside its edges, so that grids that line up read one
                // heightfield cell each.
                let (s0, s1) = (s.edge(k) + EPS, s.edge(k + 1) - EPS);
                let (u0, u1) = (u.edge(j) + EPS, u.edge(j + 1) - EPS);
                let corners = [
                    basis.xy(s0, u0),
                    basis.xy(s1, u0),
                    basis.xy(s1, u1),
                    basis.xy(s0, u1),
                ];
                let lo = corners.iter().fold(corners[0], |a, &q| a.min(q));
                let hi = corners.iter().fold(corners[0], |a, &q| a.max(q));
                // Without an answer the cell keeps the stock's top (more material, never less).
                let top = hf.bound_in_box(lo, hi).unwrap_or(stock.max.z);
                b.push(top - basis.p.z);
            }
        }
        Ok(Bounds {
            basis,
            s,
            u,
            floor: stock.min.z - basis.p.z,
            b,
        })
    }

    /// The highest bound of column `j` over the stations that meet `(s0, s1)`; the floor where
    /// none does (no material lies outside the stock).
    fn row(&self, s0: f64, s1: f64, out: &mut Vec<f64>) {
        out.clear();
        out.resize(self.u.n, self.floor);
        let Some((k0, k1)) = self.s.meeting(s0, s1) else {
            return;
        };
        for k in k0..=k1 {
            let Some(row) = self.b.get(k * self.u.n..(k + 1) * self.u.n) else {
                continue;
            };
            for (o, &v) in out.iter_mut().zip(row) {
                *o = o.max(v);
            }
        }
    }
}

fn across(op_pointer: &str) -> StrategyError {
    StrategyError::new(
        code::UNSUPPORTED_AXIS_MODE,
        format!("{op_pointer}/tool_axis"),
        "the material carried across index positions is implemented for a rotary joint whose \
         axis lies across the tool axis only",
    )
}

/// The material the other index positions left, as one position's frame reads it: the joint's
/// axis, the reader's frame and the positions that cut. Nothing is computed until a view asks
/// for the [`Slices`]; they are built once and kept.
#[derive(Debug)]
pub struct Carried {
    axis: JointAxis,
    to_frame: Iso3,
    positions: Vec<Arc<Position>>,
    cancel: Cancel,
    slices: Mutex<Option<(Aabb3, Arc<Slices>)>>,
}

impl PartialEq for Carried {
    fn eq(&self, o: &Self) -> bool {
        self.axis == o.axis && self.to_frame == o.to_frame && self.positions == o.positions
    }
}

impl Carried {
    /// What `positions` cut, read in the operation frame `to_frame` turns the workpiece frame
    /// into, on a setup whose rotary joint turns about `axis`. A position in the reader's own
    /// frame may be among them; the in-process material ([`InProcess::with_carried`]) leaves
    /// its own frame out, because it takes that frame's cuts off itself, more closely.
    pub fn new(axis: JointAxis, to_frame: Iso3, positions: Vec<Arc<Position>>) -> Self {
        Carried {
            axis,
            to_frame,
            positions,
            cancel: Cancel::never(),
            slices: Mutex::new(None),
        }
    }

    /// The same, stopping at `cancel` (checked per slice) with the error `cancelled`.
    pub fn with_cancel(mut self, cancel: Cancel) -> Self {
        self.cancel = cancel;
        self
    }

    /// The positions that cut.
    pub fn positions(&self) -> &[Arc<Position>] {
        &self.positions
    }

    /// Whether any position holds a cut.
    pub fn is_cut(&self) -> bool {
        self.positions.iter().any(|p| !p.cuts.is_empty())
    }

    /// The slices over the reader's stock box `stock` (in its operation frame). An error is
    /// located at `op_pointer` or at the cut that caused it.
    pub fn slices(&self, op_pointer: &str, stock: Aabb3) -> Result<Arc<Slices>, StrategyError> {
        // The slot stays locked while the slices are built, so that readers on several
        // threads (the levels of a rest pass) build them once. A poisoned lock only means
        // another reader panicked while it held the slot: it is empty or holds a finished
        // result.
        let mut slot = match self.slices.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some((s, slices)) = slot.as_ref()
            && *s == stock
        {
            return Ok(Arc::clone(slices));
        }
        let built = Arc::new(self.build(op_pointer, stock)?);
        *slot = Some((stock, Arc::clone(&built)));
        Ok(built)
    }

    fn build(&self, op_pointer: &str, stock: Aabb3) -> Result<Slices, StrategyError> {
        let cancelled = || crate::cancelled(op_pointer);
        let ok = stock.min.is_finite()
            && stock.max.is_finite()
            && stock.min.x < stock.max.x
            && stock.min.y < stock.max.y
            && stock.min.z < stock.max.z;
        if !ok {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op_pointer,
                format!(
                    "the carried material needs a finite stock box with min below max, is {:?} \
                     to {:?}",
                    stock.min, stock.max
                ),
            ));
        }
        let basis = Basis::new(self.axis, &self.to_frame).ok_or_else(|| across(op_pointer))?;
        let (sr, ur) = basis.ranges(stock.min.xy(), stock.max.xy());
        let mut sides = Vec::with_capacity(self.positions.len());
        for pos in &self.positions {
            self.cancel.check().map_err(|_| cancelled())?;
            if pos.cuts.is_empty() {
                continue;
            }
            let bounds = pos.bounds(self.axis, op_pointer, &self.cancel)?;
            let turn = Turn::between(&basis, &self.to_frame, &bounds.basis, &pos.to_frame)
                .ok_or_else(|| across(op_pointer))?;
            sides.push((bounds, turn));
        }
        let widest = sides
            .iter()
            .map(|(b, _)| b.u.d * b.u.n as f64)
            .fold(0.0, f64::max);
        let cell = sides.iter().map(|(b, _)| b.u.d.max(b.s.d)).fold(
            cell_for(sr.1 - sr.0, ur.1 - ur.0, widest, sides.len()),
            f64::max,
        );
        let (s, u) = (Run::over(sr.0, sr.1, cell), Run::over(ur.0, ur.1, cell));
        // Heights `w` from the axis line; the spans are kept as heights `z` of the frame.
        let (w_lo, w_hi) = (stock.min.z - basis.p.z, stock.max.z - basis.p.z);
        let cells = s.n.saturating_mul(u.n);
        let mut starts: Vec<u32> = Vec::with_capacity(cells.saturating_add(1));
        let mut spans: Vec<[f64; 2]> = Vec::with_capacity(cells);
        let mut untouched = true;
        // Per column, the intervals of the side at hand, and the column's set so far.
        let mut side_spans: Vec<Vec<[f64; 2]>> = vec![Vec::new(); u.n];
        let mut column: Vec<Vec<[f64; 2]>> = vec![Vec::new(); u.n];
        let mut row = Vec::new();
        let mut scratch = Vec::new();
        for k in 0..s.n {
            self.cancel.check().map_err(|_| cancelled())?;
            for c in &mut column {
                c.clear();
                c.push([w_lo, w_hi]);
            }
            for (bounds, turn) in &sides {
                bounds.row(s.edge(k), s.edge(k + 1), &mut row);
                for c in &mut side_spans {
                    c.clear();
                }
                for (j, &b) in row.iter().enumerate() {
                    if b <= bounds.floor + EPS {
                        continue;
                    }
                    // The half-strip under the bound, as the reader sees it.
                    let (a0, a1) = (bounds.u.edge(j), bounds.u.edge(j + 1));
                    let quad = [
                        turn.back(a0, bounds.floor),
                        turn.back(a1, bounds.floor),
                        turn.back(a1, b),
                        turn.back(a0, b),
                    ];
                    let q_lo = quad.iter().map(|q| q.0).fold(f64::INFINITY, f64::min);
                    let q_hi = quad.iter().map(|q| q.0).fold(f64::NEG_INFINITY, f64::max);
                    let Some((j0, j1)) = u.meeting(q_lo, q_hi) else {
                        continue;
                    };
                    for (jj, col) in side_spans.iter_mut().enumerate().take(j1 + 1).skip(j0) {
                        if let Some((lo, hi)) = extent(&quad, u.edge(jj), u.edge(jj + 1)) {
                            col.push([lo - EPS, hi + EPS]);
                        }
                    }
                }
                for (col, side) in column.iter_mut().zip(&mut side_spans) {
                    merge(side);
                    intersect(col, side, &mut scratch);
                }
            }
            for col in &column {
                starts.push(u32::try_from(spans.len()).unwrap_or(u32::MAX));
                untouched &= matches!(col.as_slice(), [[lo, hi]] if *lo <= w_lo && *hi >= w_hi);
                // Back to the frame's heights, within the stock's (the sums round).
                spans.extend(col.iter().map(|&[lo, hi]| {
                    [
                        (lo + basis.p.z).max(stock.min.z),
                        (hi + basis.p.z).min(stock.max.z),
                    ]
                }));
            }
        }
        starts.push(u32::try_from(spans.len()).unwrap_or(u32::MAX));
        if spans.len() > u32::MAX as usize {
            return Err(StrategyError::new(
                code::TOO_LARGE,
                op_pointer,
                "the material carried across index positions has too many intervals",
            ));
        }
        Ok(Slices {
            basis,
            s,
            u,
            floor: stock.min.z,
            whole: [stock.min.z, stock.max.z],
            cell,
            starts,
            spans,
            untouched,
        })
    }
}

/// The turn between a reader's cross-plane and a position's: `(u′, w′) = A·(u, w)`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Turn {
    a: [[f64; 2]; 2],
}

impl Turn {
    fn between(reader: &Basis, to_reader: &Iso3, side: &Basis, to_side: &Iso3) -> Option<Turn> {
        let t = to_side.then_after(&to_reader.inverse());
        let e = t.vector(Vec3::new(reader.e.x, reader.e.y, 0.0));
        let z = t.vector(Vec3::new(0.0, 0.0, 1.0));
        let a = [[e.xy().dot(side.e), z.xy().dot(side.e)], [e.z, z.z]];
        // Both frames hold the axis across +Z, so the cross-planes turn into each other.
        let det = a[0][0] * a[1][1] - a[0][1] * a[1][0];
        (a.iter().flatten().all(|v| v.is_finite()) && (det - 1.0).abs() <= 1e-6)
            .then_some(Turn { a })
    }

    /// The reader's `(u, w)` of a position's `(u′, w′)` (the turn's transpose).
    fn back(&self, u: f64, w: f64) -> (f64, f64) {
        (
            self.a[0][0] * u + self.a[1][0] * w,
            self.a[0][1] * u + self.a[1][1] * w,
        )
    }
}

/// The range of `w` over the convex quadrilateral `quad` within the strip `u0 ≤ u ≤ u1`;
/// `None` when they do not meet.
fn extent(quad: &[(f64, f64); 4], u0: f64, u1: f64) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut take = |w: f64| {
        lo = lo.min(w);
        hi = hi.max(w);
    };
    for (i, &a) in quad.iter().enumerate() {
        let b = quad.get((i + 1) % 4).copied().unwrap_or(a);
        if a.0 >= u0 && a.0 <= u1 {
            take(a.1);
        }
        for x in [u0, u1] {
            if (a.0 - x) * (b.0 - x) < 0.0 {
                take(a.1 + (b.1 - a.1) * ((x - a.0) / (b.0 - a.0)));
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// Sorts `spans` and joins those that overlap or touch.
fn merge(spans: &mut Vec<[f64; 2]>) {
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut n = 0usize;
    for i in 0..spans.len() {
        let Some(&cur) = spans.get(i) else { break };
        match n.checked_sub(1).and_then(|l| spans.get_mut(l)) {
            Some(last) if cur[0] <= last[1] => last[1] = last[1].max(cur[1]),
            _ => {
                if let Some(slot) = spans.get_mut(n) {
                    *slot = cur;
                }
                n += 1;
            }
        }
    }
    spans.truncate(n);
}

/// `a ← a ∩ b` for two sorted, disjoint lists.
fn intersect(a: &mut Vec<[f64; 2]>, b: &[[f64; 2]], scratch: &mut Vec<[f64; 2]>) {
    scratch.clear();
    let (mut i, mut j) = (0usize, 0usize);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        let (lo, hi) = (x[0].max(y[0]), x[1].min(y[1]));
        if lo < hi {
            scratch.push([lo, hi]);
        }
        if x[1] < y[1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    std::mem::swap(a, scratch);
}

/// The carried material in one operation frame: slices normal to the joint's axis (stations
/// along it), each divided into columns across it, each column a list of height intervals
/// along the tool axis (+Z of the frame, mm) outside which the other index positions left no
/// material. The intervals lie within the frame's stock box in height and say nothing about
/// the stock's shape or the frame's own cuts.
#[derive(Debug, Clone, PartialEq)]
pub struct Slices {
    basis: Basis,
    s: Run,
    u: Run,
    floor: f64,
    /// The stock's whole height: the answer outside the grid.
    whole: [f64; 2],
    cell: f64,
    starts: Vec<u32>,
    spans: Vec<[f64; 2]>,
    untouched: bool,
}

impl Slices {
    /// The size (mm) the model resolves: its stations and columns are no larger, and what
    /// another position cut is taken off to within about two of them (the module note).
    pub fn cell(&self) -> f64 {
        self.cell
    }

    /// The number of stations along the joint's axis.
    pub fn stations(&self) -> usize {
        self.s.n
    }

    /// The number of columns across the axis.
    pub fn columns(&self) -> usize {
        self.u.n
    }

    /// Station `k`'s extent along the joint's axis, in mm from the axis's point.
    pub fn station(&self, k: usize) -> Option<(f64, f64)> {
        (k < self.s.n).then(|| (self.s.edge(k), self.s.edge(k + 1)))
    }

    /// Column `j`'s extent across the axis and the tool axis, in mm from the axis line.
    pub fn column(&self, j: usize) -> Option<(f64, f64)> {
        (j < self.u.n).then(|| (self.u.edge(j), self.u.edge(j + 1)))
    }

    /// The centre of column `j` of station `k` in the frame's plane.
    pub fn centre(&self, k: usize, j: usize) -> Option<Vec2> {
        (k < self.s.n && j < self.u.n).then(|| {
            self.basis.xy(
                self.s.edge(k) + self.s.d / 2.0,
                self.u.edge(j) + self.u.d / 2.0,
            )
        })
    }

    /// The height intervals of column `j` of station `k`, lowest first, disjoint; empty where
    /// no material is left (and outside the grid).
    pub fn spans(&self, k: usize, j: usize) -> &[[f64; 2]] {
        if k >= self.s.n || j >= self.u.n {
            return &[];
        }
        let at = k * self.u.n + j;
        match (self.starts.get(at), self.starts.get(at + 1)) {
            (Some(&a), Some(&b)) => self.spans.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Whether no other position took anything off: every column spans the stock's height.
    pub fn is_untouched(&self) -> bool {
        self.untouched
    }

    /// A height no carried material within the box from `lo` to `hi` (in the frame's plane)
    /// passes: the top of the highest interval of the columns the box meets, the stock's
    /// bottom where they hold none.
    pub fn top_in_box(&self, lo: Vec2, hi: Vec2) -> f64 {
        let (sr, ur) = self.basis.ranges(lo, hi);
        let (Some((k0, k1)), Some((j0, j1))) =
            (self.s.meeting(sr.0, sr.1), self.u.meeting(ur.0, ur.1))
        else {
            return self.floor;
        };
        let mut top = self.floor;
        for k in k0..=k1 {
            for j in j0..=j1 {
                if let Some(last) = self.spans(k, j).last() {
                    top = top.max(last[1]);
                }
            }
        }
        top
    }

    /// The height intervals of the column that holds `p` (in the frame's plane); the stock's
    /// whole height outside the grid, where the model says nothing.
    pub fn spans_at(&self, p: Vec2) -> &[[f64; 2]] {
        let (s, u) = self.basis.su(p);
        match (self.s.holding(s), self.u.holding(u)) {
            (Some(k), Some(j)) => self.spans(k, j),
            _ => std::slice::from_ref(&self.whole),
        }
    }

    /// The boundaries of the cells whose intervals `counts` rejects, as closed rings in the
    /// frame's plane; `None` when it accepts every cell, and no rings when it rejects all.
    pub(super) fn cleared_where(
        &self,
        counts: &dyn Fn(&[[f64; 2]]) -> bool,
    ) -> Option<Vec<Vec<Vec2>>> {
        let (ns, nu) = (self.s.n, self.u.n);
        let gone: Vec<bool> = (0..ns)
            .flat_map(|k| (0..nu).map(move |j| (k, j)))
            .map(|(k, j)| !counts(self.spans(k, j)))
            .collect();
        if !gone.contains(&true) {
            return None;
        }
        let is_gone = |k: isize, j: isize| -> bool {
            k >= 0
                && j >= 0
                && (k as usize) < ns
                && (j as usize) < nu
                && gone
                    .get(k as usize * nu + j as usize)
                    .copied()
                    .unwrap_or(false)
        };
        // Directed boundary edges, the cleared cell on the left, by their start vertex (at
        // most two leave a vertex: where two cleared cells touch by a corner).
        let vid = |k: usize, j: usize| k * (nu + 1) + j;
        let mut out: Vec<[u32; 2]> = vec![[u32::MAX; 2]; (ns + 1) * (nu + 1)];
        let mut add = |from: usize, to: usize| {
            if let Some(slot) = out
                .get_mut(from)
                .and_then(|s| s.iter_mut().find(|e| **e == u32::MAX))
            {
                *slot = to as u32;
            }
        };
        for k in 0..ns {
            for j in 0..nu {
                let (ki, ji) = (k as isize, j as isize);
                if !is_gone(ki, ji) {
                    continue;
                }
                if !is_gone(ki, ji - 1) {
                    add(vid(k, j), vid(k + 1, j));
                }
                if !is_gone(ki + 1, ji) {
                    add(vid(k + 1, j), vid(k + 1, j + 1));
                }
                if !is_gone(ki, ji + 1) {
                    add(vid(k + 1, j + 1), vid(k, j + 1));
                }
                if !is_gone(ki - 1, ji) {
                    add(vid(k, j + 1), vid(k, j));
                }
            }
        }
        let point = |v: usize| {
            self.basis
                .xy(self.s.edge(v / (nu + 1)), self.u.edge(v % (nu + 1)))
        };
        let mut rings = Vec::new();
        for start in 0..out.len() {
            while out
                .get(start)
                .is_some_and(|s| s.iter().any(|e| *e != u32::MAX))
            {
                // Follow the edges until the ring closes; every edge is used once.
                let mut ring: Vec<usize> = vec![start];
                let mut at = start;
                while let Some(next) = out.get_mut(at).and_then(|s| {
                    s.iter_mut().find(|e| **e != u32::MAX).map(|e| {
                        let to = *e as usize;
                        *e = u32::MAX;
                        to
                    })
                }) {
                    if next == start {
                        break;
                    }
                    ring.push(next);
                    at = next;
                }
                // Only the corners: a vertex on a straight run is left out.
                let n = ring.len();
                let step = |a: usize, b: usize| {
                    (b as isize - a as isize).signum() * {
                        if (b as isize - a as isize).unsigned_abs() > nu {
                            2
                        } else {
                            1
                        }
                    }
                };
                let corners: Vec<Vec2> = (0..n)
                    .filter_map(|i| {
                        let (p, c, x) = (
                            *ring.get((i + n - 1) % n)?,
                            *ring.get(i)?,
                            *ring.get((i + 1) % n)?,
                        );
                        (step(p, c) != step(c, x)).then(|| point(c))
                    })
                    .collect();
                if corners.len() >= 4 {
                    rings.push(corners);
                }
            }
        }
        Some(rings)
    }
}
