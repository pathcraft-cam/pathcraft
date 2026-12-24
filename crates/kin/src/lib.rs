//! Kinematic chains, forward and inverse kinematics, rotary unwrapping (architecture §5.1,
//! §12.1).
//!
//! Source: the product-of-exponentials formulation of serial chains, K. M. Lynch and F. C. Park,
//! "Modern Robotics" (2017), §4.1: each joint is a screw defined in the zero configuration, and a
//! chain's transform is the product of the joints' motions from the base outwards. The inverse
//! kinematics of one part-side rotary joint: R. M. Murray, Z. Li, S. S. Sastry, "A Mathematical
//! Introduction to Robotic Manipulation" (CRC Press, 1994), §2.2 (Rodrigues' formula, eq. 2.14;
//! the rotation about an axis through a point, eq. 2.40) and §3.2, Paden-Kahan Subproblem 1
//! (rotate one vector onto another about an axis: solvable only if both have the same component
//! along the axis; the angle is the atan2 of the projections' cross and dot products; every angle
//! when the vector lies on the axis).
//!
//! Conventions. Joint values are what a G-code program commands: linear values in mm relative to
//! the workpiece frame (WCS), rotary values in radians. By G-code convention linear values are
//! the tool's position relative to the workpiece whichever side moves, so only rotary joints sit
//! on the part side. With every joint at 0 the tool tip is at the WCS origin with axis +Z, and
//! the workpiece frame coincides with the WCS. `fk` returns the tool pose in the workpiece frame:
//! the tool side's motion, seen from the part after the part side's motion.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use pathcraft_geom::Iso3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::collections::BTreeSet;
use std::fmt;

mod joint_move;

pub use joint_move::RotaryMove;
pub use joint_move::deviation_bound;
pub use joint_move::joint_rates;
pub use joint_move::rate_ratio;
pub use joint_move::rotary_move;
pub use joint_move::split_count;

/// The allowed values of a rotary joint, radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Range {
    Continuous,
    Limited { min: f64, max: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JointKind {
    /// Travel limits in WCS terms (mm), when the WCS origin in machine coordinates is known.
    Linear { limits: Option<(f64, f64)> },
    /// Turns about the line through `pivot` (WCS, zero configuration) along the joint's `dir`.
    Rotary { pivot: Vec3, range: Range },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Joint {
    /// Axis letter, such as `X` or `A`.
    pub name: String,
    /// Positive direction; for rotaries, positive rotation by the right-hand rule.
    pub dir: UnitVec3,
    pub kind: JointKind,
    /// mm/min or deg/min.
    pub max_feed: f64,
    /// mm/s² or deg/s².
    pub max_accel: f64,
}

impl Joint {
    pub fn is_rotary(&self) -> bool {
        matches!(self.kind, JointKind::Rotary { .. })
    }

    fn motion(&self, value: f64) -> Iso3 {
        match self.kind {
            JointKind::Linear { .. } => Iso3::translation(self.dir.get() * value),
            JointKind::Rotary { pivot, .. } => Iso3::rotation_about(self.dir, pivot, value),
        }
    }
}

/// A serial chain: joints plus, per side, their order from the machine base outwards.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    joints: Vec<Joint>,
    part_side: Vec<usize>,
    tool_side: Vec<usize>,
}

/// Joint values, one per joint in `Chain::joints` order (mm or radians).
#[derive(Debug, Clone, PartialEq)]
pub struct Joints(pub Vec<f64>);

#[derive(Debug, Clone, PartialEq)]
pub enum KinError {
    /// The chain itself is malformed.
    BadChain(String),
    WrongJointCount {
        expected: usize,
        got: usize,
    },
    NonFinite,
    /// Reaching the pose needs a rotary joint to move, or a move turns one, on a chain whose
    /// rotary motion `ik` does not solve (two rotary joints, or one on the tool side;
    /// architecture §12.1).
    NeedsRotaryMotion,
    /// The linear joints cannot reach the pose (their directions are dependent), or the pose's
    /// tool axis lies along the rotary axis and the previous angle is not allowed.
    Singular,
    /// No angle of the rotary joint turns the tool axis onto the pose's axis (architecture
    /// §12.1: the two differ in their component along the joint's direction).
    Unreachable,
    /// A hint names a joint that is not rotary, or an angle that does not reach the pose.
    BadHint {
        joint: String,
        hint: f64,
    },
    /// A rotary angle (a joint value or a hint) more than `MAX_TURNS` turns from zero.
    AngleTooLarge {
        joint: String,
        value: f64,
    },
    OutOfRange {
        joint: String,
        value: f64,
        min: f64,
        max: f64,
    },
    /// A caller's parameter (a tolerance, a duration, a count or a rate) is not finite or not
    /// positive.
    BadParameter {
        name: &'static str,
        value: f64,
    },
    /// Splitting a move within the tolerance needs more parts than the caller allows; `needed`
    /// is the count the bound asks for (infinite when it overflows), at least `max + 1`.
    TooManyParts {
        needed: f64,
        max: u32,
    },
}

impl fmt::Display for KinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KinError::BadChain(m) => write!(f, "kinematic chain: {m}"),
            KinError::WrongJointCount { expected, got } => {
                write!(f, "{got} joint values for a chain of {expected} joints")
            }
            KinError::NonFinite => write!(f, "a joint value or pose is NaN or infinite"),
            KinError::NeedsRotaryMotion => write!(
                f,
                "the pose needs rotary motion, which is solved only for one part-side rotary joint"
            ),
            KinError::Singular => write!(
                f,
                "the linear joints cannot reach the pose (dependent directions)"
            ),
            KinError::Unreachable => write!(
                f,
                "no angle of the rotary joint turns the tool axis onto the pose's axis"
            ),
            KinError::BadHint { joint, hint } => write!(
                f,
                "the hint {hint} rad for joint {joint} does not reach the pose (or {joint} is not \
                 rotary)"
            ),
            KinError::AngleTooLarge { joint, value } => write!(
                f,
                "joint {joint} at {value} rad is more than {MAX_TURNS} turns from zero"
            ),
            KinError::OutOfRange {
                joint,
                value,
                min,
                max,
            } => write!(
                f,
                "joint {joint} would move to {value}, outside {min} to {max}"
            ),
            KinError::BadParameter { name, value } => {
                write!(f, "{name} {value} must be finite and positive")
            }
            KinError::TooManyParts { max, .. } => write!(
                f,
                "the move needs more than {max} parts to stay within the tolerance"
            ),
        }
    }
}

impl std::error::Error for KinError {}

/// Linear values within this of a limit are inside it; also rotary values (radians).
const LIMIT_TOL: f64 = 1e-9;

/// Unit tool axes whose components along a rotary direction differ by at most this reach each
/// other by a turn about it (architecture §12.1); a projection shorter than this lies on the axis.
const AXIS_TOL: f64 = 1e-9;

/// A hint within this many radians of a solution names that solution.
const HINT_TOL: f64 = 1e-9;

/// The most whole turns a rotary angle may be from zero. Turn counts stay far inside the range
/// where an `f64` counts whole numbers exactly, and an angle this large keeps about 1e-9 rad of
/// precision.
pub const MAX_TURNS: f64 = 1e6;

const TURN: f64 = 2.0 * m::PI;

impl Chain {
    /// Builds and checks a chain: unique names, every joint on exactly one side, only rotary
    /// joints on the part side, exactly three linear joints with independent directions.
    pub fn new(
        joints: Vec<Joint>,
        part_side: &[&str],
        tool_side: &[&str],
    ) -> Result<Chain, KinError> {
        let bad = |m: String| Err(KinError::BadChain(m));
        let mut names = BTreeSet::new();
        for j in &joints {
            if !names.insert(j.name.as_str()) {
                return bad(format!("joint {} is defined twice", j.name));
            }
            let finite = match j.kind {
                JointKind::Linear { limits } => {
                    limits.is_none_or(|(a, b)| a.is_finite() && b.is_finite() && a < b)
                }
                JointKind::Rotary { pivot, range } => {
                    pivot.is_finite()
                        && match range {
                            Range::Continuous => true,
                            Range::Limited { min, max } => {
                                min.is_finite() && max.is_finite() && min < max
                            }
                        }
                }
            };
            if !finite {
                return bad(format!(
                    "joint {} has a non-finite pivot or an empty range",
                    j.name
                ));
            }
        }
        let index = |name: &str| joints.iter().position(|j| j.name == name);
        let mut seen = BTreeSet::new();
        let mut side = |list: &[&str]| -> Result<Vec<usize>, KinError> {
            list.iter()
                .map(|n| {
                    let i = index(n)
                        .ok_or_else(|| KinError::BadChain(format!("no joint named {n}")))?;
                    if !seen.insert(i) {
                        return Err(KinError::BadChain(format!("joint {n} is listed twice")));
                    }
                    Ok(i)
                })
                .collect()
        };
        let part_side = side(part_side)?;
        let tool_side = side(tool_side)?;
        if seen.len() != joints.len() {
            return bad("every joint must be on the part side or the tool side".to_owned());
        }
        if let Some(j) = part_side
            .iter()
            .filter_map(|&i| joints.get(i))
            .find(|j| !j.is_rotary())
        {
            return bad(format!(
                "linear joint {} belongs on the tool side (G-code convention)",
                j.name
            ));
        }
        let linear: Vec<Vec3> = joints
            .iter()
            .filter(|j| !j.is_rotary())
            .map(|j| j.dir.get())
            .collect();
        let [a, b, c] = linear.as_slice() else {
            return bad(format!(
                "{} linear joints; v1 chains have exactly three",
                linear.len()
            ));
        };
        if a.cross(*b).dot(*c).abs() < 1e-9 {
            return bad("the linear joints' directions are dependent".to_owned());
        }
        Ok(Chain {
            joints,
            part_side,
            tool_side,
        })
    }

    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    /// Indices into [`Chain::joints`] of the part-side joints, from the machine base outwards.
    pub fn part_side(&self) -> &[usize] {
        &self.part_side
    }

    /// Indices into [`Chain::joints`] of the tool-side joints, from the machine base outwards.
    pub fn tool_side(&self) -> &[usize] {
        &self.tool_side
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    pub fn has_rotary(&self) -> bool {
        self.joints.iter().any(Joint::is_rotary)
    }

    /// The index of the chain's only rotary joint when it is on the part side: the chains whose
    /// rotary motion `ik` solves (architecture §12.1). `None` for every other chain.
    pub fn single_part_rotary(&self) -> Option<usize> {
        let mut rotary =
            (0..self.joints.len()).filter(|&i| self.joints.get(i).is_some_and(Joint::is_rotary));
        let r = rotary.next()?;
        (rotary.next().is_none() && self.part_side.contains(&r)).then_some(r)
    }

    /// Rejects a rotary value more than `MAX_TURNS` turns from zero.
    fn check_angle(&self, i: usize, value: f64) -> Result<(), KinError> {
        if !value.is_finite() {
            return Err(KinError::NonFinite);
        }
        if value.abs() > MAX_TURNS * TURN {
            return Err(KinError::AngleTooLarge {
                joint: self.name(i),
                value,
            });
        }
        Ok(())
    }

    fn name(&self, i: usize) -> String {
        self.joints
            .get(i)
            .map_or_else(|| format!("#{i}"), |j| j.name.clone())
    }

    fn side_motion(&self, side: &[usize], v: &[f64]) -> Iso3 {
        // From the base outwards: the first joint's motion is applied last (outermost).
        side.iter().rev().fold(Iso3::IDENTITY, |acc, &i| {
            match (self.joints.get(i), v.get(i)) {
                (Some(j), Some(&x)) => j.motion(x).then_after(&acc),
                _ => acc,
            }
        })
    }

    fn check(&self, v: &Joints) -> Result<(), KinError> {
        if v.0.len() != self.joints.len() {
            return Err(KinError::WrongJointCount {
                expected: self.joints.len(),
                got: v.0.len(),
            });
        }
        if v.0.iter().any(|x| !x.is_finite()) {
            return Err(KinError::NonFinite);
        }
        Ok(())
    }
}

/// The tool pose in the workpiece frame for joint values `v`.
pub fn fk(chain: &Chain, v: &Joints) -> Result<Pose, KinError> {
    chain.check(v)?;
    let tool = chain.side_motion(&chain.tool_side, &v.0);
    let part = chain.side_motion(&chain.part_side, &v.0).inverse();
    let tip = part.point(tool.point(Vec3::ZERO));
    let axis =
        UnitVec3::new(part.vector(tool.vector(UnitVec3::Z.get()))).ok_or(KinError::NonFinite)?;
    Ok(Pose::new(tip, axis))
}

/// The part-side motion `P(q)` of joint values `v`: it maps the workpiece frame to the operation
/// frame of `v` (architecture §12.1), in which the tool axis is the tool side's (+Z for linear
/// joints along X, Y, Z) and positions are the linear joint values.
pub fn part_motion(chain: &Chain, v: &Joints) -> Result<Iso3, KinError> {
    chain.check(v)?;
    Ok(chain.side_motion(&chain.part_side, &v.0))
}

/// Joint values that put the tool at `pose` (workpiece frame). `hints` are (joint index, angle in
/// radians) pairs for rotary joints.
///
/// For a chain whose only rotary joint is on the part side, the angle is solved in closed form
/// (architecture §12.1, Subproblem 1 of the source): the pose's axis must have the tool axis's
/// component along the joint's direction (`Unreachable` otherwise); a hint that reaches the pose
/// is taken as given (`BadHint` otherwise), else the solution in the joint's range nearest to
/// `prev`, the smaller angle on a tie. An axis along the joint's direction leaves the angle free:
/// the hint, else the previous angle (`Singular` when that is outside the range). For every other
/// chain the rotary joints keep their values from `prev`, hints must equal them, and a pose that
/// needs rotary motion returns `NeedsRotaryMotion`.
pub fn ik(
    chain: &Chain,
    pose: Pose,
    prev: &Joints,
    hints: &[(usize, f64)],
) -> Result<Joints, KinError> {
    chain.check(prev)?;
    if !pose.p.is_finite() || !pose.axis.get().is_finite() {
        return Err(KinError::NonFinite);
    }
    for &(i, angle) in hints {
        if !chain.joints.get(i).is_some_and(Joint::is_rotary) {
            return Err(KinError::BadHint {
                joint: chain.name(i),
                hint: angle,
            });
        }
        chain.check_angle(i, angle)?;
    }
    let tool_axis = chain
        .side_motion(&chain.tool_side, &prev.0)
        .vector(UnitVec3::Z.get());
    let mut values = prev.0.clone();
    match chain.single_part_rotary() {
        Some(r) => {
            let prev_angle = prev.0.get(r).copied().unwrap_or(0.0);
            chain.check_angle(r, prev_angle)?;
            let hint = hints.iter().find(|h| h.0 == r).map(|h| h.1);
            let angle = rotary_angle(chain, r, pose.axis.get(), tool_axis, prev_angle, hint)?;
            if let Some(slot) = values.get_mut(r) {
                *slot = angle;
            }
        }
        None => {
            for &(i, angle) in hints {
                match prev.0.get(i) {
                    Some(&p) if (p - angle).abs() <= 1e-12 => {}
                    _ => return Err(KinError::NeedsRotaryMotion),
                }
            }
            let want_axis = chain
                .side_motion(&chain.part_side, &prev.0)
                .vector(pose.axis.get());
            if (tool_axis - want_axis).length() > 1e-9 {
                return Err(KinError::NeedsRotaryMotion);
            }
        }
    }
    linear_values(chain, pose, values)
}

/// The angle of part-side rotary joint `r` that turns the pose's axis `u` onto the tool axis `t`.
fn rotary_angle(
    chain: &Chain,
    r: usize,
    u: Vec3,
    t: Vec3,
    prev: f64,
    hint: Option<f64>,
) -> Result<f64, KinError> {
    let Some(joint) = chain.joints.get(r) else {
        return Err(KinError::BadChain(format!("no joint #{r}")));
    };
    let JointKind::Rotary { range, .. } = joint.kind else {
        return Err(KinError::BadChain(format!("{} is not rotary", joint.name)));
    };
    let out_of_range = |value: f64| match range {
        Range::Limited { min, max } => Err(KinError::OutOfRange {
            joint: joint.name.clone(),
            value,
            min,
            max,
        }),
        Range::Continuous => Ok(value),
    };
    let inside = |value: f64| match range {
        Range::Continuous => true,
        Range::Limited { min, max } => value >= min - LIMIT_TOL && value <= max + LIMIT_TOL,
    };
    let d = joint.dir.get();
    // Subproblem 1: P(q) u = t needs equal components along d.
    if (u.dot(d) - t.dot(d)).abs() > AXIS_TOL {
        return Err(KinError::Unreachable);
    }
    let up = u - d * u.dot(d);
    let tp = t - d * t.dot(d);
    if up.length() <= AXIS_TOL || tp.length() <= AXIS_TOL {
        // The axis lies along the joint: every angle turns it onto itself.
        return match hint {
            Some(h) if inside(h) => Ok(h),
            Some(h) => out_of_range(h),
            None if inside(prev) => Ok(prev),
            None => Err(KinError::Singular),
        };
    }
    let base = m::atan2(d.dot(up.cross(tp)), up.dot(tp));
    if let Some(h) = hint {
        // A hint names one solution: within HINT_TOL of base plus whole turns.
        let k = ((h - base) / TURN).round();
        if (h - (base + k * TURN)).abs() > HINT_TOL {
            return Err(KinError::BadHint {
                joint: joint.name.clone(),
                hint: h,
            });
        }
        return if inside(h) { Ok(h) } else { out_of_range(h) };
    }
    // The solutions are base + k turns; the nearest to prev is at floor or floor + 1.
    let below = ((prev - base) / TURN).floor();
    let (kmin, kmax) = match range {
        Range::Continuous => (f64::NEG_INFINITY, f64::INFINITY),
        Range::Limited { min, max } => (
            ((min - LIMIT_TOL - base) / TURN).ceil(),
            ((max + LIMIT_TOL - base) / TURN).floor(),
        ),
    };
    if kmin > kmax {
        return out_of_range(base + below * TURN);
    }
    Ok(nearest(
        prev,
        [below, below + 1.0].map(|k| base + k.clamp(kmin, kmax) * TURN),
    ))
}

/// Of two candidates, the nearer to `to`; the smaller on a tie.
fn nearest(to: f64, [a, b]: [f64; 2]) -> f64 {
    let (da, db) = ((a - to).abs(), (b - to).abs());
    if da < db || (da == db && a <= b) {
        a
    } else {
        b
    }
}

/// `values` with the linear joints solved for the pose's tip, the rotaries as given.
fn linear_values(chain: &Chain, pose: Pose, values: Vec<f64>) -> Result<Joints, KinError> {
    let linear: Vec<usize> = (0..chain.joints.len())
        .filter(|&i| chain.joints.get(i).is_some_and(|j| !j.is_rotary()))
        .collect();
    let with = |x: [f64; 3]| {
        let mut v = values.clone();
        for (&i, xi) in linear.iter().zip(x) {
            if let Some(slot) = v.get_mut(i) {
                *slot = xi;
            }
        }
        v
    };
    // With the rotaries fixed, the tip is affine in the linear values: c + E x.
    let part = chain.side_motion(&chain.part_side, &values);
    let tip = |x: [f64; 3]| {
        chain
            .side_motion(&chain.tool_side, &with(x))
            .point(Vec3::ZERO)
    };
    let c = tip([0.0; 3]);
    let e = [
        tip([1.0, 0.0, 0.0]) - c,
        tip([0.0, 1.0, 0.0]) - c,
        tip([0.0, 0.0, 1.0]) - c,
    ];
    let rhs = part.point(pose.p) - c;
    // Cramer's rule for E x = rhs.
    let det = e[0].cross(e[1]).dot(e[2]);
    if det.abs() < 1e-12 {
        return Err(KinError::Singular);
    }
    let x = [
        rhs.cross(e[1]).dot(e[2]) / det,
        e[0].cross(rhs).dot(e[2]) / det,
        e[0].cross(e[1]).dot(rhs) / det,
    ];
    let out = Joints(with(x));
    if out.0.iter().any(|v| !v.is_finite()) {
        return Err(KinError::NonFinite);
    }
    for &i in &linear {
        if let (Some(j), Some(&value)) = (chain.joints.get(i), out.0.get(i))
            && let JointKind::Linear {
                limits: Some((min, max)),
            } = j.kind
            && (value < min - LIMIT_TOL || value > max + LIMIT_TOL)
        {
            return Err(KinError::OutOfRange {
                joint: j.name.clone(),
                value,
                min,
                max,
            });
        }
    }
    Ok(out)
}

/// `next` with every continuous rotary joint moved by whole turns: to the angle nearest its
/// hint when `hints` (joint index, radians) has one, which it must then reach within 1e-9 rad
/// (`BadHint`), else to the angle nearest to `prev` (the smaller on a tie). A hint on a limited
/// rotary joint must equal its value in `next`; one on a linear joint is `BadHint`. Other joints
/// are unchanged. Angles more than `MAX_TURNS` turns from zero are `AngleTooLarge`, so the turn
/// count is a closed form, never a loop.
pub fn unwrap(
    chain: &Chain,
    prev: &Joints,
    next: &Joints,
    hints: &[(usize, f64)],
) -> Result<Joints, KinError> {
    chain.check(prev)?;
    chain.check(next)?;
    for &(i, h) in hints {
        if !chain.joints.get(i).is_some_and(Joint::is_rotary) {
            return Err(KinError::BadHint {
                joint: chain.name(i),
                hint: h,
            });
        }
        chain.check_angle(i, h)?;
    }
    let mut out = Vec::with_capacity(next.0.len());
    for (i, (&n, &p)) in next.0.iter().zip(&prev.0).enumerate() {
        let Some(joint) = chain.joints.get(i) else {
            return Err(KinError::BadChain(format!("no joint #{i}")));
        };
        let hint = hints.iter().find(|h| h.0 == i).map(|h| h.1);
        let value = match joint.kind {
            JointKind::Linear { .. } => n,
            JointKind::Rotary { range, .. } => {
                chain.check_angle(i, n)?;
                chain.check_angle(i, p)?;
                let to = hint.unwrap_or(p);
                let v = match range {
                    Range::Continuous => {
                        let below = ((to - n) / TURN).floor();
                        nearest(to, [n + below * TURN, n + (below + 1.0) * TURN])
                    }
                    Range::Limited { .. } => n,
                };
                if let Some(h) = hint
                    && (v - h).abs() > HINT_TOL
                {
                    return Err(KinError::BadHint {
                        joint: joint.name.clone(),
                        hint: h,
                    });
                }
                v
            }
        };
        out.push(value);
    }
    Ok(Joints(out))
}

#[cfg(test)]
mod tests;
