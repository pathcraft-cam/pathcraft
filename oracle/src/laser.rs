//! Laser programs (docs/oracle.md §2b, roadmap M5.11): the inputs a laser program is judged
//! with, the head's clearance from the part, and the burnt track against the drawing.
//!
//! The run itself is [`crate::verify::verify_laser`]: the reader in laser mode (`S` is power,
//! M4 dynamic power, M5 off), the static checks every program gets (preamble, feeds, envelope,
//! start position, fixtures), and in place of the cutter's simulation:
//! * **Beam off on every rapid and at the end.** The beam is on while M3 or M4 is active with
//!   S above 0. A rapid with the beam on is `beam_on_rapid`, the beam still on at M2/M30 or at
//!   the end of a file is `beam_on_at_end`; both block. The program has to say it (S0 or M5):
//!   a controller's laser mode that darkens rapids by itself is configuration the text does
//!   not show.
//! * **Power within range.** Every power commanded with the beam on, `S / s_full`, lies in the
//!   machine's range and in the laser head's (`power_limit`, block).
//! * **No plunge semantics.** A laser removes nothing the oracle models: a move along Z changes
//!   the focus height, which may follow a surface, and is no plunge, ramp or cut. What can
//!   crash is the head: the column of the spot's radius from `focus_distance` above the focus
//!   upward must not enter the part (`head_contact`, block; exact, through the exact part
//!   check's depth of a flat column, and for a rapid over its dog-leg box at the lower height).
//! * **The burnt track against the drawing.** Every burning move (a feed move with the beam on;
//!   an arc as its chords) is sampled every tenth of the track tolerance; a sample whose
//!   distance from the drawing (the drawn lines, or inside a filled region) exceeds the track
//!   tolerance is `burn_outside` (block, the worst per line). Between samples the distance
//!   changes by at most half the spacing, so a stray of at most `tolerance + spacing / 2`
//!   (plus the chord error on arcs) can pass unseen; the report states it. The drawing burnt:
//!   drawn lines sampled every quarter spot, filled regions on a grid of half the spot, each
//!   point burnt when a burning move passes within half the spot plus the tolerance; what is
//!   not is `unburnt` (warn) and the coverage metric.
//!
//! Source: no algorithm beyond elementary geometry (point-segment distance, even-odd point in
//! polygon, Sutherland–Hodgman clipping: CACM 17(1), 1974) and Lipschitz sampling; the laser's
//! semantics (M4 dynamic power, S as power, the beam off with S0 or M5) from the GRBL v1.1
//! laser mode documentation (controller documentation, not source).

use crate::exact::ExactPart;
use crate::fk::PoseSegment;
use crate::profile::CutterShape;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_tool::Laser;
use std::collections::BTreeMap;

/// The most samples of burning moves or of the drawing one judgement takes; past it the track
/// is `unsupported`, never judged coarser.
pub const MAX_SAMPLES: u64 = 1 << 26;
/// The most grid cells the segment indexes register.
const MAX_REGISTRATIONS: usize = 1 << 25;

/// A line of the drawing the beam follows on its centre.
#[derive(Debug, Clone, PartialEq)]
pub struct LaserLine {
    pub points: Vec<Vec2>,
    /// Closed back to its first point.
    pub closed: bool,
}

/// What a laser program is judged with besides [`crate::VerifyInput`] (whose tools, spindle
/// range and stock are not used: the head and the power come from here).
#[derive(Debug, Clone, PartialEq)]
pub struct LaserInput {
    /// The laser head's data (spot, focus distance, power range), read as data.
    pub head: Laser,
    /// The controller's S value of full power (the machine's `laser.s_full`).
    pub s_full: f64,
    /// The machine's power range, fractions of full power.
    pub power_min: f64,
    pub power_max: f64,
    /// The drawing in the WCS's XY plane: lines followed on centre, regions filled (even-odd).
    pub lines: Vec<LaserLine>,
    pub fills: Vec<Vec<Vec2>>,
}

impl LaserInput {
    /// The oracle's own checks of the laser data (no `pathcraft-tool` helper): `Err` names the
    /// first problem.
    pub fn check(&self) -> Result<(), String> {
        let h = &self.head;
        let fin_pos = |name: &str, x: f64| {
            if x.is_finite() && x > 0.0 && x < 1e6 {
                Ok(())
            } else {
                Err(format!("{name} must be finite and above 0, is {x}"))
            }
        };
        fin_pos("laser spot_d", h.spot_d)?;
        fin_pos("laser focus_distance", h.focus_distance)?;
        fin_pos("s_full", self.s_full)?;
        for (who, lo, hi) in [
            ("the laser head's", h.power_min, h.power_max),
            ("the machine's", self.power_min, self.power_max),
        ] {
            if !(lo.is_finite() && hi.is_finite() && 0.0 <= lo && lo <= hi && hi > 0.0 && hi <= 1.0)
            {
                return Err(format!(
                    "{who} power range {lo} to {hi} is not a range of fractions within 0 to 1"
                ));
            }
        }
        let fin = |p: &Vec2| p.x.is_finite() && p.y.is_finite();
        for (i, l) in self.lines.iter().enumerate() {
            if l.points.is_empty() || !l.points.iter().all(fin) {
                return Err(format!("drawing line {i} is empty or not finite"));
            }
        }
        for (i, r) in self.fills.iter().enumerate() {
            if r.len() < 3 || !r.iter().all(fin) {
                return Err(format!(
                    "filled region ring {i} needs at least 3 finite points"
                ));
            }
        }
        Ok(())
    }

    /// Whether a power (fraction of full power) may burn: within both ranges.
    pub fn power_ok(&self, p: f64) -> bool {
        let h = &self.head;
        p.is_finite()
            && p >= self.power_min
            && p <= self.power_max
            && p >= h.power_min
            && p <= h.power_max
    }

    /// The head as a column: the spot's radius from the head's lowest point up without end.
    pub fn head_column(&self) -> CutterShape {
        let r = (self.head.spot_d / 2.0).max(1e-6);
        CutterShape::Flat {
            radius: r,
            flute_length: 1e6,
            shank_radius: r,
        }
    }
}

/// How deep the head enters the part along a feed move with the focus going `a → b` (exact
/// part check of the head column lifted by `focus_distance`), if more than `noise`.
pub fn head_depth(
    exact: &ExactPart,
    laser: &LaserInput,
    a: Vec3,
    b: Vec3,
    noise: f64,
) -> Option<(f64, Vec3)> {
    let up = Vec3::new(0.0, 0.0, laser.head.focus_distance);
    let seg = PoseSegment {
        from: Pose::new(a + up, UnitVec3::Z),
        to: Pose::new(b + up, UnitVec3::Z),
    };
    match exact.gouge(&laser.head_column(), &seg, noise) {
        Ok(Some(g)) => Some((g.depth, g.at - up)),
        _ => None,
    }
}

/// The highest point of the part over the box `[x0, x1] × [y0, y1]`: per triangle meeting the
/// box, the triangle clipped to it in XY, whose highest point is a vertex of the clipped
/// polygon (a plane's maximum over a convex polygon). `None` when no triangle meets the box.
pub fn part_top_in_box(exact: &ExactPart, x0: f64, x1: f64, y0: f64, y1: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    exact.bvh().for_each_overlapping(
        Vec3::new(x0, y0, f64::NEG_INFINITY),
        Vec3::new(x1, y1, f64::INFINITY),
        |t| {
            let mut poly: Vec<Vec3> = t.to_vec();
            for (axis, k, keep_above) in
                [(0, x0, true), (0, x1, false), (1, y0, true), (1, y1, false)]
            {
                poly = clip_xy(&poly, axis, k, keep_above);
                if poly.is_empty() {
                    return;
                }
            }
            for p in poly {
                best = Some(best.map_or(p.z, |b| b.max(p.z)));
            }
        },
    );
    best
}

/// Sutherland–Hodgman against `x ≥ k` / `x ≤ k` (`axis` 0) or the same in y (`axis` 1).
fn clip_xy(poly: &[Vec3], axis: usize, k: f64, keep_above: bool) -> Vec<Vec3> {
    let coord = |p: &Vec3| if axis == 0 { p.x } else { p.y };
    let inside = |p: &Vec3| {
        if keep_above {
            coord(p) >= k
        } else {
            coord(p) <= k
        }
    };
    let n = poly.len();
    let mut out = Vec::with_capacity(n + 2);
    for i in 0..n {
        let (Some(p), Some(q)) = (poly.get(i), poly.get((i + 1) % n)) else {
            continue;
        };
        let (pi, qi) = (inside(p), inside(q));
        if pi {
            out.push(*p);
        }
        if pi != qi {
            let s = (k - coord(p)) / (coord(q) - coord(p));
            out.push(*p + (*q - *p) * s);
        }
    }
    out
}

/// One burning piece: the focus from `a` to `b` (a line, or one chord of an arc), and where the
/// program commands it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BurnPiece {
    pub a: Vec3,
    pub b: Vec3,
    pub file: usize,
    pub line: usize,
    pub column: usize,
}

/// Segments in a uniform grid of cell `g`: every cell a segment passes through lists it, so the
/// 3 × 3 cells around a point hold every segment within `g` of it.
pub(crate) struct SegIndex {
    g: f64,
    segs: Vec<(Vec2, Vec2)>,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
}

impl SegIndex {
    pub(crate) fn new(g: f64, segs: Vec<(Vec2, Vec2)>) -> Result<SegIndex, String> {
        let mut cells: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        let mut regs = 0usize;
        let key = |v: f64| (v / g).floor();
        for (n, &(a, b)) in segs.iter().enumerate() {
            let (j0, j1) = (key(a.y.min(b.y)), key(a.y.max(b.y)));
            if !(j0.is_finite() && j1.is_finite() && j0.abs() < 1e15 && j1.abs() < 1e15) {
                return Err("a drawing or track coordinate is too large".to_owned());
            }
            for j in j0 as i64..=j1 as i64 {
                // The segment's x-range within the row's band.
                let (ylo, yhi) = (j as f64 * g, (j + 1) as f64 * g);
                let x_at = |y: f64| {
                    if b.y == a.y {
                        a.x
                    } else {
                        a.x + (y.clamp(a.y.min(b.y), a.y.max(b.y)) - a.y) / (b.y - a.y)
                            * (b.x - a.x)
                    }
                };
                let (xa, xb) = if b.y == a.y {
                    (a.x.min(b.x), a.x.max(b.x))
                } else {
                    let (u, v) = (x_at(ylo), x_at(yhi));
                    (u.min(v), u.max(v))
                };
                for i in key(xa) as i64..=key(xb) as i64 {
                    regs += 1;
                    if regs > MAX_REGISTRATIONS {
                        return Err(format!(
                            "the drawing or the track needs more than {MAX_REGISTRATIONS} index cells"
                        ));
                    }
                    cells.entry((i, j)).or_default().push(n);
                }
            }
        }
        Ok(SegIndex { g, segs, cells })
    }

    /// The distance from `p` to the nearest segment, when one lies within `g`; else `None`.
    pub(crate) fn near(&self, p: Vec2) -> Option<f64> {
        let (i, j) = ((p.x / self.g).floor() as i64, (p.y / self.g).floor() as i64);
        let mut best: Option<f64> = None;
        for dj in -1..=1 {
            for di in -1..=1 {
                for &n in self.cells.get(&(i + di, j + dj)).into_iter().flatten() {
                    if let Some(&(a, b)) = self.segs.get(n) {
                        let d = point_segment(p, a, b);
                        best = Some(best.map_or(d, |x: f64| x.min(d)));
                    }
                }
            }
        }
        best.filter(|&d| d <= self.g)
    }

    /// The segments within `r` of `p` (`r` at most the cell `g`), in index order, each once.
    pub(crate) fn within(&self, p: Vec2, r: f64) -> Vec<usize> {
        let (i, j) = ((p.x / self.g).floor() as i64, (p.y / self.g).floor() as i64);
        let mut out = Vec::new();
        for dj in -1..=1 {
            for di in -1..=1 {
                for &n in self.cells.get(&(i + di, j + dj)).into_iter().flatten() {
                    if let Some(&(a, b)) = self.segs.get(n)
                        && point_segment(p, a, b) <= r
                    {
                        out.push(n);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

fn point_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let e = b - a;
    let ee = e.x * e.x + e.y * e.y;
    let t = if ee > 0.0 {
        (((p.x - a.x) * e.x + (p.y - a.y) * e.y) / ee).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (a.x + t * e.x - p.x, a.y + t * e.y - p.y);
    (dx * dx + dy * dy).sqrt()
}

/// Even-odd inside test of the filled regions, with the ring edges banded by y.
pub(crate) struct Fills {
    band: f64,
    edges: Vec<(Vec2, Vec2)>,
    rows: BTreeMap<i64, Vec<usize>>,
}

impl Fills {
    pub(crate) fn new(rings: &[Vec<Vec2>], band: f64) -> Result<Fills, String> {
        let mut edges = Vec::new();
        for r in rings {
            for k in 0..r.len() {
                if let (Some(&a), Some(&b)) = (r.get(k), r.get((k + 1) % r.len())) {
                    edges.push((a, b));
                }
            }
        }
        let mut rows: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        let mut regs = 0usize;
        for (n, &(a, b)) in edges.iter().enumerate() {
            let (j0, j1) = ((a.y.min(b.y) / band).floor(), (a.y.max(b.y) / band).floor());
            if !(j0.abs() < 1e15 && j1.abs() < 1e15) {
                return Err("a filled region's coordinate is too large".to_owned());
            }
            for j in j0 as i64..=j1 as i64 {
                regs += 1;
                if regs > MAX_REGISTRATIONS {
                    return Err("the filled regions need too many index rows".to_owned());
                }
                rows.entry(j).or_default().push(n);
            }
        }
        Ok(Fills { band, edges, rows })
    }

    pub(crate) fn inside(&self, p: Vec2) -> bool {
        let j = (p.y / self.band).floor() as i64;
        let mut inside = false;
        for &n in self.rows.get(&j).into_iter().flatten() {
            let Some(&(a, b)) = self.edges.get(n) else {
                continue;
            };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

/// The cell of the drawing's indexes: the larger of 10 × the track tolerance, the spot and
/// 0.5 mm (§2b item 5).
pub(crate) fn index_cell(tol: f64, spot: f64) -> f64 {
    (10.0 * tol).max(spot).max(0.5)
}

/// A drawn line's segments: its edges (the closing one when closed), a single point as a
/// segment of length 0.
pub(crate) fn line_segments(l: &LaserLine) -> Vec<(Vec2, Vec2)> {
    let n = l.points.len();
    let last = if l.closed { n } else { n.saturating_sub(1) };
    let mut out = Vec::new();
    for k in 0..last {
        if let (Some(&a), Some(&b)) = (l.points.get(k), l.points.get((k + 1) % n)) {
            out.push((a, b));
        }
    }
    if n == 1
        && let Some(&a) = l.points.first()
    {
        out.push((a, a));
    }
    out
}

/// The edges of the filled regions' rings.
pub(crate) fn fill_edges(laser: &LaserInput) -> Vec<(Vec2, Vec2)> {
    laser
        .fills
        .iter()
        .flat_map(|r| {
            (0..r.len()).filter_map(move |k| Some((*r.get(k)?, *r.get((k + 1) % r.len())?)))
        })
        .collect()
}

/// What the track judgement found.
#[derive(Debug, Clone, Default)]
pub struct TrackResult {
    /// Per (file, line): the farthest sample from the drawing, past the tolerance: distance
    /// (a lower bound when `exact` is false), where, column.
    pub outside: BTreeMap<(usize, usize), (f64, Vec3, usize, bool)>,
    /// The farthest any burning sample lies from the drawing (mm; capped at the index cell).
    pub off_track: f64,
    /// The drawing's burnt share (%), and what is not burnt: line length (mm) and fill area
    /// (mm²), with one place of it.
    pub coverage_pct: f64,
    pub unburnt_length: f64,
    pub unburnt_area: f64,
    pub unburnt_at: Option<Vec2>,
    /// Sampling bound: how far a stray between two samples can pass unseen (mm).
    pub sampling_mm: f64,
}

/// The burnt track against the drawing (module docs). `Err(Ok(message))`: the track cannot be
/// judged within the bounds (`unsupported`); `Err(Err(Cancelled))`: cancelled.
///
/// `period` (M7.22): the drawing and the pieces lie in a wrapped drawing's unrolled plane, whose
/// `y` (the arc length `s`) repeats every `period`. Each piece is shifted by whole periods so
/// its middle lies within half a period of the drawing's middle in `y`, and every distance is
/// the least over the point and its copies one period either way, so a piece or a line that
/// crosses the seam is judged against the drawing on both sides of it.
pub fn judge_track(
    pieces: &[BurnPiece],
    laser: &LaserInput,
    tol: f64,
    period: Option<f64>,
    cancel: &Cancel,
) -> Result<TrackResult, Result<String, Cancelled>> {
    let period = period.filter(|c| c.is_finite() && *c > 0.0);
    let shifted: Vec<BurnPiece>;
    let pieces: &[BurnPiece] = match period {
        None => pieces,
        Some(c) => {
            let ys = laser
                .lines
                .iter()
                .flat_map(|l| l.points.iter())
                .chain(laser.fills.iter().flatten())
                .map(|p| p.y);
            let (lo, hi) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), y| {
                (l.min(y), h.max(y))
            });
            let mid = if lo <= hi { 0.5 * (lo + hi) } else { 0.0 };
            shifted = pieces
                .iter()
                .map(|p| {
                    let k = ((0.5 * (p.a.y + p.b.y) - mid) / c).round();
                    let d = Vec3::new(0.0, k * c, 0.0);
                    BurnPiece {
                        a: p.a - d,
                        b: p.b - d,
                        ..*p
                    }
                })
                .collect();
            &shifted
        }
    };
    let copies: Vec<f64> = match period {
        None => vec![0.0],
        Some(c) => vec![0.0, c, -c],
    };
    let spot = laser.head.spot_d;
    let g = index_cell(tol, spot);
    let flat = |v: Vec3| Vec2::new(v.x, v.y);
    let drawn: Vec<(Vec2, Vec2)> = laser.lines.iter().flat_map(line_segments).collect();
    let fill_edges = fill_edges(laser);
    let lines = SegIndex::new(g, drawn.clone()).map_err(Ok)?;
    let fill_index = SegIndex::new(g, fill_edges).map_err(Ok)?;
    let fills = Fills::new(&laser.fills, g).map_err(Ok)?;
    let mut out = TrackResult::default();
    // Off the drawing: the distance to the drawn lines, or to a filled region (0 inside).
    let off_one = |p: Vec2| -> Option<f64> {
        if fills.inside(p) {
            return Some(0.0);
        }
        match (lines.near(p), fill_index.near(p)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    };
    let off = |p: Vec2| -> Option<f64> {
        copies
            .iter()
            .filter_map(|&dy| off_one(Vec2::new(p.x, p.y + dy)))
            .reduce(f64::min)
    };
    let h = tol / 10.0;
    out.sampling_mm = h / 2.0;
    let mut samples = 0u64;
    let mut budget = |n: u64| -> Result<(), Result<String, Cancelled>> {
        samples = samples.saturating_add(n);
        if samples > MAX_SAMPLES {
            return Err(Ok(format!(
                "the laser track needs more than {MAX_SAMPLES} samples"
            )));
        }
        Ok(())
    };
    for (k, p) in pieces.iter().enumerate() {
        if k % 1024 == 1023 {
            cancel.check().map_err(Err)?;
        }
        let len = (flat(p.b) - flat(p.a)).length();
        let n = (len / h).ceil();
        if !n.is_finite() {
            return Err(Ok("a burning move is not finite".to_owned()));
        }
        let n = n.max(1.0) as u64;
        budget(n + 1)?;
        for s in 0..=n {
            let t = s as f64 / n as f64;
            let c = p.a + (p.b - p.a) * t;
            let (d, exact) = match off(flat(c)) {
                Some(d) => (d, true),
                None => (g, false),
            };
            out.off_track = out.off_track.max(d);
            if d > tol {
                let e = out
                    .outside
                    .entry((p.file, p.line))
                    .or_insert((0.0, c, p.column, exact));
                if d > e.0 {
                    *e = (d, c, p.column, exact);
                }
            }
        }
    }
    // The drawing burnt: within half the spot plus the tolerance of a burning move.
    let burnt =
        SegIndex::new(g, pieces.iter().map(|p| (flat(p.a), flat(p.b))).collect()).map_err(Ok)?;
    let reach = spot / 2.0 + tol;
    let is_burnt = |q: Vec2| {
        copies.iter().any(|&dy| {
            burnt
                .near(Vec2::new(q.x, q.y + dy))
                .is_some_and(|d| d <= reach)
        })
    };
    let (mut total, mut missed) = (0.0f64, 0.0f64);
    let step = (spot / 4.0).max(1e-3);
    for (k, &(a, b)) in drawn.iter().enumerate() {
        if k % 1024 == 1023 {
            cancel.check().map_err(Err)?;
        }
        let len = (b - a).length();
        let n = ((len / step).ceil().max(1.0)) as u64;
        budget(n)?;
        let w = len / n as f64;
        for s in 0..n {
            let q = a + (b - a) * ((s as f64 + 0.5) / n as f64);
            total += w;
            if !is_burnt(q) {
                missed += w;
                out.unburnt_at.get_or_insert(q);
            }
        }
    }
    out.unburnt_length = missed;
    let (mut area, mut area_missed) = (0.0f64, 0.0f64);
    let cell = (spot / 2.0).max(1e-3);
    // The filled regions, on one grid over the box of all their rings: each point inside the
    // regions (even-odd) is counted once.
    let (mut x0, mut x1, mut y0, mut y1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for p in laser.fills.iter().flatten() {
        (x0, x1, y0, y1) = (x0.min(p.x), x1.max(p.x), y0.min(p.y), y1.max(p.y));
    }
    if !laser.fills.is_empty() {
        let (nx, ny) = (((x1 - x0) / cell).ceil(), ((y1 - y0) / cell).ceil());
        if !(nx.is_finite() && ny.is_finite()) {
            return Err(Ok("a filled region is not finite".to_owned()));
        }
        let (nx, ny) = (nx.max(0.0) as u64, ny.max(0.0) as u64);
        budget(nx.saturating_mul(ny))?;
        for j in 0..ny {
            cancel.check().map_err(Err)?;
            for i in 0..nx {
                let q = Vec2::new(x0 + (i as f64 + 0.5) * cell, y0 + (j as f64 + 0.5) * cell);
                if !fills.inside(q) {
                    continue;
                }
                area += cell * cell;
                if !is_burnt(q) {
                    area_missed += cell * cell;
                    out.unburnt_at.get_or_insert(q);
                }
            }
        }
    }
    out.unburnt_area = area_missed;
    let whole = total + area;
    out.coverage_pct = if whole > 0.0 {
        100.0 * (1.0 - (missed + area_missed) / whole)
    } else {
        100.0
    };
    Ok(out)
}
