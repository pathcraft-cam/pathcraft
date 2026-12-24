//! Chains whose tool axis turns: the strategy output of simultaneous and wrapped work
//! (architecture §3 "Fixed-axis by design", §12.1), beside the fixed-axis [`crate::Chain`].
//!
//! A [`PoseChain`] gives every point as a `Pose` (tip and tool axis, workpiece frame) with the
//! joint hints the strategy intends there (the unwrapped angle, so a path that winds round the
//! part keeps its turn count). A straight move turns the axis along the great circle from one
//! point's axis to the next; an arc is a rigid turn about the line through its centre along its
//! normal, the tip keeping its distance from the line and the axis turning with it, as a
//! part-side rotary joint turns both (`pathcraft_ir::turning_arc_problem`). These are the IR's
//! motions in a `Simultaneous` block (architecture §4), so linking writes them as they are.
//!
//! [`PoseChain::check`] is the chain's validation on the machine's kinematic chain: at least one
//! move, finite positions, bends and feed factors that fit, moves the IR can hold, and hints that
//! name a rotary joint, are finite and reach their pose (`pathcraft_kin::ik`). A tool axis is a
//! `UnitVec3`, so a zero, NaN or non-unit axis cannot be built into a chain at all. No strategy
//! returns pose chains yet: wrapped and simultaneous operations are `unsupported_axis_mode`
//! (`fixed_axis`) until M7.13 and M7.14 plan them, and linking takes them from M7.12 on.
//!
//! Source: the moves are the IR's (architecture §4, §12.1); a hint is checked by the inverse
//! kinematics of one part-side rotary joint, R. M. Murray, Z. Li, S. S. Sastry, "A Mathematical
//! Introduction to Robotic Manipulation" (CRC Press, 1994), §3.2, Paden-Kahan Subproblem 1, as
//! `pathcraft_kin::ik` implements it.

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::JointHint;
use pathcraft_kin::Chain as KinChain;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
use pathcraft_kin::KinError;

/// One point of a [`PoseChain`]: the tool's pose and the joint angles the strategy intends
/// there (degrees, unwrapped; usually empty).
#[derive(Debug, Clone, PartialEq)]
pub struct PosePoint {
    pub pose: Pose,
    pub hint: Vec<JointHint>,
}

impl PosePoint {
    /// A point without hints.
    pub fn new(pose: Pose) -> PosePoint {
        PosePoint {
            pose,
            hint: Vec::new(),
        }
    }
}

/// The shape of one move of a [`PoseChain`]: straight (the axis turning along the great
/// circle), or an arc about the line through `center` along `normal` with the axis turning with
/// the tip (a helix when the ends differ along `normal`). An arc's sweep is below a full turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseBend {
    Straight,
    Arc {
        /// A point on the arc's axis; only its projection onto the arc's plane matters.
        center: Vec3,
        normal: UnitVec3,
        /// Counter-clockwise seen from the tip of `normal` (looking down it).
        ccw: bool,
    },
}

/// One continuous cut whose tool axis may turn: the tool enters at `points[0]` and feeds
/// through every point.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseChain {
    pub points: Vec<PosePoint>,
    /// The shape of each move: `bends[k]` runs from `points[k]` to `points[k + 1]`, so there are
    /// `points.len() - 1` of them; empty when every move is straight.
    pub bends: Vec<PoseBend>,
    /// The factor on the operation's cut feed of each move, as [`crate::Chain::feed_scale`]:
    /// one per move or empty (every move at the cut feed), each finite and positive.
    pub feed_scale: Vec<f64>,
    /// Consecutive chains with the same group belong together.
    pub group: usize,
}

/// Cutting chains whose tool axis turns: the counterpart of [`crate::Toolpath`].
#[derive(Debug, Clone, PartialEq)]
pub struct PoseToolpath {
    pub chains: Vec<PoseChain>,
    /// Whether linking may change the order of the groups; the chains of one group always stay
    /// together and in order.
    pub reorder: bool,
}

impl PoseChain {
    /// The shape of the move from `points[k]` to `points[k + 1]`.
    pub fn bend(&self, k: usize) -> PoseBend {
        self.bends.get(k).copied().unwrap_or(PoseBend::Straight)
    }

    /// Checks the chain on the machine's kinematic chain `kin` (module note). The error names
    /// the first point or move that breaks a rule.
    pub fn check(&self, kin: &KinChain) -> Result<(), String> {
        let n = self.points.len();
        if n < 2 {
            return Err(format!(
                "a chain needs at least two points (one move); this one has {n}"
            ));
        }
        if !(self.bends.is_empty() || self.bends.len() + 1 == n) {
            return Err(format!(
                "{} bends for {} moves",
                self.bends.len(),
                n.saturating_sub(1)
            ));
        }
        if !(self.feed_scale.is_empty() || self.feed_scale.len() + 1 == n) {
            return Err(format!(
                "{} feed factors for {} moves",
                self.feed_scale.len(),
                n.saturating_sub(1)
            ));
        }
        if let Some((k, s)) = self
            .feed_scale
            .iter()
            .enumerate()
            .find(|(_, s)| !(s.is_finite() && **s > 0.0))
        {
            return Err(format!("move {k}: feed factor {s} must be above 0"));
        }
        for (k, point) in self.points.iter().enumerate() {
            if !point.pose.p.is_finite() {
                return Err(format!(
                    "point {k}: position {} is not finite",
                    point.pose.p
                ));
            }
            check_hints(kin, point).map_err(|e| format!("point {k}: {e}"))?;
        }
        for (k, pair) in self.points.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            let problem = match self.bend(k) {
                PoseBend::Straight => pathcraft_ir::turning_line_problem(a.pose, b.pose),
                PoseBend::Arc { center, normal, .. } => {
                    pathcraft_ir::turning_arc_problem(a.pose, b.pose, center, normal)
                }
            };
            if let Some(p) = problem {
                return Err(format!("move {k}: {p}"));
            }
        }
        Ok(())
    }
}

impl PoseToolpath {
    /// Checks every chain ([`PoseChain::check`]); the error names the first bad chain.
    pub fn check(&self, kin: &KinChain) -> Result<(), String> {
        for (i, c) in self.chains.iter().enumerate() {
            c.check(kin).map_err(|e| format!("chain {i}: {e}"))?;
        }
        Ok(())
    }
}

/// The hints of one point: each names a rotary joint of `kin` once, with a finite angle that
/// turns the tool onto the point's axis.
fn check_hints(kin: &KinChain, point: &PosePoint) -> Result<(), String> {
    if point.hint.is_empty() {
        return Ok(());
    }
    let mut hints = Vec::with_capacity(point.hint.len());
    for h in &point.hint {
        let i = kin
            .index(&h.joint)
            .filter(|&i| kin.joints().get(i).is_some_and(|j| j.is_rotary()))
            .ok_or_else(|| {
                format!(
                    "hint for joint {:?}, which is not a rotary joint of the machine",
                    h.joint
                )
            })?;
        if !h.deg.is_finite() {
            return Err(format!(
                "hint {} for joint {} is not finite",
                h.deg, h.joint
            ));
        }
        if hints.iter().any(|&(j, _)| j == i) {
            return Err(format!("two hints for joint {}", h.joint));
        }
        hints.push((i, h.deg * m::PI / 180.0));
    }
    let zero = Joints(vec![0.0; kin.joints().len()]);
    match pathcraft_kin::ik(kin, point.pose, &zero, &hints) {
        Ok(_) => Ok(()),
        // Linear travel is the envelope's question, not the hint's.
        Err(KinError::OutOfRange { joint, .. })
            if kin
                .index(&joint)
                .and_then(|i| kin.joints().get(i))
                .is_some_and(|j| matches!(j.kind, JointKind::Linear { .. })) =>
        {
            Ok(())
        }
        Err(e) => Err(format!(
            "the hints {} do not reach the pose (tool axis {}): {e}",
            point
                .hint
                .iter()
                .map(|h| format!("{} {}°", h.joint, h.deg))
                .collect::<Vec<_>>()
                .join(", "),
            point.pose.axis.get()
        )),
    }
}

#[cfg(test)]
mod tests;
