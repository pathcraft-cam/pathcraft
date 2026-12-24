//! Joint-linear moves (architecture §12.1, "Joint-space subdivision"): how far the tip of a move
//! that the controller interpolates linearly in joint space leaves the straight line between its
//! end points, the number of equal joint-space parts that keeps it within a tolerance, and the
//! joint rates of a move.
//!
//! Source: the error of linear interpolation in its integral (Peano kernel) form. For a function
//! `g` on `[0, 1]` with values in R³, `e(t) = g(t) − (1 − t)·g(0) − t·g(1)` vanishes at both ends
//! and has `e'' = g''`, so `e(t) = −∫₀¹ G(t, s)·g''(s) ds` with the Green's function of `u'' = f`,
//! `u(0) = u(1) = 0`: `G(t, s) = s·(1 − t)` for `s ≤ t` and `t·(1 − s)` for `s ≥ t` (two
//! integrations by parts). `G ≥ 0` and `∫₀¹ G(t, s) ds = t·(1 − t)/2 ≤ 1/8`, hence
//! `|e(t)| ≤ max|g''| / 8` for vector values too; for scalars this is the Lagrange interpolation
//! error with one interval (R. L. Burden, J. D. Faires, "Numerical Analysis", Theorem 3.3, n = 1).
//! The derivative of a rotation about a unit axis `d`, `d/dθ R(θ)·v = d × R(θ)·v`: R. M. Murray,
//! Z. Li, S. S. Sastry, "A Mathematical Introduction to Robotic Manipulation" (1994), §2.2.
//!
//! The bound, derived here. A chain with one part-side rotary joint of direction `d` through the
//! pivot `c` moves its linear values `x(t) = x₀ + t·Δx` and its angle `a(t) = a₀ + t·Δa`. The
//! tip in the workpiece frame is `p(t) = c + R(−a(t))·y(t)` with `y = x − c`, so
//! `p' = R(−a)·(Δx − Δa·d × y)` and `p'' = R(−a)·(Δa²·d × (d × y) − 2·Δa·d × Δx)`. Here
//! `|d × (d × y)|` is the tip's distance `ρ(t)` from the joint's axis, and `|d × Δx|` is the
//! length `|Δx⊥|` of the linear travel across the axis. `ρ(t)` is the norm of an affine function
//! of `t`, hence convex, and largest at an end point. So the tip stays within
//! `(Δa²·ρ + 2·|Δa|·|Δx⊥|) / 8` of the chord `p(0) p(1)`, with `ρ` the larger end-point distance
//! from the axis: architecture §12.1's bound, with `|Δx|` sharpened to `|Δx⊥|`. A turn alone at
//! radius `ρ` leaves its chord by the sagitta `ρ·(1 − cos(Δa/2)) ≈ ρ·Δa²/8`, so the bound is
//! tight for small turns; `joint_move/tests.rs` measures it against densely sampled paths.
//!
//! Every other point of the tool is the tip plus an offset fixed in the machine frame (the tool
//! side holds the linear joints only), so the same derivation holds for it with its own distance
//! from the axis. The cut surface is bounded only when `ρ` covers every point of the tool that
//! cuts: the caller supplies that `reach` (it knows the cutter and its engagement), and `ρ` is
//! the larger of it and the tip's end-point distances.
//!
//! Split into `n` equal joint-space parts, each part turns `Δa/n`, travels `Δx/n` and stays within
//! the whole move's `ρ` (convexity again), so its bound is the move's divided by `n²`: the count
//! is `⌈√(bound / tol)⌉`, a closed form (architecture §10), checked against the caller's cap.

use crate::Chain;
use crate::JointKind;
use crate::Joints;
use crate::KinError;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;

/// What the deviation bound of a joint-linear move with rotary motion depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotaryMove {
    /// The index of the rotary joint in [`Chain::joints`].
    pub joint: usize,
    /// The joint's turn, radians (signed).
    pub turn: f64,
    /// `ρ`: the largest distance from the joint's axis along the move of the tip and of any
    /// point of the tool that cuts (the caller's `reach`), mm.
    pub radius: f64,
    /// The length of the linear joints' travel across the joint's axis, mm.
    pub cross_travel: f64,
}

impl RotaryMove {
    /// The most any point of the tool within `radius` of the axis leaves the straight line
    /// between its positions at the move's end points, mm:
    /// `(Δa²·ρ + 2·|Δa|·|Δx⊥|) / 8` (module docs).
    pub fn deviation_bound(&self) -> f64 {
        let a = self.turn.abs();
        (a * a * self.radius + 2.0 * a * self.cross_travel) / 8.0
    }

    /// The move cut into `parts` equal joint-space parts: what each part's bound depends on.
    fn part(&self, parts: f64) -> RotaryMove {
        RotaryMove {
            turn: self.turn / parts,
            cross_travel: self.cross_travel / parts,
            ..*self
        }
    }
}

/// The rotary motion of the joint-linear move from `from` to `to`: `None` when no rotary joint
/// changes its value. Rotary motion on a chain other than one part-side rotary joint is
/// `NeedsRotaryMotion` (architecture §12.1); an angle more than `MAX_TURNS` turns from zero is
/// `AngleTooLarge`. `reach` (mm) is the largest distance from the joint's axis of any point of
/// the tool that cuts, at either end of the move (the distance is convex along it; module docs);
/// it must be finite and not negative (`BadParameter`). `radius` is the larger of it and the
/// tip's distances.
pub fn rotary_move(
    chain: &Chain,
    from: &Joints,
    to: &Joints,
    reach: f64,
) -> Result<Option<RotaryMove>, KinError> {
    chain.check(from)?;
    chain.check(to)?;
    if !(reach.is_finite() && reach >= 0.0) {
        return Err(KinError::BadParameter {
            name: "reach",
            value: reach,
        });
    }
    let mut turning = None;
    for (i, joint) in chain.joints.iter().enumerate() {
        if !joint.is_rotary() {
            continue;
        }
        let (Some(&a0), Some(&a1)) = (from.0.get(i), to.0.get(i)) else {
            return Err(KinError::BadChain(format!("no joint #{i}")));
        };
        chain.check_angle(i, a0)?;
        chain.check_angle(i, a1)?;
        if a0 != a1 && turning.is_none() {
            turning = Some((i, a1 - a0));
        }
    }
    let Some((r, turn)) = turning else {
        return Ok(None);
    };
    if chain.single_part_rotary() != Some(r) {
        return Err(KinError::NeedsRotaryMotion);
    }
    let Some(joint) = chain.joints.get(r) else {
        return Err(KinError::BadChain(format!("no joint #{r}")));
    };
    let JointKind::Rotary { pivot, .. } = joint.kind else {
        return Err(KinError::BadChain(format!("{} is not rotary", joint.name)));
    };
    let d = joint.dir.get();
    let across = |v: Vec3| v - d * v.dot(d);
    // The tool side holds the linear joints only: the tip is affine in their values.
    let tip = |q: &Joints| chain.side_motion(&chain.tool_side, &q.0).point(Vec3::ZERO);
    let (x0, x1) = (tip(from), tip(to));
    let radius = across(x0 - pivot)
        .length()
        .max(across(x1 - pivot).length())
        .max(reach);
    let cross_travel = across(x1 - x0).length();
    if !(radius.is_finite() && cross_travel.is_finite()) {
        return Err(KinError::NonFinite);
    }
    Ok(Some(RotaryMove {
        joint: r,
        turn,
        radius,
        cross_travel,
    }))
}

/// The most the tip, or any point of the tool within `reach` of the axis ([`rotary_move`]), on
/// the joint-linear move from `from` to `to` leaves the straight line between its end points,
/// mm: 0 without rotary motion, else [`RotaryMove::deviation_bound`].
pub fn deviation_bound(
    chain: &Chain,
    from: &Joints,
    to: &Joints,
    reach: f64,
) -> Result<f64, KinError> {
    Ok(rotary_move(chain, from, to, reach)?.map_or(0.0, |mv| mv.deviation_bound()))
}

/// The fewest equal joint-space parts of the move from `from` to `to` whose deviation bounds
/// for `reach` ([`rotary_move`]) are each at most `tol` (mm, the caller's): `⌈√(bound / tol)⌉`,
/// at least 1. `tol` must be finite and positive and `max_parts` at least 1 (`BadParameter`); a move that needs more than
/// `max_parts` parts is `TooManyParts`. A count, never a loop or an allocation.
pub fn split_count(
    chain: &Chain,
    from: &Joints,
    to: &Joints,
    reach: f64,
    tol: f64,
    max_parts: u32,
) -> Result<u32, KinError> {
    if !(tol.is_finite() && tol > 0.0) {
        return Err(KinError::BadParameter {
            name: "tolerance",
            value: tol,
        });
    }
    if max_parts == 0 {
        return Err(KinError::BadParameter {
            name: "max_parts",
            value: 0.0,
        });
    }
    let Some(mv) = rotary_move(chain, from, to, reach)? else {
        return Ok(1);
    };
    let estimate = (mv.deviation_bound() / tol).sqrt().ceil();
    let max = f64::from(max_parts);
    if estimate.is_nan() || estimate > max + 1.0 {
        return Err(KinError::TooManyParts {
            needed: estimate,
            max: max_parts,
        });
    }
    // The estimate is within one of the fewest count when `sqrt` or the division rounds.
    let fits = |n: f64| n >= 1.0 && n <= max && mv.part(n).deviation_bound() <= tol;
    let n = [estimate - 1.0, estimate, estimate + 1.0]
        .into_iter()
        .map(|n| n.max(1.0))
        .find(|&n| fits(n))
        .ok_or(KinError::TooManyParts {
            needed: estimate,
            max: max_parts,
        })?;
    // `n` is a whole number in 1..=max_parts, so the conversion is exact.
    Ok(n as u32)
}

/// Each joint's rate on the joint-linear move from `from` to `to` taking `minutes`, in its
/// `max_feed` unit: mm/min for linear joints, deg/min for rotary ones. `minutes` must be finite
/// and positive (`BadParameter`). For a tip feed `f` along a path of length `L`, `minutes` is
/// `L / f`.
pub fn joint_rates(
    chain: &Chain,
    from: &Joints,
    to: &Joints,
    minutes: f64,
) -> Result<Vec<f64>, KinError> {
    chain.check(from)?;
    chain.check(to)?;
    if !(minutes.is_finite() && minutes > 0.0) {
        return Err(KinError::BadParameter {
            name: "minutes",
            value: minutes,
        });
    }
    let mut rates = Vec::with_capacity(chain.joints.len());
    for (i, ((joint, &a), &b)) in chain.joints.iter().zip(&from.0).zip(&to.0).enumerate() {
        let travel = if joint.is_rotary() {
            chain.check_angle(i, a)?;
            chain.check_angle(i, b)?;
            (b - a).abs() * 180.0 / m::PI
        } else {
            (b - a).abs()
        };
        let rate = travel / minutes;
        if !rate.is_finite() {
            return Err(KinError::NonFinite);
        }
        rates.push(rate);
    }
    Ok(rates)
}

/// The largest ratio of a joint's rate (from [`joint_rates`]) to its `max_feed`, and that
/// joint's index (the first on a tie); `None` for a chain without joints. Above 1 a joint is
/// asked to move faster than it can; a feed scaled by the ratio's inverse moves it at its limit.
/// A joint whose `max_feed` is not finite and positive is `BadChain`.
pub fn rate_ratio(chain: &Chain, rates: &[f64]) -> Result<Option<(usize, f64)>, KinError> {
    if rates.len() != chain.joints.len() {
        return Err(KinError::WrongJointCount {
            expected: chain.joints.len(),
            got: rates.len(),
        });
    }
    let mut worst: Option<(usize, f64)> = None;
    for (i, (joint, &rate)) in chain.joints.iter().zip(rates).enumerate() {
        if !(joint.max_feed.is_finite() && joint.max_feed > 0.0) {
            return Err(KinError::BadChain(format!(
                "joint {} has a max_feed of {}",
                joint.name, joint.max_feed
            )));
        }
        if !(rate.is_finite() && rate >= 0.0) {
            return Err(KinError::BadParameter {
                name: "rate",
                value: rate,
            });
        }
        let ratio = rate / joint.max_feed;
        if worst.is_none_or(|(_, w)| ratio > w) {
            worst = Some((i, ratio));
        }
    }
    Ok(worst)
}

#[cfg(test)]
mod tests;
