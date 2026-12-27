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
//! move, finite positions, bends and feed factors that fit, moves the IR can hold (an arc below a
//! whole turn, so its ends differ), every pose reachable, and hints that name a rotary joint
//! once, are finite, reach their pose and turn the joint the way each move turns the tool
//! (`pathcraft_ir::Turns`, the rule `ir::validate_on_chain` applies to the IR). A tool axis is a
//! `UnitVec3`, so a zero, NaN or non-unit axis cannot be built into a chain at all. Rotary
//! finishing returns pose chains (`crate::rotary_finish::plan`); wrapped operations stay
//! `unsupported_axis_mode` (`fixed_axis`) until M7.13 plans them, and linking takes pose chains
//! from M7.12 on.
//!
//! Source: the moves are the IR's (architecture §4, §12.1); a hint is checked by the inverse
//! kinematics of one part-side rotary joint, R. M. Murray, Z. Li, S. S. Sastry, "A Mathematical
//! Introduction to Robotic Manipulation" (CRC Press, 1994), §3.2, Paden-Kahan Subproblem 1, as
//! `pathcraft_kin::ik` implements it.

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::JointHint;
use pathcraft_ir::Path;
use pathcraft_ir::Turns;
use pathcraft_kin::Chain as KinChain;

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
        if let Some((k, p)) = self
            .points
            .iter()
            .enumerate()
            .find(|(_, p)| !p.pose.p.is_finite())
        {
            return Err(format!("point {k}: position {} is not finite", p.pose.p));
        }
        let turns = Turns::new(kin)?;
        let mut q = match self.points.first() {
            Some(p) => turns
                .start(p.pose, &p.hint)
                .map_err(|e| format!("point 0: {e}"))?,
            None => return Ok(()),
        };
        for (k, pair) in self.points.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            let bend = self.bend(k);
            let problem = match bend {
                // Opposite axes are the chain's question (`Turns::step` below).
                PoseBend::Straight => None,
                PoseBend::Arc { center, normal, .. } => {
                    let n = normal.get();
                    let chord = b.pose.p - a.pose.p;
                    if (chord - n * chord.dot(n)).length() <= pathcraft_ir::ARC_RADIUS_TOL {
                        Some(
                            "the arc's ends coincide; an arc of a chain turns less than a whole \
                             turn"
                                .to_owned(),
                        )
                    } else {
                        pathcraft_ir::turning_arc_problem(a.pose, b.pose, center, normal)
                    }
                }
            };
            if let Some(p) = problem {
                return Err(format!("move {k}: {p}"));
            }
            let path = match bend {
                PoseBend::Straight => Path::Line,
                PoseBend::Arc {
                    center,
                    normal,
                    ccw,
                } => Path::Arc {
                    center,
                    normal,
                    ccw,
                    turns: 0,
                },
            };
            q = turns
                .step(a.pose, &q, b.pose, &b.hint, path)
                .map_err(|e| format!("move {k}: {e}"))?;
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

#[cfg(test)]
mod tests;
