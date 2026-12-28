//! The walls of one wrapped removal at a given radius: the boundary rings of what it removes on
//! the unrolled plane, each edge moved by what the cutter's footprint on that cylinder adds.
//!
//! Source: the footprint is derived in the parent module ([`super`]): on the cylinder of
//! radius ρ, unrolled by arc length at r_w, the set F of (a, σ) with a² + (ρ·sin(σ/r_w))² ≤ R².
//! It is convex and symmetric, and holds the disc of radius R. Its support function in the
//! direction (n_a, n_σ) (both taken ≥ 0 by symmetry) is the largest n_a·√(R² − t²) + n_σ·r_w·
//! asin(t/ρ) over 0 ≤ t ≤ R; setting the derivative to zero and squaring gives, for u = t²,
//! n_a²·u² − (n_a²ρ² + n_σ²r_w²)·u + n_σ²r_w²R² = 0, whose smaller root lies in [0, R²] (the
//! polynomial is ≥ 0 at 0 and ≤ 0 at R²): a closed form ([`Grow::support`]).
//!
//! A ring at radius ρ is the drawn ring with every edge's line moved outwards (away from the
//! removal) by g(n) = h_F(n) − R: the Minkowski sum of a convex polygon with a convex set adds
//! the set's support in each edge's direction (R. Schneider, "Convex Bodies: The
//! Brunn–Minkowski Theory", 2nd ed., Cambridge 2014, §1.7: h_{K+L} = h_K + h_L; the erosion of
//! a convex set by a convex set subtracts it, §3.1). New vertices are the intersections of
//! consecutive moved lines (the mitre). g is convex in ρ (a largest of convex functions of ρ:
//! asin(t/ρ) is), so a facet between two radii stands outside the wall between them; radii are
//! added until twice the gap at each interval's middle, which bounds the gap of a convex
//! function's chord, is at most [`LEVEL_SHARE`].
//!
//! At a corner of the removal (its boundary turns left) the mitre holds every point the cutter
//! reaches, because the removal there is an intersection of half-planes. At a corner of the
//! material (it turns right) the true wall is the material's corner eroded by F: the
//! constraint m·(p − v) ≤ −g(m) for every normal m of the corner's fan, of which the mitre
//! meets only the two ends. How far the mitre violates the others, φ(m) = m·(w − v) + g(m)
//! (0 at the fan's ends), is bounded by branch and bound over the fan with φ's Lipschitz
//! constant |w − v| + R·√(k² − 1), k·R the footprint's half-width around the axis: g's
//! derivative is the support point's component along the fan, and the support point lies
//! between the circles of radius R and k·R. Every line is then moved out by the largest bound
//! plus a facet's share, so the walls never stand inside the cut.
//!
//! An edge that shortens to nothing between two removal corners is dropped at every radius,
//! which only enlarges the removal (one half-plane fewer in an intersection); between two
//! material corners only if it is redundant at every radius. Anything else (walls that meet,
//! a corner where the wall would stand inside the cut by more than the budget) is an error in
//! words, never a wall moved silently.

use pathcraft_geom::Vec2;
use pathcraft_geom::m;

use pathcraft_geom::POINT_EPS;

use crate::derive::LINEAR_TOL;
use crate::derive::MAX_SEGMENTS;

/// The share of [`LINEAR_TOL`] the bound at a material corner may use, and as much again the
/// mapping of a facet onto the cylinder: the walls are moved out by their sum. Proposed to the
/// owner (D33) with [`LEVEL_SHARE`]: together a wall stands at most [`LINEAR_TOL`] outside the
/// true one from the wrap (leftover), never inside it (a false gouge).
pub(crate) const SHARE: f64 = LINEAR_TOL / 4.0;

/// The share of [`LINEAR_TOL`] the facets between two radii may stand outside the wall.
pub(crate) const LEVEL_SHARE: f64 = LINEAR_TOL / 2.0;

/// A boundary of a removal on the unrolled plane (x along the axis, y the arc length at the
/// wrap radius), the removal on the left of travel. `period` is 0 for a closed ring; for a
/// boundary that runs all the way around the cylinder it is the arc length (±circumference)
/// after which it repeats: its last point joins its first shifted by it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    pub pts: Vec<Vec2>,
    pub period: f64,
}

/// The cutter and the cylinder a removal's walls grow with: the tool radius and the wrap
/// radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Grow {
    pub r: f64,
    pub rw: f64,
}

pub(crate) fn asin(x: f64) -> f64 {
    m::atan2(x, (1.0 - x * x).max(0.0).sqrt())
}

impl Grow {
    /// The footprint's half-width around the axis at radius `rho`, in units of R:
    /// r_w·asin(R/ρ)/R.
    pub fn k(&self, rho: f64) -> f64 {
        self.rw * asin(self.r / rho) / self.r
    }

    /// The footprint's support function at radius `rho` in the direction `n` (unit).
    pub fn support(&self, n: Vec2, rho: f64) -> f64 {
        let (na, ns) = (n.x.abs(), n.y.abs());
        let (r, rw) = (self.r, self.rw);
        let a = na * na;
        let b = na * na * rho * rho + ns * ns * rw * rw;
        let c = ns * ns * rw * rw * r * r;
        let disc = (b * b - 4.0 * a * c).max(0.0);
        let u = if b > 0.0 {
            2.0 * c / (b + disc.sqrt())
        } else {
            0.0
        };
        let t = u.clamp(0.0, r * r).sqrt();
        na * (r * r - t * t).max(0.0).sqrt() + ns * rw * asin(t / rho)
    }

    /// How far the edge of outward normal `n` moves at radius `rho`.
    pub fn g(&self, n: Vec2, rho: f64) -> f64 {
        self.support(n, rho) - self.r
    }

    /// Radii from `rho_top` down to `rho_floor` (both included, descending), a first guess
    /// that [`walls`] refines: steps at which a chord of a function whose second derivative is
    /// R·(k'² + k·k'') at the floor (the largest k'' and |k'| take) stands within
    /// [`LEVEL_SHARE`] of it.
    pub fn levels(&self, rho_top: f64, rho_floor: f64) -> Result<Vec<f64>, String> {
        let (r, rho) = (self.r, rho_floor);
        let s = (rho * rho - r * r).sqrt();
        let k1 = self.rw / (rho * s);
        let k2 = self.rw * (2.0 * rho * rho - r * r) / (rho * rho * s * s * s);
        let second = r * (k1 * k1 + self.k(rho) * k2);
        let depth = rho_top - rho_floor;
        let step = (8.0 * LEVEL_SHARE / second).sqrt();
        let n = (depth / step).ceil();
        if n.is_nan() || n > MAX_SEGMENTS as f64 {
            return Err(format!(
                "its walls need more than {MAX_SEGMENTS} radii to follow the footprint"
            ));
        }
        let n = (n as usize).max(1);
        Ok((0..=n)
            .map(|i| {
                if i == n {
                    rho_floor
                } else {
                    rho_top - depth * i as f64 / n as f64
                }
            })
            .collect())
    }
}

/// The lines of one ring: a point on each (the drawn edge's start), its direction and outward
/// normal (unit).
#[derive(Debug, Clone)]
pub(crate) struct Chain {
    a: Vec<Vec2>,
    d: Vec<Vec2>,
    n: Vec<Vec2>,
    period: f64,
}

/// The ring's points less those within [`POINT_EPS`] (`geom`'s coincidence distance) of the
/// segment between their neighbours: a straight run drawn as two edges, or one rounded off
/// straight, is one line (two edges a rounding apart would meet far away).
fn straightened(ring: &Ring) -> Vec<Vec2> {
    let mut p = ring.pts.clone();
    let w = Vec2::new(0.0, ring.period);
    let mut i = 0;
    while i < p.len() && p.len() > 2 {
        let n = p.len();
        let prev = if i == 0 {
            p.get(n - 1).copied().unwrap_or_default() - w
        } else {
            p.get(i - 1).copied().unwrap_or_default()
        };
        let next = if i + 1 == n {
            p.first().copied().unwrap_or_default() + w
        } else {
            p.get(i + 1).copied().unwrap_or_default()
        };
        let q = p.get(i).copied().unwrap_or_default();
        let e = next - prev;
        let len = e.length();
        let off = if len > 0.0 {
            e.cross(q - prev).abs() / len
        } else {
            f64::INFINITY
        };
        if off <= POINT_EPS && (q - prev).dot(e) > 0.0 && (next - q).dot(e) > 0.0 {
            p.remove(i);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    p
}

/// The intersection of the lines n1·p = c1 and n2·p = c2.
fn meet(n1: Vec2, c1: f64, n2: Vec2, c2: f64) -> Option<Vec2> {
    let det = n1.cross(n2);
    if det == 0.0 {
        return None;
    }
    let p = Vec2::new((c1 * n2.y - c2 * n1.y) / det, (n1.x * c2 - n2.x * c1) / det);
    p.is_finite().then_some(p)
}

impl Chain {
    /// The ring's lines: zero-length edges skipped, consecutive edges in one direction merged.
    /// A ring that doubles back on itself is an error.
    pub fn new(ring: &Ring) -> Result<Chain, String> {
        let pts = &straightened(ring);
        let m = pts.len();
        let at = |i: usize| -> Vec2 {
            let p = pts.get(i % m.max(1)).copied().unwrap_or_default();
            if i >= m {
                p + Vec2::new(0.0, ring.period)
            } else {
                p
            }
        };
        let mut c = Chain {
            a: Vec::new(),
            d: Vec::new(),
            n: Vec::new(),
            period: ring.period,
        };
        for i in 0..m {
            let (p, q) = (at(i), at(i + 1));
            let e = q - p;
            let len = e.length();
            if !(len > 0.0 && len.is_finite()) {
                continue;
            }
            let d = e * (1.0 / len);
            if let Some(&last) = c.d.last()
                && last.cross(d) == 0.0
            {
                if last.dot(d) > 0.0 {
                    continue;
                }
                return Err(format!("its boundary doubles back on itself at {p}"));
            }
            c.a.push(p);
            c.d.push(d);
            c.n.push(Vec2::new(d.y, -d.x));
        }
        // The last edge and the first, across the join: one line, kept as the last.
        while c.d.len() > 2 {
            let (Some(&f), Some(&l)) = (c.d.first(), c.d.last()) else {
                break;
            };
            if l.cross(f) != 0.0 {
                break;
            }
            if l.dot(f) < 0.0 {
                return Err("its boundary doubles back on itself".to_owned());
            }
            c.a.remove(0);
            c.d.remove(0);
            c.n.remove(0);
        }
        if c.a.len() < 3 && c.period == 0.0 {
            return Err("its boundary encloses no area".to_owned());
        }
        if c.a.is_empty() {
            return Err("its boundary has no length".to_owned());
        }
        Ok(c)
    }

    pub fn len(&self) -> usize {
        self.a.len()
    }

    pub fn period(&self) -> f64 {
        self.period
    }

    /// Line `i` (any index; past the end, the lines repeat shifted by the period): its normal
    /// and its offset when moved out by `out`.
    fn line(&self, i: usize, out: &dyn Fn(Vec2) -> f64) -> (Vec2, f64) {
        let m = self.a.len();
        let j = i % m.max(1);
        let n = self.n.get(j).copied().unwrap_or_default();
        let mut a = self.a.get(j).copied().unwrap_or_default();
        if i >= m {
            a = a + Vec2::new(0.0, self.period);
        }
        (n, n.dot(a) + out(n))
    }

    /// The turn at the vertex after line `i`: positive at a corner of the removal.
    pub fn turn(&self, i: usize) -> f64 {
        let m = self.d.len();
        let (Some(&a), Some(&b)) = (self.d.get(i % m.max(1)), self.d.get((i + 1) % m.max(1)))
        else {
            return 0.0;
        };
        a.cross(b)
    }

    /// The vertices with every line moved out by `out(n)`: vertex `i` ends line `i`.
    pub fn vertices(&self, out: &dyn Fn(Vec2) -> f64) -> Result<Vec<Vec2>, String> {
        let m = self.a.len();
        let mut v = Vec::with_capacity(m);
        for i in 0..m {
            let (n1, c1) = self.line(i, out);
            let (n2, c2) = self.line(i + 1, out);
            let p = match meet(n1, c1, n2, c2) {
                Some(p) => p,
                // One line continuing across the join of a boundary that runs around (it has
                // no corner there): the join point, moved with the line.
                None if n1 == n2 && self.period != 0.0 => {
                    let j = (i + 1) % m;
                    let a = self.a.get(j).copied().unwrap_or_default();
                    let a = if i + 1 >= m {
                        a + Vec2::new(0.0, self.period)
                    } else {
                        a
                    };
                    a + n1 * (c1 - n1.dot(a))
                }
                None => return Err("two consecutive edges are parallel".to_owned()),
            };
            v.push(p);
        }
        Ok(v)
    }

    /// Line `i`'s segment among `v` (its vertices): from the end of the line before.
    pub fn segment(&self, v: &[Vec2], i: usize) -> (Vec2, Vec2) {
        let m = v.len();
        let end = v.get(i).copied().unwrap_or_default();
        let start = if i == 0 {
            v.get(m.wrapping_sub(1)).copied().unwrap_or_default() - Vec2::new(0.0, self.period)
        } else {
            v.get(i - 1).copied().unwrap_or_default()
        };
        (start, end)
    }

    /// Whether line `i`'s segment among `v` runs against the line's direction.
    fn reversed(&self, v: &[Vec2], i: usize) -> bool {
        let (s, e) = self.segment(v, i);
        (e - s).dot(self.d.get(i).copied().unwrap_or_default()) < 0.0
    }

    fn drop_line(&mut self, i: usize) {
        if i < self.a.len() {
            self.a.remove(i);
            self.d.remove(i);
            self.n.remove(i);
        }
    }
}

/// One removal's ring at the radii of its levels.
#[derive(Debug, Clone)]
pub(crate) struct Wall {
    /// Per level (descending radii, the parent's), the vertices: vertex `i` ends line `i`.
    pub verts: Vec<Vec<Vec2>>,
    pub period: f64,
}

impl Wall {
    /// The closed polygon at level `j`, as points (a ring that runs around repeats by its
    /// period: the caller shifts copies).
    pub fn at(&self, j: usize) -> &[Vec2] {
        self.verts.get(j).map_or(&[], |v| v.as_slice())
    }
}

/// The rings of one removal at radii `levels` (descending, from the top), every edge moved out
/// by the footprint of `grow`. Between two radii each edge's facet is plane in (x, s, ρ): both
/// its ends lie on the edge's line at each radius, and the two lines are parallel. Errors say
/// what cannot be represented.
pub(crate) fn walls(
    rings: &[Ring],
    grow: Grow,
    mut levels: Vec<f64>,
) -> Result<(Vec<f64>, Vec<Wall>), String> {
    let mut chains: Vec<Chain> = rings.iter().map(Chain::new).collect::<Result<_, _>>()?;
    let total: usize = chains.iter().map(Chain::len).sum();
    let too_many = |levels: usize| {
        format!("its walls need more than {MAX_SEGMENTS} edges over {levels} radii")
    };
    // Radii until every line's facets stand within LEVEL_SHARE of its wall.
    let normals: Vec<Vec2> = chains.iter().flat_map(|c| c.n.iter().copied()).collect();
    let mut j = 0;
    while j + 1 < levels.len() {
        if levels.len().saturating_mul(total) > MAX_SEGMENTS {
            return Err(too_many(levels.len()));
        }
        let (Some(&hi), Some(&lo)) = (levels.get(j), levels.get(j + 1)) else {
            break;
        };
        let mid = (hi + lo) / 2.0;
        let gap = normals
            .iter()
            .map(|&n| (grow.g(n, hi) + grow.g(n, lo)) / 2.0 - grow.g(n, mid))
            .fold(0.0, f64::max);
        if 2.0 * gap > LEVEL_SHARE && mid < hi && mid > lo {
            levels.insert(j + 1, mid);
        } else {
            j += 1;
        }
    }
    // Drop lines until none runs backwards: each step drops one, so at most all of them.
    let mut work = 0usize;
    for c in &mut chains {
        while drop_reversed(c, grow, &levels, &mut work)? {}
    }
    // How far the mitres at the material's corners may stand inside the cut.
    let mut corner = 0.0_f64;
    let mut samples = 0usize;
    for c in &chains {
        for &rho in &levels {
            corner = corner.max(corner_bound(c, grow, rho, &mut samples)?);
        }
    }
    if corner > SHARE {
        return Err(format!(
            "at a corner of the material its wrapped wall is rounded by up to {corner:.4} mm, \
             more than the {SHARE} mm the reference represents"
        ));
    }
    let shift = corner + SHARE;
    let mut out = Vec::with_capacity(chains.len());
    for c in &chains {
        let verts = levels
            .iter()
            .map(|&rho| c.vertices(&|n| grow.g(n, rho) + shift))
            .collect::<Result<Vec<_>, _>>()?;
        out.push(Wall {
            verts,
            period: c.period(),
        });
    }
    Ok((levels, out))
}

/// Drops the first line whose segment runs backwards at one of the radii `levels` where that
/// is allowed (see the module); `Ok(true)` when one was dropped. `work` counts the vertices
/// computed, capped at [`MAX_SEGMENTS`].
fn drop_reversed(
    c: &mut Chain,
    grow: Grow,
    levels: &[f64],
    work: &mut usize,
) -> Result<bool, String> {
    *work = work.saturating_add(levels.len().saturating_mul(c.len()));
    if *work > MAX_SEGMENTS {
        return Err(format!(
            "its walls need more than {MAX_SEGMENTS} vertices computed to drop vanishing edges"
        ));
    }
    let per: Vec<Vec<Vec2>> = levels
        .iter()
        .map(|&rho| c.vertices(&|n| grow.g(n, rho)))
        .collect::<Result<_, _>>()?;
    let m = c.len();
    for i in 0..m {
        let back: Vec<bool> = per.iter().map(|v| c.reversed(v, i)).collect();
        if !back.iter().any(|&b| b) {
            continue;
        }
        let (before, after) = (c.turn(i + m - 1), c.turn(i));
        let fine = if before > 0.0 && after > 0.0 {
            true
        } else if before < 0.0 && after < 0.0 {
            back.iter().all(|&b| b)
        } else {
            false
        };
        let (s, _) = c.segment(per.first().map_or(&[][..], |v| v.as_slice()), i);
        if !fine || m <= 3 {
            return Err(format!(
                "its walls meet below the surface near {s}: an edge vanishes as the cutter's \
                 footprint widens with depth"
            ));
        }
        c.drop_line(i);
        // The two lines now meeting must still turn the same way.
        let l = c.len();
        let t = c.turn((i + l - 1) % l);
        if (before > 0.0) != (t > 0.0) {
            return Err(format!(
                "its walls meet below the surface near {s}: a short edge between two corners \
                 vanishes as the cutter's footprint widens with depth"
            ));
        }
        return Ok(true);
    }
    Ok(false)
}

/// The most a mitre at a corner of the material may stand inside the cut at radius `rho` (see
/// the module). `samples` counts the normals tried, capped at [`MAX_SEGMENTS`].
fn corner_bound(c: &Chain, grow: Grow, rho: f64, samples: &mut usize) -> Result<f64, String> {
    let drawn = c.vertices(&|_| 0.0)?;
    let moved = c.vertices(&|n| grow.g(n, rho))?;
    let k = grow.k(rho);
    let m = c.len();
    let mut worst = 0.0_f64;
    for i in 0..m {
        if c.turn(i) >= 0.0 {
            continue;
        }
        let (Some(&v), Some(&w)) = (drawn.get(i), moved.get(i)) else {
            continue;
        };
        let (n1, _) = c.line(i, &|_| 0.0);
        let (n2, _) = c.line(i + 1, &|_| 0.0);
        // The material's outward normals run from −n1 to −n2, turning clockwise.
        let (m1, m2) = (-n1, -n2);
        let fan = m::atan2(m1.cross(m2), m1.dot(m2)).abs();
        if fan == 0.0 {
            continue;
        }
        let a1 = m::atan2(m1.y, m1.x);
        let phi = |t: f64| {
            let b = a1 - fan * t;
            let mm = Vec2::new(m::cos(b), m::sin(b));
            mm.dot(w - v) + grow.g(mm, rho)
        };
        let lip = (w - v).length() + grow.r * (k * k - 1.0).max(0.0).sqrt();
        // Branch and bound: an interval of the fan (in fractions of it) bounds φ by the larger
        // end plus the Lipschitz constant times half its width; split those whose bound could
        // exceed the largest value seen by more than a quarter of the corner's share.
        let mut seen = 0.0_f64;
        let mut stack = vec![(0.0, 1.0, 0.0, 0.0)];
        let mut bound = 0.0_f64;
        while let Some((a, b, fa, fb)) = stack.pop() {
            *samples = samples.saturating_add(1);
            if *samples > MAX_SEGMENTS {
                return Err(format!(
                    "its corners need more than {MAX_SEGMENTS} normals tried to bound"
                ));
            }
            let up = f64::max(fa, fb) + lip * fan * (b - a) / 2.0;
            if up <= seen + SHARE / 4.0 {
                bound = bound.max(up);
                continue;
            }
            let mid = (a + b) / 2.0;
            let fm = phi(mid);
            seen = seen.max(fm);
            if !(mid > a && mid < b) {
                bound = bound.max(up);
                continue;
            }
            stack.push((a, mid, fa, fm));
            stack.push((mid, b, fm, fb));
        }
        worst = worst.max(bound);
    }
    Ok(worst)
}
