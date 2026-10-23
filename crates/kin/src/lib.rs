//! Kinematic chains, forward and inverse kinematics, rotary unwrapping (architecture §5.1).
//!
//! Source: the product-of-exponentials formulation of serial chains, K. M. Lynch and F. C. Park,
//! "Modern Robotics" (2017), §4.1: each joint is a screw defined in the zero configuration, and a
//! chain's transform is the product of the joints' motions from the base outwards.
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
    /// Reaching the pose needs a rotary joint to move; this build's `ik` cannot (roadmap M6).
    NeedsRotaryMotion,
    /// The linear joints cannot reach the pose (their directions are dependent).
    Singular,
    OutOfRange {
        joint: String,
        value: f64,
        min: f64,
        max: f64,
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
                "the pose needs rotary motion, which is not implemented yet (roadmap M6)"
            ),
            KinError::Singular => write!(
                f,
                "the linear joints cannot reach the pose (dependent directions)"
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
        }
    }
}

impl std::error::Error for KinError {}

/// Linear values within this of a limit are inside it.
const LIMIT_TOL: f64 = 1e-9;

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

/// Joint values that put the tool at `pose` (workpiece frame), for moves without rotary motion:
/// every rotary joint keeps its value from `prev`. `hints` (joint index, radians) must agree with
/// `prev`. A pose that needs a rotary joint to move returns `NeedsRotaryMotion`.
pub fn ik(
    chain: &Chain,
    pose: Pose,
    prev: &Joints,
    hints: &[(usize, f64)],
) -> Result<Joints, KinError> {
    chain.check(prev)?;
    if !pose.p.is_finite() {
        return Err(KinError::NonFinite);
    }
    for &(i, angle) in hints {
        match prev.0.get(i) {
            Some(&p) if (p - angle).abs() <= 1e-12 => {}
            _ => return Err(KinError::NeedsRotaryMotion),
        }
    }
    let linear: Vec<usize> = (0..chain.joints.len())
        .filter(|&i| chain.joints.get(i).is_some_and(|j| !j.is_rotary()))
        .collect();
    let with = |x: [f64; 3]| {
        let mut v = prev.0.clone();
        for (&i, xi) in linear.iter().zip(x) {
            if let Some(slot) = v.get_mut(i) {
                *slot = xi;
            }
        }
        v
    };
    // With the rotaries fixed, the tip is affine in the linear values: c + E x.
    let part = chain.side_motion(&chain.part_side, &prev.0);
    let tip = |x: [f64; 3]| {
        chain
            .side_motion(&chain.tool_side, &with(x))
            .point(Vec3::ZERO)
    };
    let tool_axis = chain
        .side_motion(&chain.tool_side, &prev.0)
        .vector(UnitVec3::Z.get());
    let want_axis = part.vector(pose.axis.get());
    if (tool_axis - want_axis).length() > 1e-9 {
        return Err(KinError::NeedsRotaryMotion);
    }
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

/// `next` with every continuous rotary joint moved by whole turns to the angle nearest to `prev`.
/// Other joints are unchanged.
pub fn unwrap(chain: &Chain, prev: &Joints, next: &Joints) -> Joints {
    let turn = 2.0 * m::PI;
    Joints(
        next.0
            .iter()
            .enumerate()
            .map(
                |(i, &n)| match (chain.joints.get(i).map(|j| j.kind), prev.0.get(i)) {
                    (
                        Some(JointKind::Rotary {
                            range: Range::Continuous,
                            ..
                        }),
                        Some(&p),
                    ) => n + turn * ((p - n) / turn).round(),
                    _ => n,
                },
            )
            .collect(),
    )
}

#[cfg(test)]
mod tests;
