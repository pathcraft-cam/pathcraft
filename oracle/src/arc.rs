//! Arcs and helices in the simulator (docs/oracle.md §2 step 3): the oracle's own reading of a
//! G2/G3 event as a path in joint space, its chords, and the exact quantities the static checks
//! need (axis feed components, the extreme points for the envelope, the descent angle).
//!
//! The path is `P(θ) = c + r(θ)·(cos(sθ)·u + sin(sθ)·v) + n·h·θ/Θ` for `θ ∈ [0, Θ]`, with `u`
//! the unit vector from the centre to the start, `v = n × u`, `s = +1` for a counter-clockwise
//! (right-handed about `n`) turn and `−1` otherwise, `h` the travel along `n` (helices), and
//! `r(θ)` linear from the start to the end radius (the parser accepts a small mismatch; the path
//! then ends exactly where the program says).
//!
//! **Chords.** The arc is split into `k` pieces of equal angle `φ`. Between its ends a chord
//! deviates from the arc point of the same parameter by at most `φ²·(r_max + 2|r'|)/8`: the
//! difference vanishes at both ends and its second derivative in the piece parameter is bounded
//! by `φ²·(r_max + 2|r'|)` (`r' = dr/dθ`), and linear interpolation of such a function errs by at
//! most an eighth of that bound. `k` is the smallest count that keeps this below the chord
//! tolerance `ε_arc`, so every point of the controller's path lies within `ε_arc` of the
//! simulated chord point at the same parameter, along every axis (also Z for G18/G19 arcs).
//!
//! Source: the circular helix and its derivatives (elementary differential geometry); the
//! interpolation error bound `|f(t)| ≤ t(1−t)/2 · max|f''|` for a function vanishing at both
//! ends, e.g. K. E. Atkinson, "An Introduction to Numerical Analysis" (2nd ed., 1989), §3.2;
//! the arc semantics of RS274NGC (NISTIR 6556, §3.5.3) as read by `pathcraft-gcode`.

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;

/// Most chords one arc may become; more is an `unsupported` finding, never a coarser split.
pub const MAX_CHORDS: usize = 1 << 20;

const TAU: f64 = 2.0 * m::PI;

/// A G2/G3 path in joint space (X/Y/Z in mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcPath {
    from: Vec3,
    to: Vec3,
    center: Vec3,
    n: Vec3,
    u: Vec3,
    v: Vec3,
    r0: f64,
    r1: f64,
    /// `+1` counter-clockwise about `n`, `−1` clockwise.
    s: f64,
    /// Total sweep Θ (rad), above 0.
    total: f64,
    /// Travel along `n` from start to end (mm).
    h: f64,
}

impl ArcPath {
    /// The path of an arc event. `center` lies in the arc plane through `from`; the sweep is in
    /// (0°, 360°] (a full turn when start and end coincide in the plane) plus `turns` full turns.
    pub fn new(
        from: Vec3,
        to: Vec3,
        center: Vec3,
        normal: UnitVec3,
        ccw: bool,
        turns: u32,
    ) -> Result<ArcPath, String> {
        let n = normal.get();
        let in_plane = |p: Vec3| {
            let d = p - center;
            d - n * d.dot(n)
        };
        let a = in_plane(from);
        let b = in_plane(to);
        let (r0, r1) = (a.length(), b.length());
        if !(r0.is_finite() && r1.is_finite() && from.is_finite() && to.is_finite()) {
            return Err("the arc is not finite".to_owned());
        }
        if r0 <= 0.0 || r1 <= 0.0 {
            return Err("the arc has a zero radius".to_owned());
        }
        let u = a * (1.0 / r0);
        let v = n.cross(u);
        let bu = b * (1.0 / r1);
        let s = if ccw { 1.0 } else { -1.0 };
        // Signed angle from u to the end direction, (−π, π], counter-clockwise positive.
        let ang = m::atan2(u.cross(bu).dot(n), u.dot(bu));
        let mut sweep = s * ang;
        if sweep <= 0.0 {
            sweep += TAU;
        }
        let total = sweep + TAU * f64::from(turns);
        let h = (to - from).dot(n);
        if !(total.is_finite() && h.is_finite()) {
            return Err("the arc is not finite".to_owned());
        }
        Ok(ArcPath {
            from,
            to,
            center: center + n * (from - center).dot(n),
            n,
            u,
            v,
            r0,
            r1,
            s,
            total,
            h,
        })
    }

    /// The arc as a circular helix about an axis parallel to Z (a G17 arc), for the thread
    /// mill's exact sweep (oracle.md §2c item 3). It returns the helix at the mean radius and
    /// the radius drift `|r₁ − r₀|` the parser accepts as a spiral. `None` when the arc's plane
    /// is not normal to Z.
    pub fn z_helix(&self) -> Option<(crate::thread::Helix, f64)> {
        let nz = self.n.z;
        if (nz.abs() - 1.0).abs() > 1e-12 || self.n.x.abs() > 1e-12 || self.n.y.abs() > 1e-12 {
            return None;
        }
        let sign = nz.signum();
        Some((
            crate::thread::Helix {
                cx: self.center.x,
                cy: self.center.y,
                e: 0.5 * (self.r0 + self.r1),
                alpha0: m::atan2(self.u.y, self.u.x),
                sweep: sign * self.s * self.total,
                z0: self.from.z,
                k: sign * self.h / self.total,
            },
            (self.r1 - self.r0).abs(),
        ))
    }

    /// Total sweep (rad).
    pub fn sweep(&self) -> f64 {
        self.total
    }

    fn r(&self, theta: f64) -> f64 {
        self.r0 + (self.r1 - self.r0) * (theta / self.total)
    }

    /// `dr/dθ` (mm/rad).
    fn dr(&self) -> f64 {
        (self.r1 - self.r0) / self.total
    }

    /// `dh/dθ` (mm/rad): the pitch along the normal.
    fn pitch(&self) -> f64 {
        self.h / self.total
    }

    /// The point at angle `θ`; exactly the event's end points at `0` and `Θ`.
    pub fn point(&self, theta: f64) -> Vec3 {
        if theta <= 0.0 {
            return self.from;
        }
        if theta >= self.total {
            return self.to;
        }
        let (sn, cs) = (m::sin(self.s * theta), m::cos(self.s * theta));
        self.center
            + (self.u * cs + self.v * sn) * self.r(theta)
            + self.n * (self.h * (theta / self.total))
    }

    /// `dP/dθ` at `θ`.
    pub fn tangent(&self, theta: f64) -> Vec3 {
        let (sn, cs) = (m::sin(self.s * theta), m::cos(self.s * theta));
        let radial = self.u * cs + self.v * sn;
        let around = (self.v * cs - self.u * sn) * self.s;
        around * self.r(theta) + radial * self.dr() + self.n * self.pitch()
    }

    /// Path length (mm): the helix length at the mean radius (the radius mismatch the parser
    /// accepts changes it by far less than the feed tolerance).
    pub fn length(&self) -> f64 {
        let r = 0.5 * (self.r0 + self.r1);
        self.total * (r * r + self.pitch() * self.pitch()).sqrt()
    }

    /// Chord count for chord tolerance `eps` (see the module note), at least 1.
    pub fn chord_count(&self, eps: f64) -> Result<usize, String> {
        let curv = self.r0.max(self.r1) + 2.0 * self.dr().abs();
        let phi = (8.0 * eps / curv).sqrt();
        if !(phi.is_finite() && phi > 0.0) {
            return Err(format!("chord tolerance {eps} mm is invalid for this arc"));
        }
        // At most a quarter turn per chord keeps the descent and extreme checks local.
        let k = (self.total / phi.min(m::PI / 2.0)).ceil();
        if !(k.is_finite() && k <= MAX_CHORDS as f64) {
            return Err(format!(
                "the arc needs more than {MAX_CHORDS} chords of {eps} mm (radius {} mm, sweep {} rad)",
                self.r0.max(self.r1),
                self.total
            ));
        }
        Ok((k as usize).max(1))
    }

    /// The chord end angles `θ₀ = 0 < θ₁ < … < θ_k = Θ`.
    pub fn chord_angles(&self, k: usize) -> Vec<f64> {
        let k = k.max(1);
        (0..=k)
            .map(|i| {
                if i == k {
                    self.total
                } else {
                    self.total * (i as f64 / k as f64)
                }
            })
            .collect()
    }

    /// Angles in `[a, b]` where `sθ − phase ≡ 0 (mod π)`: the first and the last few. The values
    /// they stand for alternate in sign with a radius linear in θ, so the extremes of a family
    /// lie among its first and last two members.
    fn hits(&self, phase: f64, a: f64, b: f64) -> Vec<f64> {
        // sθ = phase + kπ  ⇒  θ ≡ s·phase (mod π).
        let base = (self.s * phase).rem_euclid(m::PI);
        let k0 = ((a - base) / m::PI).ceil().max(0.0);
        let k1 = ((b - base) / m::PI).floor();
        if !(k0.is_finite() && k1.is_finite()) || k1 < k0 {
            return Vec::new();
        }
        let at = |k: f64| base + k * m::PI;
        let mut out = Vec::new();
        let mut k = k0;
        while k <= k1 && k < k0 + 4.0 {
            out.push(at(k));
            k += 1.0;
        }
        let mut k = (k1 - 3.0).max(k);
        while k <= k1 {
            out.push(at(k));
            k += 1.0;
        }
        out.retain(|&t| t >= a && t <= b);
        out
    }

    /// Phase of the in-plane cosine of axis `k` (`P_k − c_k = r·A·cos(sθ − φ)`), and `A`.
    fn axis_phase(&self, k: usize) -> (f64, f64) {
        let (uk, vk) = (comp(self.u, k), comp(self.v, k));
        (m::atan2(vk, uk), (uk * uk + vk * vk).sqrt())
    }

    /// How far (rad) a radius changing along the sweep moves a peak away from where the circle
    /// of the same radius has it.
    fn shift(&self) -> f64 {
        2.0 * m::atan2(self.dr().abs(), self.r0.min(self.r1)) + 1e-9
    }

    /// The largest `f` near `t`: golden-section search over `[t − shift, t + shift]` within the
    /// sweep, where `f` has a single peak.
    fn refine(&self, t: f64, f: &dyn Fn(f64) -> f64) -> (f64, f64) {
        let h = self.shift();
        let (mut lo, mut hi) = ((t - h).max(0.0), (t + h).min(self.total));
        let mut best = (t, f(t));
        if hi <= lo {
            return best;
        }
        let phi = (5.0f64.sqrt() - 1.0) / 2.0;
        let mut x1 = hi - phi * (hi - lo);
        let mut x2 = lo + phi * (hi - lo);
        let (mut f1, mut f2) = (f(x1), f(x2));
        for _ in 0..80 {
            if f1 < f2 {
                lo = x1;
                x1 = x2;
                f1 = f2;
                x2 = lo + phi * (hi - lo);
                f2 = f(x2);
            } else {
                hi = x2;
                x2 = x1;
                f2 = f1;
                x1 = hi - phi * (hi - lo);
                f1 = f(x1);
            }
        }
        for c in [(x1, f1), (x2, f2)] {
            if c.1 > best.1 {
                best = c;
            }
        }
        best
    }

    /// The largest `f` near the candidate angle `t` (see [`ArcPath::descent_candidates`]).
    pub fn peak(&self, t: f64, f: &dyn Fn(f64) -> f64) -> f64 {
        self.refine(t, f).1
    }

    /// The points where an axis coordinate reaches an extreme inside the sweep (besides the end
    /// points): the arc's axis-aligned bounding box is the box of these and the end points.
    pub fn extremes(&self) -> Vec<Vec3> {
        let mut out = Vec::new();
        for k in 0..3 {
            let (phase, amp) = self.axis_phase(k);
            if amp <= 1e-12 {
                continue;
            }
            let c = comp(self.center, k);
            for t in self.hits(phase, 0.0, self.total) {
                // Which extreme this is: the sign of the offset from the centre.
                let sign = if comp(self.point(t), k) >= c {
                    1.0
                } else {
                    -1.0
                };
                let (t, _) = self.refine(t, &|x| sign * comp(self.point(x), k));
                if t > 0.0 && t < self.total {
                    out.push(self.point(t));
                }
            }
        }
        out
    }

    /// For each axis, the largest `|T_k|/|T|` along the path: the axis share of the feed.
    pub fn axis_shares(&self) -> [f64; 3] {
        let mut out = [0.0f64; 3];
        // Candidates: the end points and where an in-plane tangent component peaks.
        let mut ts = vec![0.0, self.total];
        for k in 0..3 {
            let (phase, amp) = self.axis_phase(k);
            if amp > 1e-12 {
                // T_k ∝ sin(sθ − φ): peaks where sθ − (φ + π/2) ≡ 0 (mod π).
                ts.extend(self.hits(phase + m::PI / 2.0, 0.0, self.total));
            }
        }
        for (k, o) in out.iter_mut().enumerate() {
            let share = |x: f64| {
                let tg = self.tangent(x);
                let len = tg.length();
                if len > 0.0 {
                    comp(tg, k).abs() / len
                } else {
                    0.0
                }
            };
            for &t in &ts {
                *o = o.max(self.refine(t, &share).1);
            }
        }
        out
    }

    /// Candidate angles in `[a, b]` for the steepest descent of the path: the ends, and where the
    /// in-plane horizontal tangent component vanishes when the plane holds Z.
    pub fn descent_candidates(&self, a: f64, b: f64) -> Vec<f64> {
        let mut ts = vec![a, b];
        let (_, amp_z) = self.axis_phase(2);
        if amp_z > 1e-12 {
            for k in 0..2 {
                let (phase, amp) = self.axis_phase(k);
                if amp > 1e-12 {
                    ts.extend(self.hits(phase, a, b));
                }
            }
        }
        ts
    }
}

fn comp(p: Vec3, k: usize) -> f64 {
    match k {
        0 => p.x,
        1 => p.y,
        _ => p.z,
    }
}
