//! The radial engagement of the cutting moves, measured on the simulated stock (docs/oracle.md
//! §2 step 3c): how much of the front half of the cutter's edge stands in material while a
//! feed move cuts, its maximum per operation and where it occurs.
//!
//! Source: the engagement (immersion) angle of an end mill in pocket milling as defined by
//! H. S. Choy and K. W. Chan, "A corner-looping based tool path for pocket milling",
//! Computer-Aided Design 35 (2003) 155–166, and S.-H. Bae, K. Ko, B. H. Kim, B. K. Choi,
//! "Automatic feedrate adjustment for pocket machining", Computer-Aided Design 35 (2003)
//! 495–500: the angle of the cutter's circle that lies in the remaining material on the side the
//! tool moves toward, π for a full slot and arccos(1 − a/R) for a straight cut of radial depth
//! `a` with a tool of radius `R`. Here it is read off the heightmap, not computed from regions:
//! the oracle shares no code and no material model with the generators.
//!
//! **Definition.** A piece of a feed move (a line, or one chord of an arc) takes the tool tip
//! from `a` to `b` with the tool axis +Z. Where it travels in XY, with unit direction `d` and
//! left normal `n`, the *ring* at tip position `p` is the half circle of points
//! `p + (R + e)·(cos θ·d + sin θ·n)`, `θ ∈ [−90°, 90°]`: the front half of the cutter's edge,
//! moved outward by the edge offset `e = cell·√2/2`. A ring point is *engaged* when the stock
//! before the piece, in the cell that holds the point, stands more than the height noise above
//! the lowest point of the cutter's cylindrical flank there (`p.z + ρ`, `ρ` the corner radius: 0
//! for a flat end mill, `R` for a ball; for a cone cutter the cone height, where its body
//! starts). The engagement at `p` is the angle of the engaged ring
//! points; the piece's engagement is the largest over its positions.
//!
//! The front half of the ring is never reached by the piece's own sweep before the tool arrives
//! (for `u·d ≥ 0` and `τ > 0`, `|(R + e)·u + τ·d| > R`), so the stock before the piece is the
//! stock the edge meets. Arcs are measured chord by chord on the stock the chords before left.
//!
//! **Why the edge offset.** A cell is cut when its centre lies under the cutter, so the stock's
//! boundary is known to half a cell diagonal. A ring on the edge itself would read the cells
//! that the end of the move before has just cut as air, although the edge is entering material
//! there, and a slot cut by two collinear moves would read less than 180° at the start of the
//! second. With `e` equal to that half diagonal the cell of a ring point never has its centre
//! under the cutter at `p` or at any earlier position of the piece or of a collinear move
//! before it. The price is on the safe side: the reading is that of a cutter `e` larger. A
//! straight cut of radial depth `a` reads `arccos((R − a)/(R + e))` instead of
//! `arccos((R − a)/R)`, and the grid adds up to another half diagonal at each end of the
//! engaged arc. It reads high; it reads low by at most one ring step (below), apart from the
//! heightmap's stated blind spot, material that holds no cell centre.
//!
//! **Sampling.** Ring points every `π/n`, `n = ⌈4π·(R + e)/cell⌉` (a quarter cell apart or
//! less, at the middle of their interval, so a full slot reads exactly 180° and the angle is
//! resolved to `180°/n`: 0.24° for a 6 mm tool on 0.05 mm cells); positions along the piece at
//! most one cell of XY travel apart, both ends included. Deterministic: plain loops in a
//! fixed order, transcendental functions through `geom::m` (architecture §10).
//!
//! **What is measured.** Only pieces that remove material, and only where they travel in XY: a
//! move along the tool axis has no direction across it and is judged by the ramp-angle check.
//! Descending pieces (ramps and helices, which also cut with the end of the tool) are kept apart
//! from level and rising ones: an operation's `max` is over the level and rising pieces, its
//! `descending_max` over the others.

use crate::heightmap::Heightmap;
use crate::heightmap::Unsupported;
use crate::profile::CutterShape;
use crate::report::Finding;
use crate::report::Severity;
use crate::report::code;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use serde::Serialize;
use std::collections::BTreeMap;

/// The most operation spans one verification accepts (AGENTS.md rule 3).
pub const MAX_OP_SPANS: usize = 100_000;

/// The most ring points and the most positions along one piece. A tool or a move that needs
/// more is an `unsupported` finding, never a coarser measurement.
const MAX_RING: usize = 1 << 20;
const MAX_POSITIONS: usize = 1 << 22;

/// Ring points between two cancellation checkpoints.
const CHECK_EVERY: usize = 1 << 16;

/// The fewest ring points one thread takes of a block of positions: below it the hand-over
/// costs more than the work.
const MIN_POINTS_PER_THREAD: usize = 1 << 12;

/// The lines of the program one operation wrote: lines `first_line..=last_line` (1-based) of
/// file `file` of the sequence. The oracle has no job; the caller names the operations, and the
/// oracle reports the engagement of the cutting moves on those lines under `name`. Several spans
/// may share a name (an operation written to several stretches or files): they are one
/// operation in the report. Spans must not overlap.
#[derive(Debug, Clone, PartialEq)]
pub struct OpSpan {
    pub name: String,
    pub file: usize,
    pub first_line: usize,
    pub last_line: usize,
    /// The largest engagement the operation means to cut at (degrees, above 0 and at most 180),
    /// if it declares one. Spans of one name must agree on it.
    pub target_deg: Option<f64>,
}

/// An engagement with where it was measured.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EngagementAt {
    /// The engaged angle of the front half of the edge (degrees, 0 to 180).
    pub deg: f64,
    /// The highest stock above the flank's lowest point on the engaged arc (mm): how deep along
    /// the tool axis the edge cuts there.
    pub axial_depth_mm: f64,
    /// The mean of that height over the engaged arc (mm). Far below `axial_depth_mm` where
    /// most of the arc cuts shallow, as on the level turn after a helix.
    pub mean_axial_depth_mm: f64,
    pub file: usize,
    pub line: usize,
    pub column: usize,
    /// The tool tip (WCS, mm).
    pub at: [f64; 3],
}

/// The engagement of one operation's cutting moves.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpEngagement {
    /// The operation's name as the caller gave it; omitted for the moves outside every span.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Feed moves (G-code lines) with a measured piece: one that removes material and travels
    /// in XY.
    pub cutting_moves: u64,
    /// The largest engagement of the level and rising pieces; on equal angles the deeper cut,
    /// then the earlier one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<EngagementAt>,
    /// The largest engagement of the descending pieces (ramps, helices).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descending_max: Option<EngagementAt>,
    /// The operation's declared target (degrees).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_deg: Option<f64>,
    /// What `max` is compared with: the target plus the allowed excess.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_deg: Option<f64>,
    /// Feed moves whose level or rising pieces pass the limit.
    #[serde(skip_serializing_if = "is_zero")]
    pub moves_over_limit: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The engagement section of a report: present when the caller named operations.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngagementReport {
    /// The edge offset of the ring (mm): readings are those of a cutter this much larger.
    pub edge_offset_mm: f64,
    /// One entry per operation name, in the order the names first appear in the spans.
    pub operations: Vec<OpEngagement>,
    /// Cutting moves on lines outside every span, when there are any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside_operations: Option<OpEngagement>,
}

/// The ring's unit offsets for one tool radius: `(cos θ, sin θ)` at the middle of each of its
/// `n` intervals of `[−90°, 90°]`.
#[derive(Debug, Clone)]
struct Ring {
    radius: f64,
    points: Vec<(f64, f64)>,
}

impl Ring {
    fn new(tool_radius: f64, cell: f64) -> Result<Ring, Unsupported> {
        let radius = tool_radius + edge_offset(cell);
        let n = (4.0 * m::PI * radius / cell).ceil();
        if !(n.is_finite() && n >= 1.0 && n <= MAX_RING as f64) {
            return Err(Unsupported {
                code: code::UNSUPPORTED,
                message: format!(
                    "the engagement ring of a tool of radius {tool_radius} mm needs more than {MAX_RING} points at {cell} mm cells"
                ),
            });
        }
        let n = n as usize;
        let step = m::PI / n as f64;
        let points = (0..n)
            .map(|i| {
                let theta = -0.5 * m::PI + (i as f64 + 0.5) * step;
                (m::cos(theta), m::sin(theta))
            })
            .collect();
        Ok(Ring { radius, points })
    }
}

/// The edge offset `e` for a cell size: half the cell's diagonal.
pub fn edge_offset(cell: f64) -> f64 {
    cell * std::f64::consts::SQRT_2 / 2.0
}

/// The largest engagement of one piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PieceMax {
    pub deg: f64,
    pub axial_depth: f64,
    /// The mean height of the engaged stock above the flank's lowest point.
    pub mean_axial_depth: f64,
    /// The tool tip where it was measured.
    pub at: Vec3,
    /// Whether the piece descends along the tool axis.
    pub descending: bool,
}

/// Why a piece has no measurement.
#[derive(Debug, Clone, PartialEq)]
pub enum PieceError {
    Cancelled,
    Unsupported(Unsupported),
}

impl From<Unsupported> for PieceError {
    fn from(u: Unsupported) -> Self {
        PieceError::Unsupported(u)
    }
}

impl From<Cancelled> for PieceError {
    fn from(_: Cancelled) -> Self {
        PieceError::Cancelled
    }
}

/// The largest engagement of the cutter moving from `a` to `b` (tool axis +Z) on the stock
/// `hm` as it is (the stock before the piece), or `None` for a piece without XY travel or
/// wholly away from the stock. `noise` is the height (mm) stock must stand above the flank's
/// lowest point to count.
pub fn piece_max(
    hm: &Heightmap,
    shape: &CutterShape,
    a: Vec3,
    b: Vec3,
    noise: f64,
    cancel: &Cancel,
) -> Result<Option<PieceMax>, PieceError> {
    let ring = Ring::new(shape.radius(), hm.grid.cell)?;
    measure(hm, shape, &ring, a, b, noise, cancel)
}

fn measure(
    hm: &Heightmap,
    shape: &CutterShape,
    ring: &Ring,
    a: Vec3,
    b: Vec3,
    noise: f64,
    cancel: &Cancel,
) -> Result<Option<PieceMax>, PieceError> {
    let g = hm.grid;
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let len = (ex * ex + ey * ey).sqrt();
    if !(len.is_finite() && len > 0.0 && a.is_finite() && b.is_finite()) {
        return Ok(None);
    }
    let (dx, dy) = (ex / len, ey / len);
    let (nx, ny) = (-dy, dx);
    // Only positions whose ring can reach the grid matter: clip the piece to the grid's box
    // grown by the ring radius, so the number of positions is bounded by the grid.
    let x0 = g.i0 as f64 * g.cell - ring.radius;
    let x1 = (g.i0 as f64 + g.nx as f64) * g.cell + ring.radius;
    let y0 = g.j0 as f64 * g.cell - ring.radius;
    let y1 = (g.j0 as f64 + g.ny as f64) * g.cell + ring.radius;
    let Some((t0, t1)) =
        clip(a.x, ex, x0, x1, 0.0, 1.0).and_then(|(lo, hi)| clip(a.y, ey, y0, y1, lo, hi))
    else {
        return Ok(None);
    };
    let steps = ((t1 - t0) * len / g.cell).ceil().max(1.0);
    if !(steps.is_finite() && steps <= MAX_POSITIONS as f64) {
        return Err(Unsupported {
            code: code::UNSUPPORTED,
            message: format!(
                "a feed move crosses the stock over {} mm, more than {MAX_POSITIONS} engagement positions at {} mm cells",
                (t1 - t0) * len,
                g.cell
            ),
        }
        .into());
    }
    let steps = steps as usize;
    let n = ring.points.len();
    let flank = shape.flank_base();
    let bottom = hm.bottom();
    let position = |k: usize| -> Vec3 {
        let t = t0 + (t1 - t0) * (k as f64 / steps as f64);
        Vec3::new(a.x + t * ex, a.y + t * ey, a.z + t * (b.z - a.z))
    };
    // One position: how many ring points stand in stock, the highest of them above the flank's
    // lowest point, and the sum of their heights above it. A pure function of `k` and the stock.
    let at_position = |k: usize| -> (usize, f64, f64) {
        let p = position(k);
        let floor = p.z + flank + noise;
        let mut engaged = 0usize;
        let mut depth = 0.0f64;
        // Summed in the ring's fixed order (architecture §10).
        let mut depth_sum = 0.0f64;
        for &(c, s) in &ring.points {
            let x = p.x + ring.radius * (c * dx + s * nx);
            let y = p.y + ring.radius * (c * dy + s * ny);
            let Some(h) = g
                .cell_of(x, y)
                .and_then(|(i, j)| hm.cell(i, j))
                .map(|(h, _)| f64::from(h))
            else {
                continue;
            };
            if h > bottom && h > floor {
                engaged += 1;
                depth = depth.max(h - (p.z + flank));
                depth_sum += h - (p.z + flank);
            }
        }
        (engaged, depth, depth_sum)
    };
    // The positions between two checkpoints are measured together (on several cores, `par`) and
    // compared in their order; the checkpoints are where a loop over the positions has them.
    let per_check = CHECK_EVERY.div_ceil(n.max(1)).max(1);
    let min_len = (MIN_POINTS_PER_THREAD / n.max(1)).max(1);
    let mut best: Option<(usize, f64, f64, Vec3)> = None;
    let mut k0 = 0usize;
    while k0 <= steps {
        let count = per_check.min(steps - k0 + 1);
        let mut consider = |k: usize, (engaged, depth, depth_sum): (usize, f64, f64)| {
            if engaged > 0
                && best.is_none_or(|(e, d, _, _)| engaged > e || (engaged == e && depth > d))
            {
                best = Some((engaged, depth, depth_sum / engaged as f64, position(k)));
            }
        };
        if crate::par::threads() == 1 || count < min_len.saturating_mul(2) {
            // Too little for a hand-over: each position is compared as it is measured.
            for k in k0..k0 + count {
                consider(k, at_position(k));
            }
        } else {
            let block = crate::par::map(count, min_len, |i| at_position(k0 + i));
            for (i, at) in block.into_iter().enumerate() {
                consider(k0 + i, at);
            }
        }
        k0 += count;
        if count == per_check {
            cancel.check()?;
        }
    }
    let (engaged, axial_depth, mean_axial_depth, at) = best.unwrap_or((0, 0.0, 0.0, a));
    Ok(Some(PieceMax {
        deg: engaged as f64 * 180.0 / n as f64,
        axial_depth,
        mean_axial_depth,
        at,
        descending: b.z < a.z,
    }))
}

/// The part `[lo, hi]` of the parameter interval on which `p + t·e` lies in `[min, max]`.
fn clip(p: f64, e: f64, min: f64, max: f64, lo: f64, hi: f64) -> Option<(f64, f64)> {
    if e == 0.0 {
        return (min <= p && p <= max).then_some((lo, hi));
    }
    let (ta, tb) = ((min - p) / e, (max - p) / e);
    let (ta, tb) = (ta.min(tb), ta.max(tb));
    let (lo, hi) = (lo.max(ta), hi.min(tb));
    (lo <= hi).then_some((lo, hi))
}

/// One operation's running maxima.
#[derive(Debug, Clone, Default)]
struct Acc {
    cutting_moves: u64,
    max: Option<EngagementAt>,
    descending_max: Option<EngagementAt>,
    moves_over_limit: u64,
    /// The last move counted in `cutting_moves`, and in `moves_over_limit`.
    last_counted: Option<(usize, usize, usize)>,
    last_over: Option<(usize, usize, usize)>,
}

fn better(new: &EngagementAt, old: Option<&EngagementAt>) -> bool {
    old.is_none_or(|o| {
        new.deg > o.deg || (new.deg == o.deg && new.axial_depth_mm > o.axial_depth_mm)
    })
}

/// The engagement measurement of one run: the caller's operations and their maxima.
#[derive(Debug, Clone)]
pub(crate) struct Meter {
    /// (file, first line, last line, operation index), sorted, disjoint.
    spans: Vec<(usize, usize, usize, usize)>,
    /// Name and target per operation, in first-appearance order.
    ops: Vec<(String, Option<f64>)>,
    acc: Vec<Acc>,
    outside: Acc,
    /// Rings by the bits of the tool radius.
    rings: BTreeMap<u64, Ring>,
    /// The move being simulated: file, line, column.
    pub(crate) current: (usize, usize, usize),
    /// A tool or move too large to measure was reported (once per run).
    unsupported_reported: bool,
    /// `tol.engagement_over_target_deg`.
    over_target_deg: f64,
}

impl Meter {
    /// Checks the spans and builds the meter; an invalid span is an error message for an
    /// `invalid_input` finding.
    pub(crate) fn new(
        spans: &[OpSpan],
        files: usize,
        over_target_deg: f64,
    ) -> Result<Meter, String> {
        if spans.len() > MAX_OP_SPANS {
            return Err(format!(
                "{} operation spans are more than {MAX_OP_SPANS}",
                spans.len()
            ));
        }
        let mut ops: Vec<(String, Option<f64>)> = Vec::new();
        let mut index: BTreeMap<&str, usize> = BTreeMap::new();
        let mut sorted: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(spans.len());
        for s in spans {
            if s.file >= files {
                return Err(format!(
                    "the span of operation {:?} names file {}, but the sequence has {files} file(s)",
                    s.name, s.file
                ));
            }
            if s.first_line == 0 || s.first_line > s.last_line {
                return Err(format!(
                    "the span of operation {:?} runs from line {} to line {}",
                    s.name, s.first_line, s.last_line
                ));
            }
            if s.target_deg
                .is_some_and(|t| !(t.is_finite() && t > 0.0 && t <= 180.0))
            {
                return Err(format!(
                    "the engagement target of operation {:?} must be above 0° and at most 180°",
                    s.name
                ));
            }
            let k = match index.get(s.name.as_str()) {
                Some(&k) => {
                    if ops.get(k).is_some_and(|o| o.1 != s.target_deg) {
                        return Err(format!(
                            "the spans of operation {:?} name different engagement targets",
                            s.name
                        ));
                    }
                    k
                }
                None => {
                    let k = ops.len();
                    ops.push((s.name.clone(), s.target_deg));
                    index.insert(s.name.as_str(), k);
                    k
                }
            };
            sorted.push((s.file, s.first_line, s.last_line, k));
        }
        sorted.sort();
        for w in sorted.windows(2) {
            if let [a, b] = w
                && a.0 == b.0
                && b.1 <= a.2
            {
                return Err(format!(
                    "operation spans overlap at line {} of file {}",
                    b.1, a.0
                ));
            }
        }
        Ok(Meter {
            spans: sorted,
            acc: vec![Acc::default(); ops.len()],
            ops,
            outside: Acc::default(),
            rings: BTreeMap::new(),
            current: (0, 0, 0),
            unsupported_reported: false,
            over_target_deg,
        })
    }

    /// The operation of a line, if a span holds it.
    /// The name of the operation whose span holds line `line` of file `file`, if any.
    pub(crate) fn op_name(&self, file: usize, line: usize) -> Option<&str> {
        let o = self.op_of(file, line)?;
        self.ops.get(o).map(|(name, _)| name.as_str())
    }

    fn op_of(&self, file: usize, line: usize) -> Option<usize> {
        let k = self
            .spans
            .partition_point(|s| (s.0, s.1) <= (file, line))
            .checked_sub(1)?;
        let s = self.spans.get(k)?;
        (s.0 == file && s.1 <= line && line <= s.2).then_some(s.3)
    }

    /// Measures a piece of the current move on the stock before it. `Ok(None)`: nothing to
    /// record. An `Unsupported` is returned once per run, then `Ok(None)`.
    pub(crate) fn before_piece(
        &mut self,
        hm: &Heightmap,
        shape: &CutterShape,
        a: Vec3,
        b: Vec3,
        noise: f64,
        cancel: &Cancel,
    ) -> Result<Option<PieceMax>, PieceError> {
        let key = shape.radius().to_bits();
        let ring = match self.rings.entry(key) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                match Ring::new(shape.radius(), hm.grid.cell) {
                    Ok(r) => e.insert(r),
                    Err(u) => {
                        if self.unsupported_reported {
                            return Ok(None);
                        }
                        self.unsupported_reported = true;
                        return Err(PieceError::Unsupported(u));
                    }
                }
            }
        };
        let reported = &mut self.unsupported_reported;
        match measure(hm, shape, ring, a, b, noise, cancel) {
            Err(PieceError::Unsupported(_)) if *reported => Ok(None),
            Err(PieceError::Unsupported(u)) => {
                *reported = true;
                Err(PieceError::Unsupported(u))
            }
            r => r,
        }
    }

    /// Records a measured piece of the current move that removed material.
    pub(crate) fn record(&mut self, piece: &PieceMax) {
        let (file, line, column) = self.current;
        let op = self.op_of(file, line);
        let limit = op
            .and_then(|k| self.ops.get(k))
            .and_then(|o| o.1)
            .map(|t| t + self.over_target_deg);
        let acc = match op.and_then(|k| self.acc.get_mut(k)) {
            Some(a) => a,
            None => &mut self.outside,
        };
        if acc.last_counted != Some((file, line, column)) {
            acc.last_counted = Some((file, line, column));
            acc.cutting_moves = acc.cutting_moves.saturating_add(1);
        }
        let e = EngagementAt {
            deg: piece.deg,
            axial_depth_mm: piece.axial_depth,
            mean_axial_depth_mm: piece.mean_axial_depth,
            file,
            line,
            column,
            at: [piece.at.x, piece.at.y, piece.at.z],
        };
        if piece.descending {
            if better(&e, acc.descending_max.as_ref()) {
                acc.descending_max = Some(e);
            }
            return;
        }
        if better(&e, acc.max.as_ref()) {
            acc.max = Some(e);
        }
        if limit.is_some_and(|l| piece.deg > l) && acc.last_over != Some((file, line, column)) {
            acc.last_over = Some((file, line, column));
            acc.moves_over_limit = acc.moves_over_limit.saturating_add(1);
        }
    }

    /// The report section and the findings: one `engagement_over_target` per operation whose
    /// maximum passes its limit, at the place of the maximum.
    pub(crate) fn finish(self, cell: f64) -> (EngagementReport, Vec<Finding>) {
        let mut findings = Vec::new();
        let over = self.over_target_deg;
        let entry = |name: Option<String>, target: Option<f64>, a: Acc| OpEngagement {
            name,
            cutting_moves: a.cutting_moves,
            max: a.max,
            descending_max: a.descending_max,
            target_deg: target,
            limit_deg: target.map(|t| t + over),
            moves_over_limit: a.moves_over_limit,
        };
        let mut operations = Vec::with_capacity(self.ops.len());
        for ((name, target), acc) in self.ops.into_iter().zip(self.acc) {
            let op = entry(Some(name), target, acc);
            if let (Some(mx), Some(limit), Some(target)) = (op.max, op.limit_deg, op.target_deg)
                && mx.deg > limit
            {
                findings.push(
                    // A warning (D71): the target is the operation's aim, not a limit of the tool.
                    Finding::new(
                        code::ENGAGEMENT_OVER_TARGET,
                        Severity::Warn,
                        format!(
                            "operation {:?} cuts at {}° of radial engagement, {} mm deep, above its target {}° by more than {}° ({} move(s))",
                            op.name.as_deref().unwrap_or(""),
                            mx.deg,
                            mx.axial_depth_mm,
                            target,
                            over,
                            op.moves_over_limit
                        ),
                    )
                    .at_line(mx.file, mx.line, mx.column)
                    .point(mx.at[0], mx.at[1], mx.at[2])
                    .value(mx.deg)
                    .limit(limit),
                );
            }
            operations.push(op);
        }
        let outside = (self.outside.cutting_moves > 0).then(|| entry(None, None, self.outside));
        (
            EngagementReport {
                edge_offset_mm: edge_offset(cell),
                operations,
                outside_operations: outside,
            },
            findings,
        )
    }
}
