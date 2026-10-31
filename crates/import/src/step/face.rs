//! One face in its surface's parameter domain: the boundary samples mapped to parameters
//! (continuous across a periodic seam, with the free parameter at a pole taken from the
//! neighbouring samples), the requests to sample an edge more finely where the face needs it,
//! and the domain polygon the triangulation fills: the outer loop with its holes, or, where
//! the face goes all the way round a closed surface, the strip between its two loops (or a
//! loop and a pole) cut open along a line whose two sides share their points.
//!
//! Source: ISO 10303-42 §5.4 (`face_bound`: the face lies to the left of its loops seen from
//! the side the face normal points to; `vertex_loop`); the parameter domains of the elementary
//! surfaces (§4.4); the treatment of seams and poles follows the usual parameter-space
//! tessellation of trimmed surfaces, e.g. L. Piegl and W. Tiller, "Geometry-based triangulation
//! of trimmed NURBS surfaces" (Computer-Aided Design 30(1), 1998), §2 and §4.

use super::StepError;
use super::geometry::Free;
use super::geometry::Pole;
use super::geometry::Surface;
use super::refine::Bound;
use super::refine::error;
use super::work::Work;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;

/// A boundary sample: its point and the edge segment that runs from it to the next sample of
/// the loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sample {
    pub p: usize,
    pub edge: usize,
    pub seg: usize,
}

/// A loop in the parameter domain: each point's parameters and its point (index into the
/// solid's points), and how often it goes round in u and v.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct UvLoop {
    pub pts: Vec<(Vec2, usize)>,
    pub winding: (i64, i64),
}

/// A face's loops mapped to its surface's parameters.
pub(super) struct Mapped {
    pub loops: Vec<UvLoop>,
    /// Edge segments to divide into this many pieces before the face can be meshed.
    pub requests: Vec<(usize, usize, usize)>,
    pub bound: FaceBound,
}

/// Second-derivative bounds of a face's surface: closed-form where known, else sampled on a
/// grid of cells over the face's parameter box (each cell's bound the largest of nine samples
/// in it, times 1.5).
pub(super) struct FaceBound {
    surface: Surface,
    closed_form: bool,
    grid: Option<Grid>,
}

struct Grid {
    lo: Vec2,
    step: Vec2,
    n: usize,
    cells: Vec<[f64; 3]>,
}

const GRID: usize = 16;

impl FaceBound {
    fn new(s: &Surface, lo: Vec2, hi: Vec2, work: &mut Work) -> Result<FaceBound, StepError> {
        if s.hessian((0.0, 1.0), (0.0, 1.0)).is_some() {
            return Ok(FaceBound {
                surface: s.clone(),
                closed_form: true,
                grid: None,
            });
        }
        let n = GRID;
        let size = hi - lo;
        let step = Vec2::new(
            (size.x / n as f64).max(1e-300),
            (size.y / n as f64).max(1e-300),
        );
        let m = 2 * n + 1;
        work.charge((m * m) as u64)?;
        let mut samples = vec![[0.0; 3]; m * m];
        for i in 0..m {
            for j in 0..m {
                let u = lo.x + step.x * (i as f64 / 2.0);
                let v = lo.y + step.y * (j as f64 / 2.0);
                let d = s.eval(u, v);
                if let Some(slot) = samples.get_mut(i * m + j) {
                    *slot = [d[3].length(), d[5].length(), d[4].length()];
                }
            }
        }
        let mut cells = vec![[0.0; 3]; n * n];
        for ci in 0..n {
            for cj in 0..n {
                let mut b = [0.0_f64; 3];
                for di in 0..3 {
                    for dj in 0..3 {
                        if let Some(s) = samples.get((2 * ci + di) * m + 2 * cj + dj) {
                            for (x, y) in b.iter_mut().zip(s) {
                                *x = x.max(*y);
                            }
                        }
                    }
                }
                if let Some(c) = cells.get_mut(ci * n + cj) {
                    *c = b.map(|x| 1.5 * x);
                }
            }
        }
        Ok(FaceBound {
            surface: s.clone(),
            closed_form: false,
            grid: Some(Grid { lo, step, n, cells }),
        })
    }
}

impl Bound for FaceBound {
    fn point(&self, uv: Vec2) -> Vec3 {
        self.surface.point(uv.x, uv.y)
    }

    fn hessian(&self, u: (f64, f64), v: (f64, f64)) -> [f64; 3] {
        if self.closed_form {
            return self.surface.hessian(u, v).unwrap_or([0.0; 3]);
        }
        let Some(g) = &self.grid else {
            return [0.0; 3];
        };
        let cell = |x: f64, lo: f64, step: f64| -> usize {
            let k = ((x - lo) / step).floor();
            if k.is_nan() || k < 0.0 {
                0
            } else {
                (k as usize).min(g.n - 1)
            }
        };
        let (i0, i1) = (cell(u.0, g.lo.x, g.step.x), cell(u.1, g.lo.x, g.step.x));
        let (j0, j1) = (cell(v.0, g.lo.y, g.step.y), cell(v.1, g.lo.y, g.step.y));
        let mut b = [0.0_f64; 3];
        for i in i0..=i1 {
            for j in j0..=j1 {
                if let Some(c) = g.cells.get(i * g.n + j) {
                    for (x, y) in b.iter_mut().zip(c) {
                        *x = x.max(*y);
                    }
                }
            }
        }
        b
    }
}

/// Which parameter is free at `(u, v)`: where a first derivative vanishes against the other.
fn free_at(s: &Surface, u: f64, v: f64) -> Option<Free> {
    let d = s.eval(u, v);
    let (lu, lv) = (d[1].length(), d[2].length());
    if lu <= 1e-9 * lv {
        Some(Free::U)
    } else if lv <= 1e-9 * lu {
        Some(Free::V)
    } else {
        None
    }
}

fn nearest(x: f64, to: f64, period: Option<f64>) -> f64 {
    match period {
        Some(p) => x + ((to - x) / p).round() * p,
        None => x,
    }
}

/// Maps the face's loops into its surface's parameters. `on` is how far (file units) a
/// boundary point may lie off the surface; `tol` the tessellation tolerance.
#[allow(clippy::too_many_arguments)]
pub(super) fn map(
    face: u64,
    s: &Surface,
    loops: &[Vec<Sample>],
    points: &[Vec3],
    tol: f64,
    on: f64,
    scale: f64,
    work: &mut Work,
) -> Result<Mapped, StepError> {
    let (pu, pv) = s.periods();
    let mut out = Vec::with_capacity(loops.len());
    for samples in loops {
        // Parameters of every sample, each started from the previous one.
        let mut raw: Vec<(f64, f64, Option<Free>)> = Vec::with_capacity(samples.len());
        let mut hint = None;
        for smp in samples {
            let p = points.get(smp.p).copied().unwrap_or_default();
            let (u, v, d) = s.invert(p, hint, on, work)?;
            if d.is_nan() || d > on {
                return Err(StepError::Tessellation {
                    face,
                    message: format!(
                        "its boundary lies {:.4} mm off its surface (more than {} mm)",
                        d * scale,
                        on * scale
                    ),
                });
            }
            let free = free_at(s, u, v);
            raw.push((u, v, free));
            if free.is_none() {
                hint = Some((u, v));
            }
        }
        let n = raw.len();
        let Some(start) = raw.iter().position(|r| r.2.is_none()) else {
            return Err(StepError::Tessellation {
                face,
                message: "a loop of it lies entirely at a singular point of its surface".into(),
            });
        };
        // Continuous parameters from `start` round the loop; a pole keeps the free parameter
        // of the sample before it.
        let mut uv: Vec<(f64, f64)> = vec![(0.0, 0.0); n];
        let mut prev: Option<(f64, f64)> = None;
        let mut first_pole: Option<usize> = None;
        for k in 0..n {
            let i = (start + k) % n;
            let Some(&(u, v, free)) = raw.get(i) else {
                continue;
            };
            let (mut u, mut v) = (u, v);
            if let Some((qu, qv)) = prev {
                u = nearest(u, qu, pu);
                v = nearest(v, qv, pv);
                match free {
                    Some(Free::U) => u = qu,
                    Some(Free::V) => v = qv,
                    None => {}
                }
            }
            if free.is_some() && first_pole.is_none() {
                first_pole = Some(k);
            }
            if let Some(slot) = uv.get_mut(i) {
                *slot = (u, v);
            }
            prev = Some((u, v));
        }
        let (u0, v0) = uv.get(start).copied().unwrap_or_default();
        let (ul, vl) = prev.unwrap_or_default();
        let wind = |x0: f64, last: f64, p: Option<f64>| -> i64 {
            p.map_or(0, |p| {
                ((nearest(x0, last, Some(p)) - x0) / p).round() as i64
            })
        };
        let mut winding = (wind(u0, ul, pu), wind(v0, vl, pv));
        // At a pole the free parameter jumps: the pole's stretch of the pole line takes up
        // the loop's turn, so the loop closes in the parameter domain. Where the loop closes
        // through the pole (its last sample is one) the jump is the closing step itself;
        // otherwise the samples after the first pole move by the turn.
        if let Some(fp) = first_pole {
            let free = raw.get((start + fp) % n).and_then(|r| r.2);
            let last_is_pole = raw.get((start + n - 1) % n).is_some_and(|r| r.2.is_some());
            if !last_is_pole {
                for k in fp + 1..n {
                    let i = (start + k) % n;
                    if let Some(slot) = uv.get_mut(i) {
                        match free {
                            Some(Free::U) => slot.0 -= winding.0 as f64 * pu.unwrap_or(0.0),
                            Some(Free::V) => slot.1 -= winding.1 as f64 * pv.unwrap_or(0.0),
                            None => {}
                        }
                    }
                }
            }
            match free {
                Some(Free::U) => winding.0 = 0,
                Some(Free::V) => winding.1 = 0,
                None => {}
            }
        }
        // A pole becomes a stretch of the pole line from the parameter of the sample before
        // it to that of the sample after it, every point of it the pole.
        let mut pts: Vec<(Vec2, usize)> = Vec::with_capacity(n + 8);
        for k in 0..n {
            let i = (start + k) % n;
            let (Some(&(u, v)), Some(&(_, _, free)), Some(smp)) =
                (uv.get(i), raw.get(i), samples.get(i))
            else {
                continue;
            };
            let Some(free) = free else {
                pts.push((Vec2::new(u, v), smp.p));
                continue;
            };
            let next = (1..n)
                .map(|d| (start + k + d) % n)
                .find(|&j| raw.get(j).is_some_and(|r| r.2.is_none()))
                .and_then(|j| uv.get(j).copied())
                .unwrap_or((u, v));
            let (a, b) = match free {
                Free::U => (Vec2::new(u, v), Vec2::new(next.0, v)),
                Free::V => (Vec2::new(u, v), Vec2::new(u, next.1)),
            };
            let period = match free {
                Free::U => pu,
                Free::V => pv,
            }
            .unwrap_or(1.0);
            let len = (b - a).length();
            let pieces = ((len / (period / 64.0)).ceil() as usize).clamp(1, 4096);
            for j in 0..=pieces {
                let q = a + (b - a) * (j as f64 / pieces as f64);
                if j > 0 && (q - pts.last().map_or(a, |l| l.0)).length() == 0.0 {
                    continue;
                }
                pts.push((q, smp.p));
            }
        }
        // Rounding leaves samples of a line of constant u or v (a circle on a cylinder) a few
        // ulps off it; exactly collinear points keep sliver triangles out of the domain.
        for k in 1..pts.len() {
            let Some(&(prev, _)) = pts.get(k - 1) else {
                continue;
            };
            let Some(cur) = pts.get_mut(k) else {
                continue;
            };
            if (cur.0.x - prev.x).abs() <= 1e-12 * (1.0 + prev.x.abs()) {
                cur.0.x = prev.x;
            }
            if (cur.0.y - prev.y).abs() <= 1e-12 * (1.0 + prev.y.abs()) {
                cur.0.y = prev.y;
            }
        }
        out.push((UvLoop { pts, winding }, (start, samples.to_vec(), uv)));
    }

    // The face's parameter box, for the sampled bounds.
    let mut lo = Vec2::new(f64::INFINITY, f64::INFINITY);
    let mut hi = Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (l, _) in &out {
        for (p, _) in &l.pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
    }
    // A strip or pole cap reaches further: up to a pole, or round a period.
    let poles = s.poles();
    for p in &poles {
        match p.free {
            Free::U => {
                lo.y = lo.y.min(p.at);
                hi.y = hi.y.max(p.at);
            }
            Free::V => {
                lo.x = lo.x.min(p.at);
                hi.x = hi.x.max(p.at);
            }
        }
    }
    if let Some(p) = pu {
        hi.x = hi.x.max(lo.x + p);
        lo.x -= p;
        hi.x += p;
    }
    if let Some(p) = pv {
        hi.y = hi.y.max(lo.y + p);
        lo.y -= p;
        hi.y += p;
    }
    let bound = FaceBound::new(s, lo, hi, work)?;

    // Segments the face needs finer: their error bound above half the tolerance, or a turn of
    // more than an eighth of a period (the continuity above needs short steps).
    let mut requests = Vec::new();
    for (_, (start, samples, uv)) in &out {
        let n = samples.len();
        for k in 0..n {
            let i = (start + k) % n;
            let j = (i + 1) % n;
            let (Some(smp), Some(&a), Some(&b)) = (samples.get(i), uv.get(i), uv.get(j)) else {
                continue;
            };
            // A pole's parameters are not continuous; its segments are fine as they are.
            if free_at(s, a.0, a.1).is_some() || free_at(s, b.0, b.1).is_some() {
                continue;
            }
            let (du, dv) = (b.0 - a.0, b.1 - a.1);
            // The last segment closes the loop: across a winding it is a period off.
            let du = pu.map_or(du, |p| nearest(du, 0.0, Some(p)));
            let dv = pv.map_or(dv, |p| nearest(dv, 0.0, Some(p)));
            let h = bound.hessian(
                (a.0.min(a.0 + du), a.0.max(a.0 + du)),
                (a.1.min(a.1 + dv), a.1.max(a.1 + dv)),
            );
            let e = error(h, du, dv);
            let mut pieces = 1usize;
            if e > tol / 2.0 {
                pieces = pieces.max(((e / (tol / 4.0)).sqrt().ceil() as usize).min(1 << 16));
            }
            for (d, p) in [(du, pu), (dv, pv)] {
                if let Some(p) = p
                    && d.abs() > p / 8.0
                {
                    pieces = pieces.max(((d.abs() / (p / 8.0)).ceil() as usize).min(1 << 16));
                }
            }
            if pieces > 1 {
                requests.push((smp.edge, smp.seg, pieces));
            }
        }
    }
    Ok(Mapped {
        loops: out.into_iter().map(|(l, _)| l).collect(),
        requests,
        bound,
    })
}

/// The polygon the triangulation fills: parameters of its points, each point's index into the
/// solid's points, and the rings.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Domain {
    pub uv: Vec<Vec2>,
    pub idx: Vec<usize>,
    pub outer: Vec<u32>,
    pub holes: Vec<Vec<u32>>,
    /// The domain's u and v are swapped (a strip round the v period).
    pub swapped: bool,
}

fn area(pts: &[Vec2]) -> f64 {
    let n = pts.len();
    (0..n)
        .filter_map(|i| Some(pts.get(i)?.cross(*pts.get((i + 1) % n)?)))
        .sum::<f64>()
        / 2.0
}

fn inside(p: Vec2, ring: &[Vec2]) -> bool {
    let n = ring.len();
    let mut c = false;
    for i in 0..n {
        let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
            continue;
        };
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            c = !c;
        }
    }
    c
}

/// Whether the open segments `a b` and `c d` cross or touch.
fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (o1, o2, o3, o4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
    o1 * o2 < 0.0 && o3 * o4 < 0.0
}

fn swap(p: Vec2) -> Vec2 {
    Vec2::new(p.y, p.x)
}

/// Builds the face's domain from its mapped loops. `vertex_poles`: the points of the face's
/// vertex loops; `same_sense`: the face normal is the surface normal (decides on which side of
/// a single winding loop the face lies).
#[allow(clippy::too_many_arguments)]
pub(super) fn domain(
    face: u64,
    s: &Surface,
    mapped: &Mapped,
    vertex_poles: &[usize],
    same_sense: bool,
    tol: f64,
    points: &mut Vec<Vec3>,
    work: &mut Work,
) -> Result<Domain, StepError> {
    let fail = |message: &str| StepError::Tessellation {
        face,
        message: message.into(),
    };
    let (pu, pv) = s.periods();
    let loops = &mapped.loops;
    let winding_u: Vec<usize> = (0..loops.len())
        .filter(|&i| loops.get(i).is_some_and(|l| l.winding.0 != 0))
        .collect();
    let winding_v: Vec<usize> = (0..loops.len())
        .filter(|&i| loops.get(i).is_some_and(|l| l.winding.1 != 0))
        .collect();
    let poles = s.poles();
    // Vertex loops must be poles of the surface; they name the pole the face holds.
    let mut held: Vec<(Pole, usize)> = Vec::new();
    for &v in vertex_poles {
        let p = points.get(v).copied().unwrap_or_default();
        let pole = poles
            .iter()
            .find(|q| (q.point - p).length() <= tol)
            .ok_or_else(|| fail("a vertex loop of it is not at a singular point of its surface"))?;
        held.push((*pole, v));
    }
    if winding_u.is_empty() && winding_v.is_empty() {
        if !held.is_empty() {
            return Err(fail("it has a vertex loop but no loop round the surface"));
        }
        return plain(face, loops, pu, pv);
    }
    if !winding_u.is_empty() && !winding_v.is_empty() {
        return Err(StepError::Unsupported {
            id: Some(face),
            what: "a face whose loops go round its surface in both directions".into(),
        });
    }
    let swapped = winding_u.is_empty();
    let (strip_loops, period) = if swapped {
        (winding_v, pv)
    } else {
        (winding_u, pu)
    };
    let period = period.ok_or_else(|| fail("a loop goes round a surface that is not closed"))?;
    let work_loops: Vec<UvLoop> = loops
        .iter()
        .map(|l| UvLoop {
            pts: l
                .pts
                .iter()
                .map(|&(p, i)| (if swapped { swap(p) } else { p }, i))
                .collect(),
            winding: if swapped {
                (l.winding.1, l.winding.0)
            } else {
                l.winding
            },
        })
        .collect();
    let free = if swapped { Free::V } else { Free::U };
    let strip_poles: Vec<Pole> = poles.iter().filter(|p| p.free == free).copied().collect();
    let holes: Vec<&UvLoop> = work_loops
        .iter()
        .enumerate()
        .filter(|(i, _)| !strip_loops.contains(i))
        .map(|(_, l)| l)
        .collect();
    let rings: Vec<&UvLoop> = strip_loops
        .iter()
        .filter_map(|&i| work_loops.get(i))
        .collect();
    let bound = &mapped.bound;
    let hess = |a: Vec2, b: Vec2| {
        let (a, b) = if swapped { (swap(a), swap(b)) } else { (a, b) };
        bound.hessian((a.x.min(b.x), a.x.max(b.x)), (a.y.min(b.y), a.y.max(b.y)))
    };
    // The period across the strip, in the working coordinates.
    let cross_period = if swapped { pu } else { pv };
    let (lower, upper): (Run, Option<Run>) = match rings.as_slice() {
        [a, b] => {
            if a.winding.0 * b.winding.0 >= 0 || a.winding.0.abs() != 1 || b.winding.0.abs() != 1 {
                return Err(fail("its two loops round the surface run the same way"));
            }
            let mean =
                |l: &UvLoop| l.pts.iter().map(|p| p.0.y).sum::<f64>() / l.pts.len().max(1) as f64;
            // Where the other direction is periodic too (a torus), the two loops bound two
            // strips; the face's is on the left of its loops seen along the face normal: above
            // a loop that runs in +u where the face normal is the surface normal.
            let mut b = (*b).clone();
            if let Some(q) = cross_period {
                let mut side = a.winding.0.signum() * if same_sense { 1 } else { -1 };
                if swapped {
                    side = -side;
                }
                let d = mean(&b) - mean(a);
                let k = if side > 0 {
                    (-d / q).ceil()
                } else {
                    (-d / q).floor()
                };
                for p in b.pts.iter_mut() {
                    p.0.y += k * q;
                }
            }
            let (lo, hi) = if mean(a) <= mean(&b) {
                ((*a).clone(), b)
            } else {
                (b, (*a).clone())
            };
            (run(&lo, 1), Some(run(&hi, -1)))
        }
        [a] => {
            if a.winding.0.abs() != 1 {
                return Err(fail("a loop of it goes round its surface more than once"));
            }
            (run(a, 1), None)
        }
        _ => return Err(fail("it has more than two loops round its surface")),
    };
    // Each loop was unwrapped from its own start: move the upper loop by whole periods next to
    // the lower one.
    let mean_u =
        |pts: &[(Vec2, usize)]| pts.iter().map(|p| p.0.x).sum::<f64>() / pts.len().max(1) as f64;
    let upper = upper.map(|up| {
        let k = ((mean_u(&lower) - mean_u(&up)) / period).round();
        up.into_iter()
            .map(|(p, i)| (p + Vec2::new(k * period, 0.0), i))
            .collect::<Vec<_>>()
    });
    // A single loop round the surface closes at a pole on the face's side of it: the face
    // lies to the left of the loop seen along the face normal.
    let pole = match &upper {
        Some(_) => None,
        None => {
            let a = rings.first().map_or(1, |l| l.winding.0);
            let mut side = a * if same_sense { 1 } else { -1 };
            if swapped {
                side = -side;
            }
            let (vmin, vmax) = lower
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |m, p| {
                    (m.0.min(p.0.y), m.1.max(p.0.y))
                });
            let candidates: Vec<&Pole> = strip_poles
                .iter()
                .filter(|p| if side > 0 { p.at >= vmax } else { p.at <= vmin })
                .collect();
            let pole = candidates
                .into_iter()
                .min_by(|x, y| {
                    let d = |p: &Pole| if side > 0 { p.at - vmax } else { vmin - p.at };
                    d(x).total_cmp(&d(y))
                })
                .copied()
                .ok_or_else(|| {
                    fail("its single loop round the surface does not close it at a pole")
                })?;
            // The pole's point: the vertex loop's vertex, or a new point.
            let at = held
                .iter()
                .find(|(h, _)| h.free == pole.free && h.at == pole.at)
                .map(|&(_, v)| v);
            let idx = match at {
                Some(i) => i,
                None => {
                    points.push(pole.point);
                    points.len() - 1
                }
            };
            Some((pole.at, idx))
        }
    };
    let n = lower.len();
    let candidates = 12.min(n.max(1));
    let mut chosen = None;
    'search: for c in 0..candidates {
        work.charge(1)?;
        let si = c * n / candidates;
        let Some(&(a, _)) = lower.get(si) else {
            continue;
        };
        // The other end of the cut: the nearest point in u of the upper loop, or the pole.
        let (b, bj) = match (&upper, pole) {
            (Some(up), _) => {
                let mut best = (f64::INFINITY, 0usize, a);
                for (j, &(q, _)) in up.iter().enumerate() {
                    let q = Vec2::new(nearest(q.x, a.x, Some(period)), q.y);
                    let d = (q.x - a.x).abs();
                    if d < best.0 {
                        best = (d, j, q);
                    }
                }
                (best.2, best.1)
            }
            (None, Some((at, _))) => (Vec2::new(a.x, at), 0),
            (None, None) => continue,
        };
        // The cut must cross no loop.
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        // A loop's segments in the periods around the cut; the closing segment of a loop
        // round the surface ends a period (its winding) on.
        let ring_segs = |pts: &[(Vec2, usize)], winding: f64, out: &mut Vec<(Vec2, Vec2)>| {
            let m = pts.len();
            for k in 0..m {
                if let (Some(p), Some(q)) = (pts.get(k), pts.get((k + 1) % m)) {
                    let close = if k + 1 == m { winding * period } else { 0.0 };
                    let q = q.0 + Vec2::new(close, 0.0);
                    for d in [-2.0, -1.0, 0.0, 1.0, 2.0] {
                        let o = Vec2::new(d * period, 0.0);
                        out.push((p.0 + o, q + o));
                    }
                }
            }
        };
        ring_segs(&lower, 1.0, &mut segs);
        if let Some(up) = &upper {
            ring_segs(up, -1.0, &mut segs);
        }
        for h in &holes {
            ring_segs(&h.pts, 0.0, &mut segs);
        }
        // The cut's inner points run straight along v at a's u (exactly: rounding along a
        // slanted line would zigzag them into slivers); the last piece goes over to b.
        let e = error(hess(a, b), (b - a).x, (b - a).y);
        let pieces = ((e / (tol / 4.0)).sqrt().ceil() as usize).clamp(1, 1 << 14);
        let inner: Vec<Vec2> = (1..pieces)
            .map(|j| Vec2::new(a.x, a.y + (b.y - a.y) * (j as f64 / pieces as f64)))
            .collect();
        work.charge(segs.len() as u64 * 2)?;
        let ends = [
            (a, inner.last().copied().unwrap_or(b)),
            (inner.last().copied().unwrap_or(a), b),
        ];
        for (x, y) in ends {
            if x == y {
                continue;
            }
            for (p, q) in &segs {
                if crosses(x, y, *p, *q) {
                    continue 'search;
                }
            }
        }
        chosen = Some((si, a, b, bj, inner));
        break;
    }
    let (si, a, b, bj, inner) = chosen.ok_or_else(|| fail("no cut through it avoids its loops"))?;

    // Assemble the strip: the lower loop from the cut round a period, up the cut, the upper
    // loop (or the pole line) back, down the cut.
    let mut uv: Vec<Vec2> = Vec::new();
    let mut idx: Vec<usize> = Vec::new();
    let mut ring: Vec<u32> = Vec::new();
    let mut push = |p: Vec2, i: usize, uv: &mut Vec<Vec2>, idx: &mut Vec<usize>| {
        uv.push(p);
        idx.push(i);
        ring.push((uv.len() - 1) as u32);
    };
    let ext = |pts: &[(Vec2, usize)], from: usize, k: usize, dir: f64| -> Option<(Vec2, usize)> {
        let m = pts.len();
        let (p, i) = *pts.get((from + k) % m)?;
        let wraps = if from + k >= m { 1.0 } else { 0.0 };
        Some((p + Vec2::new(dir * wraps * period, 0.0), i))
    };
    for k in 0..n {
        if let Some((p, i)) = ext(&lower, si, k, 1.0) {
            push(p, i, &mut uv, &mut idx);
        }
    }
    let a_idx = lower.get(si).map_or(0, |x| x.1);
    let shift = Vec2::new(period, 0.0);
    push(a + shift, a_idx, &mut uv, &mut idx);
    // The cut's inner points, shared by both sides.
    let mut cut: Vec<(Vec2, usize)> = Vec::new();
    for q in inner {
        let w = if swapped { swap(q) } else { q };
        points.push(s.point(w.x, w.y));
        cut.push((q, points.len() - 1));
    }
    for &(q, i) in &cut {
        push(q + shift, i, &mut uv, &mut idx);
    }
    match (&upper, pole) {
        (Some(up), _) => {
            let m = up.len();
            let first = up.get(bj).map_or(b, |x| x.0);
            // The upper loop runs in -u; place its point bj at b + period.
            let off = Vec2::new(b.x + period - first.x, 0.0);
            for k in 0..=m {
                if let Some((p, i)) = ext(up, bj, k, -1.0) {
                    push(p + off, i, &mut uv, &mut idx);
                }
            }
        }
        (None, Some((at, pidx))) => {
            let pieces = n.clamp(16, 4096);
            for k in 0..=pieces {
                let x = a.x + period * (1.0 - k as f64 / pieces as f64);
                push(Vec2::new(x, at), pidx, &mut uv, &mut idx);
            }
        }
        (None, None) => return Err(fail("its strip has no upper side")),
    }
    for &(q, i) in cut.iter().rev() {
        push(q, i, &mut uv, &mut idx);
    }
    let outer = ring;
    // Holes into the strip's period.
    let mut hole_rings = Vec::new();
    for hl in &holes {
        let Some(&(p0, _)) = hl.pts.first() else {
            continue;
        };
        let k = ((p0.x - a.x) / period).floor();
        let off = Vec2::new(-k * period, 0.0);
        let mut r = Vec::new();
        for &(p, i) in &hl.pts {
            uv.push(p + off);
            idx.push(i);
            r.push((uv.len() - 1) as u32);
        }
        hole_rings.push(r);
    }
    Ok(Domain {
        uv: if swapped {
            uv.into_iter().map(swap).collect()
        } else {
            uv
        },
        idx,
        outer,
        holes: hole_rings,
        swapped,
    })
}

/// A loop's points: parameters and point index.
type Run = Vec<(Vec2, usize)>;

/// A loop round the surface as a run in the direction `dir` of u (+1 or -1), with
/// continuous parameters; the run's end is its start plus one period.
fn run(l: &UvLoop, dir: i64) -> Run {
    let mut pts = l.pts.clone();
    if l.winding.0 * dir < 0 {
        pts.reverse();
    }
    pts
}

/// A face whose loops all close in the parameter domain: the largest is the outer boundary,
/// the others are holes, moved by whole periods to lie inside it.
fn plain(
    face: u64,
    loops: &[UvLoop],
    pu: Option<f64>,
    pv: Option<f64>,
) -> Result<Domain, StepError> {
    let rings: Vec<Vec<Vec2>> = loops
        .iter()
        .map(|l| l.pts.iter().map(|p| p.0).collect())
        .collect();
    let outer_i = (0..rings.len())
        .max_by(|&a, &b| {
            let ar = |i: usize| rings.get(i).map_or(0.0, |r| area(r).abs());
            ar(a).total_cmp(&ar(b))
        })
        .ok_or(StepError::Tessellation {
            face,
            message: "it has no loop".into(),
        })?;
    let outer_pts = rings.get(outer_i).cloned().unwrap_or_default();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    let mut outer = Vec::new();
    let mut holes = Vec::new();
    for (k, l) in loops.iter().enumerate() {
        let mut off = Vec2::ZERO;
        if k != outer_i
            && let Some(&(p0, _)) = l.pts.first()
        {
            let su: &[f64] = if pu.is_some() {
                &[0.0, -1.0, 1.0]
            } else {
                &[0.0]
            };
            let sv: &[f64] = if pv.is_some() {
                &[0.0, -1.0, 1.0]
            } else {
                &[0.0]
            };
            'find: for &a in su {
                for &b in sv {
                    let o = Vec2::new(a * pu.unwrap_or(0.0), b * pv.unwrap_or(0.0));
                    if inside(p0 + o, &outer_pts) {
                        off = o;
                        break 'find;
                    }
                }
            }
        }
        let mut r = Vec::with_capacity(l.pts.len());
        for &(p, i) in &l.pts {
            uv.push(p + off);
            idx.push(i);
            r.push((uv.len() - 1) as u32);
        }
        if k == outer_i {
            outer = r;
        } else {
            holes.push(r);
        }
    }
    Ok(Domain {
        uv,
        idx,
        outer,
        holes,
        swapped: false,
    })
}
