//! The walls of one wrapped removal at a given radius: the boundary rings of what it removes on
//! the unrolled plane, each edge moved by what the cutter's footprint on that cylinder adds.
//!
//! Source: the footprint and its circumscribing ellipse are derived in the parent module
//! ([`super`]). A ring at radius ρ is the drawn ring with every edge's line moved outwards
//! (away from the removal) by g(n) = h_E(n) − R, where h_E is the support function of the
//! ellipse of semi-axes R (along the axis) and k·R (around it): the Minkowski sum of a convex
//! polygon with a convex set adds the set's support in each edge's direction (R. Schneider,
//! "Convex Bodies: The Brunn–Minkowski Theory", 2nd ed., Cambridge 2014, §1.7: h_{K+L} =
//! h_K + h_L; the erosion of a convex set by a convex set subtracts it, §3.1). New vertices are
//! the intersections of consecutive moved lines (the mitre).
//!
//! At a corner of the removal (its boundary turns left) the mitre holds every point the cutter
//! reaches, because the removal there is an intersection of half-planes. At a corner of the
//! material (it turns right) the true wall is the material's corner eroded by the ellipse: its
//! support function −g over the corner's fan of normals, which the two moved edges alone may
//! overstate where the ellipse curves less than the drawn corner, near normals around the axis.
//! The overstatement φ at the mitre satisfies φ + φ'' = ρ_E − R (ρ_E the ellipse's radius of
//! curvature for that normal) with φ = 0 at the fan's ends, so by the comparison principle for
//! that equation on an interval shorter than π it is at most Q·(sec(Φ/2) − 1) for a fan of
//! width Φ where ρ_E ≥ R − Q; where that bound is loose, φ is sampled with its Lipschitz bound.
//! Every line is then moved out by the largest bound, so the walls never stand inside the cut.
//!
//! An edge that shortens to nothing between two removal corners is dropped at every radius,
//! which only enlarges the removal (one half-plane fewer in an intersection); between two
//! material corners only if it is redundant at every radius. Anything else (walls that meet,
//! a corner where the wall would stand inside the cut by more than the budget) is an error in
//! words, never a wall moved silently.

use pathcraft_geom::Vec2;
use pathcraft_geom::m;

use crate::derive::LINEAR_TOL;
use crate::derive::MAX_SEGMENTS;

/// The share of [`LINEAR_TOL`] each approximation of a wall may use: the corner bound and the
/// mapping of a facet onto the cylinder. The walls are moved out by their sum, so a wall stands
/// at most half [`LINEAR_TOL`] outside the true one there (leftover), never inside it (a false
/// gouge).
pub(crate) const SHARE: f64 = LINEAR_TOL / 4.0;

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
    /// The ellipse's stretch around the axis at radius `rho`: r_w·asin(R/ρ)/R.
    pub fn k(&self, rho: f64) -> f64 {
        self.rw * asin(self.r / rho) / self.r
    }

    /// How far the edge of outward normal `n` moves at stretch `k`.
    pub fn g(&self, n: Vec2, k: f64) -> f64 {
        self.r * ((n.x * n.x + k * k * n.y * n.y).sqrt() - 1.0)
    }

    /// The ellipse's radius of curvature at its point of normal `n`.
    fn curvature_radius(&self, n: Vec2, k: f64) -> f64 {
        let q = n.x * n.x + k * k * n.y * n.y;
        self.r * k * k / (q * q.sqrt())
    }

    /// Radii from `rho_top` down to `rho_floor` (both included, descending) at which a line's
    /// offset, convex in ρ, is interpolated within [`LINEAR_TOL`] (an overstatement): the
    /// offset's second derivative is at most R·(k'² + k·k'') at the floor, where both are
    /// largest.
    pub fn levels(&self, rho_top: f64, rho_floor: f64) -> Result<Vec<f64>, String> {
        let (r, rho) = (self.r, rho_floor);
        let s = (rho * rho - r * r).sqrt();
        let k1 = self.rw / (rho * s);
        let k2 = self.rw * (2.0 * rho * rho - r * r) / (rho * rho * s * s * s);
        let second = r * (k1 * k1 + self.k(rho) * k2);
        let depth = rho_top - rho_floor;
        let step = (8.0 * LINEAR_TOL / second).sqrt();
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
        let pts = &ring.pts;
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
    levels: Vec<f64>,
) -> Result<(Vec<f64>, Vec<Wall>), String> {
    let mut chains: Vec<Chain> = rings.iter().map(Chain::new).collect::<Result<_, _>>()?;
    let ks = |levels: &[f64]| -> Vec<f64> { levels.iter().map(|&r| grow.k(r)).collect() };
    // Drop lines until none runs backwards: each step drops one, so at most all of them.
    let k = ks(&levels);
    let total: usize = chains.iter().map(Chain::len).sum();
    if levels.len().saturating_mul(total) > MAX_SEGMENTS {
        return Err(format!(
            "its walls need more than {MAX_SEGMENTS} edges over {} radii",
            levels.len()
        ));
    }
    for c in &mut chains {
        while drop_reversed(c, grow, &k)? {}
    }
    let k = ks(&levels);
    // How far the mitres at the material's corners may stand inside the cut.
    let mut corner = 0.0_f64;
    for c in &chains {
        for &k in &k {
            corner = corner.max(corner_bound(c, grow, k)?);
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
        let verts = k
            .iter()
            .map(|&k| c.vertices(&|n| grow.g(n, k) + shift))
            .collect::<Result<Vec<_>, _>>()?;
        out.push(Wall {
            verts,
            period: c.period(),
        });
    }
    Ok((levels, out))
}

/// Drops the first line whose segment runs backwards at one of the stretches `ks` where that
/// is allowed (see the module); `Ok(true)` when one was dropped.
fn drop_reversed(c: &mut Chain, grow: Grow, ks: &[f64]) -> Result<bool, String> {
    let per: Vec<Vec<Vec2>> = ks
        .iter()
        .map(|&k| c.vertices(&|n| grow.g(n, k)))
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

/// The most a mitre at a corner of the material may stand inside the cut at stretch `k` (see
/// the module).
fn corner_bound(c: &Chain, grow: Grow, k: f64) -> Result<f64, String> {
    let drawn = c.vertices(&|_| 0.0)?;
    let moved = c.vertices(&|n| grow.g(n, k))?;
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
        let normal = |t: f64| {
            let b = a1 - fan * t;
            Vec2::new(m::cos(b), m::sin(b))
        };
        // The largest |sin| of a normal in the fan: at an end, or 1 where it passes ±90°.
        let mut s = m1.y.abs().max(m2.y.abs());
        let b2 = a1 - fan;
        let quarter = std::f64::consts::FRAC_PI_2;
        for q in [-3.0, -1.0, 1.0, 3.0] {
            let b = q * quarter;
            if (b2..=a1).contains(&b) {
                s = 1.0;
            }
        }
        let flat = grow.curvature_radius(Vec2::new((1.0 - s * s).max(0.0).sqrt(), s), k);
        let q = (grow.r - flat).max(0.0);
        let closed = q * (1.0 / m::cos(fan / 2.0) - 1.0);
        let bound = if closed <= SHARE {
            closed
        } else {
            let lip = (w - v).length() + grow.r * (k * k - 1.0) / 2.0;
            let n = ((fan * lip / (SHARE / 2.0)).ceil() as usize).max(1);
            if n > crate::derive::MAX_POINTS_PER_CURVE {
                return Err(format!(
                    "its corner at {v} needs more than {} samples to bound",
                    crate::derive::MAX_POINTS_PER_CURVE
                ));
            }
            let mut top = f64::NEG_INFINITY;
            for j in 0..=n {
                let mm = normal(j as f64 / n as f64);
                top = top.max(mm.dot(w - v) + grow.g(mm, k));
            }
            top + lip * (fan / n as f64) / 2.0
        };
        worst = worst.max(bound);
    }
    Ok(worst)
}
