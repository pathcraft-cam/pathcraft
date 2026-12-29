//! A projected laser line's focus against its surface (docs/oracle.md §2b item 7, D159).
//!
//! A `laser_line` with `onto` keeps the beam's focus on the surface of a 3D part under the
//! drawn curves: the part's highest point along the tool axis (+Z), lowered by `focus_step`
//! after each pass. The job gives the part, the pass count, the step and its own
//! `focus_tolerance` as data ([`FocusInput`]); the oracle judges every burning move near a
//! projected line against them and never asks the generator.
//!
//! * **Which moves.** A burning move is sampled as the track judgement samples it (every tenth
//!   of the track tolerance, in XY). A sample within the track tolerance of a projected line,
//!   and of no line drawn at a fixed focus height nor of a filled region, belongs to the
//!   projected lines within that distance; runs of samples with the same lines form ranges of
//!   the move.
//! * **Exactly along a range.** Along a straight piece the part's top is the upper envelope of
//!   linear functions, one per triangle over the part of the piece the triangle covers in XY
//!   (vertical triangles cover none; their neighbours give the limits on either side). Between
//!   the ends of those parts and the crossings of two functions both covering a stretch, the
//!   top is one linear function, and so is the focus's height above it. Its extremes lie at
//!   those breakpoints, which the judgement evaluates, so no step or slope is missed between
//!   samples, and no sampling step enters the result.
//! * **The verdict.** Pass k (0 to `passes` − 1) holds the focus `k × focus_step` below the
//!   surface. The oracle cannot tell which pass a move is, so a range is judged against the
//!   pass whose height fits it best. Beyond `focus_tolerance` from it, or over no surface of
//!   the part at all, is `focus_off_surface` (block), the farthest per program line. A range
//!   near several projected lines passes when it fits one of them.
//!
//! Source: elementary geometry (barycentric interpolation on a triangle, clipping a segment
//! against a triangle's half-planes) and the upper envelope of linear functions on an
//! interval, which is linear between the functions' ends and pairwise crossings (the maximum
//! of finitely many linear functions; no further algorithm).

use crate::laser::BurnPiece;
use crate::laser::Fills;
use crate::laser::LaserInput;
use crate::laser::MAX_SAMPLES;
use crate::laser::SegIndex;
use crate::laser::fill_edges;
use crate::laser::index_cell;
use crate::laser::line_segments;
use crate::solid::Bvh;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// How far (mm, in XY) a triangle's edges are grown when a piece is clipped against it, so
/// that a point on the edge two triangles share lies in both despite rounding. A numerical
/// guard, not a tolerance.
const EDGE_GROWTH_MM: f64 = 1e-9;

/// A triangle whose XY area is at most this share of its longest XY edge squared is vertical:
/// it covers no stretch of a piece with a height.
const VERTICAL_SHARE: f64 = 1e-12;

/// A 3D part a laser line is projected onto, in the WCS frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FocusSurface {
    /// The part's id, for the findings.
    pub name: String,
    pub mesh: Mesh,
}

/// A line of the drawing ([`LaserInput::lines`]) projected onto a surface, with the
/// operation's focus data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusLine {
    /// The index of the line in [`LaserInput::lines`].
    pub line: usize,
    /// The index of its surface in [`FocusInput::surfaces`].
    pub surface: usize,
    /// The job's `onto.focus_tolerance` (mm): how far the focus may lie from the surface.
    pub tolerance: f64,
    /// How many times the line is burnt; pass k holds the focus `k × focus_step` lower.
    pub passes: u32,
    pub focus_step: f64,
}

/// The projected lines of a laser setup (empty: none, nothing is judged).
///
/// The caller builds it from the job: per `laser_line` with `onto`, each of the operation's
/// curves in [`LaserInput::lines`] names the `onto` part's mesh (in the WCS) and carries the
/// operation's `focus_tolerance`, `passes` and `focus_step`.
///
/// ```
/// use pathcraft_geom::Vec3;
/// use pathcraft_mesh::Mesh;
/// use pathcraft_oracle::{FocusInput, FocusLine, FocusSurface};
///
/// // A flat square top at z = 0 (one face is enough for the surface).
/// let mesh = Mesh::new(
///     vec![
///         Vec3::new(0.0, 0.0, 0.0),
///         Vec3::new(50.0, 0.0, 0.0),
///         Vec3::new(50.0, 50.0, 0.0),
///         Vec3::new(0.0, 50.0, 0.0),
///     ],
///     vec![[0, 1, 2], [0, 2, 3]],
/// )
/// .unwrap();
/// let focus = FocusInput {
///     surfaces: vec![FocusSurface { name: "ruler".to_owned(), mesh }],
///     // Drawing line 0 projected onto the ruler, 0.5 mm tolerance, one pass.
///     lines: vec![FocusLine {
///         line: 0,
///         surface: 0,
///         tolerance: 0.5,
///         passes: 1,
///         focus_step: 0.0,
///     }],
/// };
/// assert_eq!(focus.lines.len(), 1);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FocusInput {
    pub surfaces: Vec<FocusSurface>,
    pub lines: Vec<FocusLine>,
}

impl FocusInput {
    /// The oracle's own checks of the focus data against the laser's drawing: `Err` names the
    /// first problem.
    pub fn check(&self, laser: &LaserInput) -> Result<(), String> {
        let mut seen = vec![false; laser.lines.len()];
        for (i, f) in self.lines.iter().enumerate() {
            match seen.get_mut(f.line) {
                None => {
                    return Err(format!(
                        "projected line {i} names drawing line {}, which does not exist",
                        f.line
                    ));
                }
                Some(true) => {
                    return Err(format!(
                        "drawing line {} is projected more than once",
                        f.line
                    ));
                }
                Some(s) => *s = true,
            }
            if self.surfaces.get(f.surface).is_none() {
                return Err(format!(
                    "projected line {i} names surface {}, which does not exist",
                    f.surface
                ));
            }
            if !(f.tolerance.is_finite() && f.tolerance > 0.0 && f.tolerance < 1e6) {
                return Err(format!(
                    "projected line {i}: the focus tolerance must be finite and above 0, is {}",
                    f.tolerance
                ));
            }
            if f.passes == 0 {
                return Err(format!("projected line {i}: at least 1 pass"));
            }
            if !(f.focus_step.is_finite() && f.focus_step >= 0.0 && f.focus_step < 1e6) {
                return Err(format!(
                    "projected line {i}: the focus step must be finite and at least 0, is {}",
                    f.focus_step
                ));
            }
        }
        Ok(())
    }
}

/// The worst focus of one program line.
#[derive(Debug, Clone, PartialEq)]
pub struct FocusOff {
    /// The focus's height above the surface of its best-fitting pass (mm; negative: below);
    /// `None`: no surface of the part lies under the beam.
    pub height: Option<f64>,
    /// The focus where it is worst.
    pub at: Vec3,
    pub column: usize,
    /// The line's focus tolerance and its surface's name.
    pub tolerance: f64,
    pub surface: String,
}

impl FocusOff {
    /// How far past the tolerance (infinite with no surface): the ranking of findings.
    fn excess(&self) -> f64 {
        self.height
            .map_or(f64::INFINITY, |h| h.abs() - self.tolerance)
    }
}

/// What the focus judgement found.
#[derive(Debug, Clone, Default)]
pub struct FocusResult {
    /// Per (file, line): the worst focus past its tolerance.
    pub off: BTreeMap<(usize, usize), FocusOff>,
    /// The farthest a judged focus lies from the surface of its best-fitting pass (mm);
    /// `None` when no burning move is near a projected line.
    pub worst_mm: Option<f64>,
}

/// One triangle over a stretch `[t0, t1]` of a piece, at height `z0 + dz · t`.
#[derive(Debug, Clone, Copy)]
struct Over {
    t0: f64,
    t1: f64,
    z0: f64,
    dz: f64,
}

impl Over {
    fn z(&self, t: f64) -> f64 {
        self.z0 + self.dz * t
    }
}

/// The focus's height above the part's top along `[ta, tb]` of a piece: its lowest and highest
/// value with where, or the first place with no surface under it.
#[derive(Debug, Clone, Copy)]
enum Along {
    Heights { lo: (f64, f64), hi: (f64, f64) },
    NoSurface(f64),
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// The triangle over the piece `a → b` within `[ta, tb]`, if it covers a stretch (or, for a
/// piece of no XY length, its point).
fn over(tri: &[Vec3; 3], a: Vec3, b: Vec3, ta: f64, tb: f64) -> Option<Over> {
    let [p, q, r] = *tri;
    let xy = |v: Vec3| Vec2::new(v.x, v.y);
    let (p2, q2, r2) = (xy(p), xy(q), xy(r));
    let area = cross(q2 - p2, r2 - p2);
    let longest = (q2 - p2)
        .length()
        .max((r2 - q2).length())
        .max((p2 - r2).length());
    if area.abs() <= VERTICAL_SHARE * longest * longest || !area.is_finite() {
        return None;
    }
    let s = area.signum();
    let (a2, e2) = (xy(a), xy(b) - xy(a));
    let (mut t0, mut t1) = (ta, tb);
    for (u, w) in [(p2, q2), (q2, r2), (r2, p2)] {
        // Inside: s · cross(w − u, x − u) ≥ −growth · |w − u|, with x = a + t e.
        let edge = w - u;
        let c0 = s * cross(edge, a2 - u) + EDGE_GROWTH_MM * edge.length();
        let c1 = s * cross(edge, e2);
        if c1 == 0.0 {
            if c0 < 0.0 {
                return None;
            }
        } else if c1 > 0.0 {
            t0 = t0.max(-c0 / c1);
        } else {
            t1 = t1.min(-c0 / c1);
        }
        if t0 > t1 {
            return None;
        }
    }
    // The plane's height at x(t), by barycentric coordinates (linear in t).
    let height = |x: Vec2| {
        let lq = cross(x - p2, r2 - p2) / area;
        let lr = cross(q2 - p2, x - p2) / area;
        p.z + lq * (q.z - p.z) + lr * (r.z - p.z)
    };
    let z0 = height(a2);
    let dz = height(a2 + e2) - z0;
    (z0.is_finite() && dz.is_finite()).then_some(Over { t0, t1, z0, dz })
}

/// The focus's height above the part's top along `[ta, tb]` of the piece `a → b` (module
/// docs). `work` counts the evaluations against [`MAX_SAMPLES`].
fn along(bvh: &Bvh, a: Vec3, b: Vec3, ta: f64, tb: f64, work: &mut u64) -> Result<Along, String> {
    let at = |t: f64| a + (b - a) * t;
    let (pa, pb) = (at(ta), at(tb));
    let g = EDGE_GROWTH_MM;
    let mut overs = Vec::new();
    bvh.for_each_overlapping(
        Vec3::new(pa.x.min(pb.x) - g, pa.y.min(pb.y) - g, f64::NEG_INFINITY),
        Vec3::new(pa.x.max(pb.x) + g, pa.y.max(pb.y) + g, f64::INFINITY),
        |t| {
            if let Some(o) = over(t, a, b, ta, tb) {
                overs.push(o);
            }
        },
    );
    *work = work.saturating_add(overs.len() as u64);
    if *work > MAX_SAMPLES {
        return Err(format!(
            "the laser focus judgement needs more than {MAX_SAMPLES} evaluations"
        ));
    }
    let mut cuts: Vec<f64> = vec![ta, tb];
    cuts.extend(overs.iter().flat_map(|o| [o.t0, o.t1]));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    overs.sort_by(|x, y| x.t0.total_cmp(&y.t0));
    let focus = |t: f64| a.z + (b.z - a.z) * t;
    let mut lo = (f64::INFINITY, ta);
    let mut hi = (f64::NEG_INFINITY, ta);
    let mut active: Vec<Over> = Vec::new();
    let mut next = 0usize;
    // Elementary stretches between consecutive cuts (a single point when ta = tb).
    let stretches: Vec<(f64, f64)> = if cuts.len() < 2 {
        vec![(ta, tb)]
    } else {
        cuts.windows(2)
            .filter_map(|w| match *w {
                [u, v] => Some((u, v)),
                _ => None,
            })
            .collect()
    };
    for (u, v) in stretches {
        let mid = 0.5 * (u + v);
        while let Some(o) = overs.get(next).filter(|o| o.t0 <= mid) {
            active.push(*o);
            next += 1;
        }
        active.retain(|o| o.t1 >= mid);
        if active.is_empty() {
            return Ok(Along::NoSurface(mid));
        }
        let n = active.len() as u64;
        *work = work.saturating_add(n.saturating_mul(n));
        if *work > MAX_SAMPLES {
            return Err(format!(
                "the laser focus judgement needs more than {MAX_SAMPLES} evaluations"
            ));
        }
        let mut ts = vec![u, v];
        for (i, x) in active.iter().enumerate() {
            for y in active.iter().skip(i + 1) {
                let den = x.dz - y.dz;
                if den != 0.0 {
                    let t = (y.z0 - x.z0) / den;
                    if t > u && t < v {
                        ts.push(t);
                    }
                }
            }
        }
        for t in ts {
            let top = active
                .iter()
                .map(|o| o.z(t))
                .fold(f64::NEG_INFINITY, f64::max);
            let h = focus(t) - top;
            if h < lo.0 {
                lo = (h, t);
            }
            if h > hi.0 {
                hi = (h, t);
            }
        }
    }
    Ok(Along::Heights { lo, hi })
}

/// The pass that fits heights `lo ..= hi` best: its height below the surface, how far past
/// the tolerance the range lies from it (0: within) and the farthest the range lies from it.
/// Among passes the range lies within, the nearest wins (the least farthest distance), so a
/// second pass `focus_step` below the first measures from the second even where the first's
/// tolerance would reach it.
fn best_pass(lo: f64, hi: f64, f: &FocusLine) -> (f64, f64, f64) {
    let last = f.passes.saturating_sub(1);
    let mut cands = vec![0u32];
    if f.focus_step > 0.0 && last > 0 {
        let k = (-(lo + hi) / (2.0 * f.focus_step)).round();
        let k = if k.is_finite() {
            k.clamp(0.0, last as f64) as u32
        } else {
            0
        };
        cands.extend([k.saturating_sub(1), k, k.saturating_add(1).min(last), last]);
    }
    cands
        .into_iter()
        .map(|k| {
            let off = k as f64 * f.focus_step;
            let (l, h) = (lo + off, hi + off);
            let excess = (h - f.tolerance).max(-f.tolerance - l).max(0.0);
            (off, excess, l.abs().max(h.abs()))
        })
        .fold((0.0, f64::INFINITY, f64::INFINITY), |b, c| {
            if (c.1, c.2) < (b.1, b.2) { c } else { b }
        })
}

/// The focus of every burning move near a projected line against its surface (module docs).
/// `Err(Ok(message))`: it cannot be judged within the bounds (`unsupported`);
/// `Err(Err(Cancelled))`: cancelled.
pub fn judge_focus(
    pieces: &[BurnPiece],
    laser: &LaserInput,
    focus: &FocusInput,
    tol: f64,
    cancel: &Cancel,
) -> Result<FocusResult, Result<String, Cancelled>> {
    let mut out = FocusResult::default();
    if focus.lines.is_empty() {
        return Ok(out);
    }
    let g = index_cell(tol, laser.head.spot_d);
    let mut projected_segs = Vec::new();
    let mut owner = Vec::new();
    let mut flat_segs = Vec::new();
    for (i, l) in laser.lines.iter().enumerate() {
        let segs = line_segments(l);
        match focus.lines.iter().position(|f| f.line == i) {
            Some(k) => {
                owner.extend(std::iter::repeat_n(k, segs.len()));
                projected_segs.extend(segs);
            }
            None => flat_segs.extend(segs),
        }
    }
    let projected = SegIndex::new(g, projected_segs).map_err(Ok)?;
    let flat = SegIndex::new(g, flat_segs).map_err(Ok)?;
    let fill_index = SegIndex::new(g, fill_edges(laser)).map_err(Ok)?;
    let fills = Fills::new(&laser.fills, g).map_err(Ok)?;
    let bvhs: Vec<Bvh> = focus.surfaces.iter().map(|s| Bvh::new(&s.mesh)).collect();
    let h = tol / 10.0;
    let mut samples = 0u64;
    let mut work = 0u64;
    for (k, p) in pieces.iter().enumerate() {
        if k % 256 == 255 {
            cancel.check().map_err(Err)?;
        }
        let len = Vec2::new(p.b.x - p.a.x, p.b.y - p.a.y).length();
        let n = (len / h).ceil();
        if !n.is_finite() {
            return Err(Ok("a burning move is not finite".to_owned()));
        }
        let n = n.max(1.0) as u64;
        samples = samples.saturating_add(n + 1);
        if samples > MAX_SAMPLES {
            return Err(Ok(format!(
                "the laser focus needs more than {MAX_SAMPLES} samples"
            )));
        }
        // Runs of samples with the same projected lines: (lines, first t, last t).
        let mut runs: Vec<(Vec<usize>, f64, f64)> = Vec::new();
        for s in 0..=n {
            let t = s as f64 / n as f64;
            let c = p.a + (p.b - p.a) * t;
            let q = Vec2::new(c.x, c.y);
            let mut lines: Vec<usize> = projected
                .within(q, tol)
                .into_iter()
                .filter_map(|seg| owner.get(seg).copied())
                .collect();
            lines.sort_unstable();
            lines.dedup();
            let fixed = flat.near(q).is_some_and(|d| d <= tol)
                || fills.inside(q)
                || fill_index.near(q).is_some_and(|d| d <= tol);
            if fixed {
                lines.clear();
            }
            match runs.last_mut() {
                Some((l, _, last)) if *l == lines => *last = t,
                _ => runs.push((lines, t, t)),
            }
        }
        for (lines, ta, tb) in runs.into_iter().filter(|r| !r.0.is_empty()) {
            // The best fit over the lines near the range: the least excess, then the least
            // distance (`None`: no surface, after every distance).
            let mut best: Option<(f64, Option<f64>, FocusOff)> = None;
            for f in lines.iter().filter_map(|&i| focus.lines.get(i)) {
                let (Some(bvh), Some(surface)) =
                    (bvhs.get(f.surface), focus.surfaces.get(f.surface))
                else {
                    continue;
                };
                let found = match along(bvh, p.a, p.b, ta, tb, &mut work).map_err(Ok)? {
                    Along::NoSurface(t) => (
                        f64::INFINITY,
                        None,
                        FocusOff {
                            height: None,
                            at: p.a + (p.b - p.a) * t,
                            column: p.column,
                            tolerance: f.tolerance,
                            surface: surface.name.clone(),
                        },
                    ),
                    Along::Heights { lo, hi } => {
                        let (off, excess, worst) = best_pass(lo.0, hi.0, f);
                        let (lo_h, hi_h) = (lo.0 + off, hi.0 + off);
                        let (h, t) = if hi_h.abs() >= lo_h.abs() {
                            (hi_h, hi.1)
                        } else {
                            (lo_h, lo.1)
                        };
                        (
                            excess,
                            Some(worst),
                            FocusOff {
                                height: Some(h),
                                at: p.a + (p.b - p.a) * t,
                                column: p.column,
                                tolerance: f.tolerance,
                                surface: surface.name.clone(),
                            },
                        )
                    }
                };
                let key = |x: &(f64, Option<f64>, FocusOff)| (x.0, x.1.unwrap_or(f64::INFINITY));
                if best.as_ref().is_none_or(|b| key(&found) < key(b)) {
                    best = Some(found);
                }
            }
            let Some((excess, worst, found)) = best else {
                continue;
            };
            // The metric: the best-fitting line's and pass's distance, never another's.
            if let Some(w) = worst {
                out.worst_mm = Some(out.worst_mm.map_or(w, |x| x.max(w)));
            }
            if excess <= 0.0 {
                continue;
            }
            match out.off.entry((p.file, p.line)) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(found);
                }
                std::collections::btree_map::Entry::Occupied(mut o) => {
                    if found.excess() > o.get().excess() {
                        o.insert(found);
                    }
                }
            }
        }
    }
    Ok(out)
}
