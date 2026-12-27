//! Moves whose tool axis turns (M7.6; docs/oracle.md §2 step 1b, "A feed move that turns a
//! rotary joint"): a feed move of a machine with one part-side rotary joint whose angle changes
//! while the linear axes move, interpolated in joint space as the controller does (gcode.md §2
//! item 15: every axis "at constant speed", having "completed the same fraction of its required
//! motion as the other axes").
//!
//! With the joint's direction `k` through the point `c`, the linear axes' tip `x(s) = x₀ + s·Δx`
//! (the tool side's translation, `s ∈ [0, 1]`) and the angle `θ(s) = θ₀ + s·Δθ`, the oracle's
//! forward kinematics ([`crate::fk`]) puts the tip at `p(s) = R(−θ(s))·(x(s) − c) + c` and the
//! tool axis at `R(−θ(s))·(+Z)` in the workpiece frame, `R` the turn about `k`. Everything
//! below follows from these two lines:
//!
//! * **Speed.** `p′(s) = R(−θ)·(Δx − φ·k × q(s))`, `q = x − c`, `φ = Δθ` in radians, so the
//!   tip's speed is `|A + s·B|` with `A = Δx − φ·k × q₀` and `B = −φ·k × Δx`: the norm of an
//!   affine vector, convex in `s`, largest at an end of the move. The vector is also the tip's
//!   velocity in the machine frame, where the tool axis is +Z.
//! * **Deviation from a chord.** `p″(s) = R(−θ)·(−2φ·k × Δx + φ²·k × (k × q))`, so
//!   `|p″| ≤ 2|φ|·|Δx⊥| + φ²·ρ` with `ρ` the distance of `x` from the joint's line (convex in
//!   `s`, so largest at an end) and `Δx⊥` the part of `Δx` across `k`. A piece of the move a
//!   fraction `h` long lies within `h²/8 · max|p″|` of its chord (the interpolation error of a
//!   C² curve, applied to the component along the error).
//! * **Turning the tool.** At the piece's middle the tool stands at `R(−θₘ)`; at any `s` of the
//!   piece it is turned from there by at most half the piece's turn, `|θ(s) − θₘ| ≤ |Δθₚ|/2`, so
//!   a point of the tool `|v|` from the tip moves by at most `|Δθₚ|/2 · |v|` (radians). Only
//!   points within the material cylinder matter (the stock, the part and the workpiece-frame
//!   fixtures lie within `safe_r` of the axis, `rotary::clearance_cylinder`). The tool axis is
//!   perpendicular to `k`, so a point `ℓ` along the tool axis from a tip at tangent height `t`
//!   lies at least `|t + ℓ|` from the axis line: within the cylinder `ℓ ≤ safe_r − t`. With
//!   the widest radius `R` of the tool up to there, `|v| ≤ V = √((safe_r − t_min)₊² + R²)`;
//!   the tangent height is linear in the linear joints and invariant under the turn, so
//!   `t_min` is at an end.
//!
//! So a piece swept as a straight move from the true tip at its start to the true tip at its
//! end, at the tool axis of its middle, holds every point of the true tool within the
//! material cylinder within `ε = δ + |Δθₚ|/2 · V` of a point of the swept tool, where `δ` is
//! the chord bound above. [`JointLine::sweep_count`] splits a move evenly into the fewest
//! pieces whose `ε` stays within the oracle's sweep tolerance, and the checks grow the cutter
//! by `ε` as they do for an arc's chords. This is the oracle's own derivation; it does not use
//! `pathcraft-kin`'s joint-move bound (M7.4), so the post's subdivision and the oracle's
//! reading do not share a mistake (D33).
//!
//! Source: the kinematics are the oracle's own ([`crate::fk`]: Lynch and Park, "Modern
//! Robotics" (2017), §3.2.3.3 and §4.1). The derivative of a rotation about a fixed axis,
//! `d/dθ R·v = k × R·v`, ibid. §3.2.3.1. The interpolation error of a straight chord,
//! `|f(s) − L(s)| ≤ h²/8 · max|f″|`: R. L. Burden and J. D. Faires, "Numerical Analysis",
//! 9th ed. (2011), §3.1, Theorem 3.3 for n = 1. The length integral by Gauss–Legendre
//! quadrature: ibid. §4.7.

use crate::fk;
use crate::fk::FkError;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec3;
use pathcraft_kin::Chain;
use pathcraft_kin::JointKind;

/// Degrees to radians.
const RAD: f64 = std::f64::consts::PI / 180.0;

/// A joint-linear move of a chain whose part side is one rotary joint and whose tool side is
/// linear joints alone (the chain of a clearance cylinder, architecture §12.1).
#[derive(Debug, Clone)]
pub(crate) struct JointLine {
    from: Vec<f64>,
    to: Vec<f64>,
    /// The rotary joint's direction (unit) and a point of its line.
    k: Vec3,
    c: Vec3,
    /// The tool side's tip at the move's start and its change over the move.
    x0: Vec3,
    dx: Vec3,
    /// The rotary joint's change (radians) and its index in the chain.
    phi: f64,
    rot: usize,
}

impl JointLine {
    /// The move from `from` to `to` (joint values in chain order). `Err` names why the chain
    /// is not one this reading holds for: the part side one rotary joint, every other joint
    /// linear on the tool side.
    pub fn new(chain: &Chain, from: &[f64], to: &[f64]) -> Result<JointLine, String> {
        let n = chain.joints().len();
        if from.len() != n || to.len() != n {
            return Err(FkError::WrongValueCount {
                expected: n,
                got: from.len().min(to.len()),
            }
            .to_string());
        }
        if from.iter().chain(to).any(|v| !v.is_finite()) {
            return Err(FkError::NonFinite.to_string());
        }
        let shape = "a feed move that turns a rotary joint is judged on a machine whose part \
                     side is one rotary joint and whose tool side has linear joints only";
        let [rot] = chain.part_side() else {
            return Err(shape.to_owned());
        };
        let rot = *rot;
        let joint = chain.joints().get(rot).ok_or_else(|| shape.to_owned())?;
        let JointKind::Rotary { pivot, .. } = joint.kind else {
            return Err(shape.to_owned());
        };
        let linear_tool = chain.tool_side().iter().all(|&i| {
            chain
                .joints()
                .get(i)
                .is_some_and(|j| matches!(j.kind, JointKind::Linear { .. }))
        });
        if !linear_tool || chain.tool_side().len() + 1 != n {
            return Err(shape.to_owned());
        }
        // The tool side's tip: the pose with the rotary joint at 0, where the part side is the
        // identity.
        let at_zero = |v: &[f64]| -> Result<Vec3, String> {
            let mut w = v.to_vec();
            if let Some(a) = w.get_mut(rot) {
                *a = 0.0;
            }
            fk::pose(chain, &w).map(|p| p.p).map_err(|e| e.to_string())
        };
        let x0 = at_zero(from)?;
        let x1 = at_zero(to)?;
        let (a0, a1) = match (from.get(rot), to.get(rot)) {
            (Some(&a), Some(&b)) => (a, b),
            _ => return Err(shape.to_owned()),
        };
        Ok(JointLine {
            from: from.to_vec(),
            to: to.to_vec(),
            k: joint.dir.get(),
            c: pivot,
            x0,
            dx: x1 - x0,
            phi: (a1 - a0) * RAD,
            rot,
        })
    }

    /// The joint values at `s`.
    pub fn values(&self, s: f64) -> Vec<f64> {
        self.from
            .iter()
            .zip(&self.to)
            .map(|(a, b)| a + (b - a) * s)
            .collect()
    }

    /// The tool's pose at `s` (the oracle's forward kinematics).
    pub fn pose(&self, chain: &Chain, s: f64) -> Result<Pose, FkError> {
        fk::pose(chain, &self.values(s))
    }

    /// The change of joint `i` over the move (mm, or degrees for the rotary joint); 0 for an
    /// index past the chain.
    pub fn change(&self, i: usize) -> f64 {
        match (self.from.get(i), self.to.get(i)) {
            (Some(a), Some(b)) => b - a,
            _ => 0.0,
        }
    }

    /// The rotary joint's index in the chain.
    pub fn rotary(&self) -> usize {
        self.rot
    }

    /// The part of `v` across the joint's direction.
    fn across(&self, v: Vec3) -> Vec3 {
        v - self.k * v.dot(self.k)
    }

    /// `max |p″|` over the move (mm per unit `s`²): `2|φ|·|Δx⊥| + φ²·ρ_max`.
    fn curvature(&self) -> f64 {
        let rho = |x: Vec3| self.across(x - self.c).length();
        let rho_max = rho(self.x0).max(rho(self.x0 + self.dx));
        2.0 * self.phi.abs() * self.across(self.dx).length() + self.phi * self.phi * rho_max
    }

    /// The bound `ε` of each of `n` equal pieces (mm), for a tool whose points within the
    /// material cylinder lie at most `v` from its tip (module docs).
    pub fn sweep_bound(&self, n: usize, v: f64) -> f64 {
        let h = 1.0 / n.max(1) as f64;
        h * h * self.curvature() / 8.0 + 0.5 * h * self.phi.abs() * v
    }

    /// The fewest equal pieces whose [`JointLine::sweep_bound`] is at most `eps`, at most
    /// `cap`; `None` past the cap or for a bound that is not finite and above 0.
    pub fn sweep_count(&self, eps: f64, v: f64, cap: usize) -> Option<usize> {
        if !(eps.is_finite() && eps > 0.0 && v.is_finite() && v >= 0.0) {
            return None;
        }
        let a = self.curvature() / 8.0;
        let b = 0.5 * self.phi.abs() * v;
        self.count(a, b, eps, |n| self.sweep_bound(n, v), cap)
    }

    /// The fewest equal pieces whose tip chords lie within `eps` of the tip's path and whose
    /// tool axes, interpolated along the chord, within `eps` of the turning axis (radians
    /// times 1 mm, as [`fk::subdivide`] counts it): the reported pose path. `None` past `cap`.
    pub fn path_count(&self, eps: f64, cap: usize) -> Option<usize> {
        if !(eps.is_finite() && eps > 0.0) {
            return None;
        }
        // The axis `R(−θ)·Z` has `|a″| ≤ φ²`.
        let a = self.curvature().max(self.phi * self.phi) / 8.0;
        self.count(a, 0.0, eps, |n| self.path_bound(n), cap)
    }

    /// The deviation bound of [`JointLine::path_count`]'s `n` pieces (mm).
    pub fn path_bound(&self, n: usize) -> f64 {
        let h = 1.0 / n.max(1) as f64;
        h * h * self.curvature().max(self.phi * self.phi) / 8.0
    }

    /// The least `n` with `a/n² + b/n ≤ eps`, checked with `bound` against rounding.
    fn count(
        &self,
        a: f64,
        b: f64,
        eps: f64,
        bound: impl Fn(usize) -> f64,
        cap: usize,
    ) -> Option<usize> {
        // 1/n = 2ε / (b + √(b² + 4aε)), the root of a·y² + b·y − ε in its stable form.
        let y = 2.0 * eps / (b + (b * b + 4.0 * a * eps).sqrt());
        let guess = if y > 0.0 && y.is_finite() {
            (1.0 / y).ceil()
        } else {
            1.0
        };
        if !(guess.is_finite() && guess <= cap as f64) {
            return None;
        }
        let mut n = (guess as usize).max(1);
        while bound(n) > eps {
            n = n.checked_add(1)?;
            if n > cap {
                return None;
            }
        }
        Some(n)
    }

    /// `A` and `B` of the tip's velocity `A + s·B` per unit `s` (mm), in the machine frame,
    /// where the tool axis is +Z (module docs).
    pub fn velocity(&self) -> (Vec3, Vec3) {
        let q0 = self.x0 - self.c;
        let a = self.dx - self.k.cross(q0) * self.phi;
        let b = -(self.k.cross(self.dx) * self.phi);
        (a, b)
    }

    /// The tip's velocity per unit `s` at `s` in the machine frame (mm).
    #[cfg(test)]
    pub fn velocity_at(&self, s: f64) -> Vec3 {
        let (a, b) = self.velocity();
        a + b * s
    }

    /// The largest of `angle` over the tip's machine-frame velocity `A + s·B` on `[s0, s1]`,
    /// for the descent angle from the plane across +Z (the tool axis in the machine frame):
    /// it is monotone in `down / across`, `down = −v_z` affine in `s` and `across² = Q(s)`
    /// quadratic, and the derivative of `down/√Q` has the numerator `down′·Q − down·Q′/2`,
    /// whose terms in `s²` cancel, so it is affine and the ratio has at most one critical
    /// point: the ends and that point hold the largest value.
    pub fn steepest(&self, s0: f64, s1: f64, angle: &dyn Fn(Vec3) -> f64) -> f64 {
        let (a, b) = self.velocity();
        let (az, bz) = (a.z, b.z);
        let (ax, bx) = (Vec3::new(a.x, a.y, 0.0), Vec3::new(b.x, b.y, 0.0));
        let (q0, q1, q2) = (ax.dot(ax), 2.0 * ax.dot(bx), bx.dot(bx));
        // down = −(az + bz·s): down′·Q − down·Q′/2 = (az·q1/2 − bz·q0) + s·(az·q2 − bz·q1/2).
        let c0 = az * q1 / 2.0 - bz * q0;
        let c1 = az * q2 - bz * q1 / 2.0;
        let mut best = angle(a + b * s0).max(angle(a + b * s1));
        if c1 != 0.0 {
            let s = -c0 / c1;
            if s > s0 && s < s1 {
                best = best.max(angle(a + b * s));
            }
        }
        best
    }

    /// The least and the largest tip speed over the move, per unit `s` (mm): the norm of an
    /// affine vector is convex, so the largest is at an end and the least at the point
    /// nearest the origin.
    pub fn speed_range(&self) -> (f64, f64) {
        let (a, b) = self.velocity();
        let bb = b.dot(b);
        let s = if bb > 0.0 {
            (-a.dot(b) / bb).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let max = a.length().max((a + b).length());
        ((a + b * s).length().min(max), max)
    }

    /// The tip's path length (mm): `∫₀¹ |A + s·B| ds`, by Gauss–Legendre quadrature on each
    /// side of the slowest point, where the integrand is smooth.
    pub fn length(&self) -> f64 {
        let (a, b) = self.velocity();
        let bb = b.dot(b);
        let split = if bb > 0.0 {
            (-a.dot(b) / bb).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let f = |s: f64| (a + b * s).length();
        integrate(&f, 0.0, split) + integrate(&f, split, 1.0)
    }
}

/// `∫ f` over `[lo, hi]` by five-point Gauss–Legendre on 32 equal parts.
fn integrate(f: &dyn Fn(f64) -> f64, lo: f64, hi: f64) -> f64 {
    const PARTS: usize = 32;
    // Nodes and weights on [−1, 1] (Burden and Faires, §4.7, Table 4.12).
    const GL: [(f64, f64); 5] = [
        (0.0, 0.568_888_888_888_888_9),
        (-0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (-0.906_179_845_938_664, 0.236_926_885_056_189_1),
        (0.906_179_845_938_664, 0.236_926_885_056_189_1),
    ];
    if hi <= lo {
        return 0.0;
    }
    let w = (hi - lo) / PARTS as f64;
    let mut sum = 0.0;
    for i in 0..PARTS {
        let mid = lo + (i as f64 + 0.5) * w;
        for (x, wt) in GL {
            sum += wt * f(mid + 0.5 * w * x);
        }
    }
    0.5 * w * sum
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use pathcraft_geom::UnitVec3;
    use pathcraft_kin::Joint;
    use pathcraft_kin::Range;

    /// A fourth axis with A along `dir` through `pivot`.
    fn chain(dir: Vec3, pivot: Vec3) -> Chain {
        let lin = |name: &str, d: Vec3| Joint {
            name: name.into(),
            dir: UnitVec3::new(d).expect("test data"),
            kind: JointKind::Linear { limits: None },
            max_feed: 5000.0,
            max_accel: 500.0,
        };
        let a = Joint {
            name: "A".into(),
            dir: UnitVec3::new(dir).expect("test data"),
            kind: JointKind::Rotary {
                pivot,
                range: Range::Continuous,
            },
            max_feed: 3600.0,
            max_accel: 500.0,
        };
        Chain::new(
            vec![
                lin("X", Vec3::new(1.0, 0.0, 0.0)),
                lin("Y", Vec3::new(0.0, 1.0, 0.0)),
                lin("Z", Vec3::new(0.0, 0.0, 1.0)),
                a,
            ],
            &["A"],
            &["X", "Y", "Z"],
        )
        .expect("test data")
    }

    /// A deterministic sequence in [0, 1).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// The point of the tool `l` along its axis and `w` across it (in the direction `e`
    /// normal to the axis), at pose `p`.
    fn point(p: &Pose, l: f64, w: f64, e: Vec3) -> Vec3 {
        p.p + p.axis.get() * l + e * w
    }

    /// Every point of the true tool that can lie within the material cylinder, sampled densely
    /// on every piece, lies within the piece's bound of the same point of the swept piece (the
    /// true tips' chord at the axis of the piece's middle). The tool is the verifier's: a
    /// Ø6 cutter under `safe_r` 20 mm, so `V = √((20 − t_min)² + 3²)` with the tip's tangent
    /// height `t` (its machine Z, the joint's line through the origin). The tool frame turns
    /// with the part, so its offsets are carried by the turn: along the joint's direction it
    /// keeps them, across the axis and that direction it turns them.
    #[test]
    fn every_tool_point_lies_within_the_bound_of_its_piece() {
        let (safe_r, radius) = (20.0, 3.0);
        let mut g = Lcg(7);
        for case in 0..20 {
            let dir = if case % 2 == 0 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            let c = chain(dir, Vec3::new(0.0, 0.0, 0.0));
            let r = |g: &mut Lcg, s: f64| (g.next() - 0.5) * 2.0 * s;
            let from = [
                r(&mut g, 20.0),
                r(&mut g, 20.0),
                10.0 + r(&mut g, 5.0),
                r(&mut g, 400.0),
            ];
            let to = [
                from[0] + r(&mut g, 10.0),
                from[1] + r(&mut g, 10.0),
                from[2] + r(&mut g, 4.0),
                from[3] + r(&mut g, 120.0),
            ];
            let jl = JointLine::new(&c, &from, &to).expect("test data");
            let reach = (safe_r - from[2].min(to[2])).max(0.0);
            let v = (reach * reach + radius * radius).sqrt();
            let eps = 0.05;
            let n = jl.sweep_count(eps, v, 1 << 20).expect("test data");
            let bound = jl.sweep_bound(n, v);
            assert!(bound <= eps);
            if n > 1 {
                assert!(jl.sweep_bound(n - 1, v) > eps, "not the fewest pieces");
            }
            let mut worst = 0.0f64;
            for i in 0..n {
                let (s0, s1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
                let a = jl.pose(&c, s0).expect("test data");
                let b = jl.pose(&c, s1).expect("test data");
                let m = jl.pose(&c, 0.5 * (s0 + s1)).expect("test data");
                for k in 0..=8 {
                    let t = k as f64 / 8.0;
                    let q = jl.pose(&c, s0 + (s1 - s0) * t).expect("test data");
                    let chord = a.p + (b.p - a.p) * t;
                    let across = |p: &Pose| p.axis.get().cross(dir);
                    for (l, wk, wn) in [
                        (0.0, 0.0, 0.0),
                        (reach, 0.0, 0.0),
                        (reach, 0.0, radius),
                        (reach, 0.0, -radius),
                        (reach, radius, 0.0),
                        (0.0, 0.0, radius),
                        (0.5 * reach, 0.0, -radius),
                    ] {
                        let truth = point(&q, l, wk, dir) + across(&q) * wn;
                        let approx = point(&Pose::new(chord, m.axis), l, wk, dir) + across(&m) * wn;
                        let off = (truth - approx).length();
                        worst = worst.max(off);
                        assert!(
                            off <= bound + 1e-9,
                            "case {case} piece {i}: {off} > {bound}"
                        );
                    }
                }
            }
            // The bound is not loose by more than its rotation term's factor.
            assert!(worst > 0.25 * bound, "case {case}: {worst} of {bound}");
        }
    }

    /// The steepest descent from the plane across +Z of the velocity on a stretch of the
    /// move, against dense sampling.
    #[test]
    fn the_steepest_descent_is_found_inside_a_piece() {
        let c = chain(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
        let angle = |v: Vec3| {
            let down = -v.z;
            let across = (v.x * v.x + v.y * v.y).sqrt();
            pathcraft_geom::m::atan2(down, across)
        };
        let mut g = Lcg(11);
        for _ in 0..200 {
            let r = |g: &mut Lcg, s: f64| (g.next() - 0.5) * 2.0 * s;
            let from = [
                r(&mut g, 5.0),
                r(&mut g, 5.0),
                r(&mut g, 10.0),
                r(&mut g, 90.0),
            ];
            let to = [
                from[0] + r(&mut g, 3.0),
                from[1] + r(&mut g, 3.0),
                from[2] + r(&mut g, 3.0),
                from[3] + r(&mut g, 180.0),
            ];
            let jl = JointLine::new(&c, &from, &to).expect("test data");
            let (s0, s1) = (0.2, 0.9);
            let got = jl.steepest(s0, s1, &angle);
            let dense = (0..=20_000)
                .map(|k| angle(jl.velocity_at(s0 + (s1 - s0) * k as f64 / 20_000.0)))
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(got >= dense - 1e-12, "{got} < {dense}");
            assert!(got <= dense + 1e-6, "{got} > {dense}");
        }
    }

    /// The speed `|A + s·B|` is the derivative of the tip's path, and the length its integral.
    #[test]
    fn speed_and_length_match_the_forward_kinematics() {
        let c = chain(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 2.0, -1.0));
        let jl = JointLine::new(&c, &[5.0, 3.0, 12.0, -30.0], &[11.0, 1.0, 9.0, 250.0])
            .expect("test data");
        let h = 1e-6;
        for k in 0..=10 {
            let s = (k as f64 / 10.0).clamp(h, 1.0 - h);
            let d =
                jl.pose(&c, s + h).expect("test data").p - jl.pose(&c, s - h).expect("test data").p;
            let fd = d.length() / (2.0 * h);
            let at = jl.velocity_at(s).length();
            assert!((fd - at).abs() < 1e-5 * at.max(1.0), "{fd} {at}");
        }
        let n = 100_000;
        let mut len = 0.0;
        for i in 0..n {
            let a = jl.pose(&c, i as f64 / n as f64).expect("test data").p;
            let b = jl.pose(&c, (i + 1) as f64 / n as f64).expect("test data").p;
            len += (b - a).length();
        }
        assert!(
            (jl.length() - len).abs() < 1e-7 * len,
            "{} {len}",
            jl.length()
        );
        // The tip passes through a standstill: a pure turn of a tip on the axis has length 0.
        let still =
            JointLine::new(&c, &[0.0, 2.0, -1.0, 0.0], &[0.0, 2.0, -1.0, 90.0]).expect("test data");
        assert!(still.length().abs() < 1e-12);
    }

    /// A chain whose rotary joint is on the tool side is not read this way.
    #[test]
    fn other_chains_are_refused() {
        let lin = |name: &str, d: Vec3| Joint {
            name: name.into(),
            dir: UnitVec3::new(d).expect("test data"),
            kind: JointKind::Linear { limits: None },
            max_feed: 5000.0,
            max_accel: 500.0,
        };
        let a = Joint {
            name: "A".into(),
            dir: UnitVec3::X,
            kind: JointKind::Rotary {
                pivot: Vec3::ZERO,
                range: Range::Continuous,
            },
            max_feed: 3600.0,
            max_accel: 500.0,
        };
        let c = Chain::new(
            vec![
                lin("X", Vec3::new(1.0, 0.0, 0.0)),
                lin("Y", Vec3::new(0.0, 1.0, 0.0)),
                lin("Z", Vec3::new(0.0, 0.0, 1.0)),
                a,
            ],
            &[],
            &["X", "Y", "Z", "A"],
        )
        .expect("test data");
        assert!(JointLine::new(&c, &[0.0; 4], &[1.0, 1.0, 1.0, 10.0]).is_err());
    }
}
