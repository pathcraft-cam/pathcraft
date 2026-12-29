//! Simultaneous moves on a machine's kinematic chain: whether the joint values a move's hints
//! and inverse kinematics give turn the tool the way the move does (architecture §4, §12.1).
//!
//! `ir::validate` checks a `Simultaneous` block's moves as geometry; this module adds what only
//! the machine's chain says. Every pose must be reachable (`kin::ik`, with the move's hints, the
//! linear travel left to the envelope), and every hint must name a rotary joint once with a
//! finite angle that reaches the pose. Between two poses the joint must turn the way the move
//! turns the tool axis, for a chain with one part-side rotary joint of direction `d`, which
//! turns the tool axis about `d` by minus its own turn (§12.1):
//!
//! * a line turns the axis the short way along its great circle, so the joint turns by less
//!   than half a turn, the same way: the joint's turn lies within half a turn of minus the
//!   signed angle about `d` from the start axis to the end axis (each seen across `d`);
//! * an arc turns the axis with the tip by its signed sweep `φ` about `normal`, whole turns
//!   included, so an arc whose axis turns has its line along `d` (no other turn is a turn of the
//!   joint), and the joint's turn lies within half a turn of `−φ·(normal·d)`; an arc whose axis
//!   lies along its normal turns no joint.
//!
//! Each pose's angle is exact up to whole turns (`ik` checks a hint against its pose), so the
//! half-turn window decides only the turn count and adds no tolerance. A point without a hint
//! takes the solution `ik` takes, the nearest to the previous angle, as the post does: an arc
//! over half a turn needs a hint at its end. A chain with no rotary joint or more than one
//! turns no axis here (`ik` refuses a pose that needs it).
//!
//! Source: the inverse kinematics of one part-side rotary joint as `pathcraft_kin::ik`
//! implements it, R. M. Murray, Z. Li, S. S. Sastry, "A Mathematical Introduction to Robotic
//! Manipulation" (CRC Press, 1994), §3.2, Paden-Kahan Subproblem 1 (the signed angle between two
//! vectors seen across an axis is the atan2 of the projections' cross and dot products).

use crate::ARC_RADIUS_TOL;
use crate::AXIS_TOL;
use crate::AxisMode;
use crate::IrError;
use crate::Item;
use crate::JointHint;
use crate::Program;
use crate::Shape;
use crate::angle_between;
use crate::angle_to_line;
use crate::arc_axis_tol;
use crate::code;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_kin::Chain;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
use pathcraft_kin::KinError;

const TURN: f64 = 2.0 * m::PI;

/// How a move gets from one pose to the next: the IR's `Shape`, which the strategy output's
/// pose chain also maps to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Path {
    Line,
    Arc {
        center: Vec3,
        normal: UnitVec3,
        ccw: bool,
        turns: u32,
    },
}

impl From<Shape> for Path {
    fn from(s: Shape) -> Path {
        match s {
            Shape::Line => Path::Line,
            Shape::Arc {
                center,
                normal,
                ccw,
                turns,
            } => Path::Arc {
                center,
                normal,
                ccw,
                turns,
            },
        }
    }
}

/// A machine's kinematic chain, for following the joints along simultaneous moves.
#[derive(Debug, Clone)]
pub struct Turns {
    /// The chain without linear travel limits: the envelope is not this check's question.
    chain: Chain,
    /// The part-side rotary joint, its direction and its pivot, on a chain with exactly one
    /// rotary joint.
    rotary: Option<(usize, UnitVec3, Vec3)>,
}

impl Turns {
    pub fn new(chain: &Chain) -> Result<Turns, String> {
        let names = |side: &[usize]| -> Vec<String> {
            side.iter()
                .filter_map(|&i| chain.joints().get(i).map(|j| j.name.clone()))
                .collect()
        };
        let (part, tool) = (names(chain.part_side()), names(chain.tool_side()));
        let joints = chain
            .joints()
            .iter()
            .map(|j| {
                let mut j = j.clone();
                if let JointKind::Linear { limits } = &mut j.kind {
                    *limits = None;
                }
                j
            })
            .collect();
        let unlimited = Chain::new(
            joints,
            &part.iter().map(String::as_str).collect::<Vec<_>>(),
            &tool.iter().map(String::as_str).collect::<Vec<_>>(),
        )
        .map_err(|e| format!("the machine's kinematic chain: {e}"))?;
        let rotary = unlimited.single_part_rotary().and_then(|r| {
            match unlimited.joints().get(r).map(|j| (j.dir, j.kind)) {
                Some((dir, JointKind::Rotary { pivot, .. })) => Some((r, dir, pivot)),
                _ => None,
            }
        });
        Ok(Turns {
            chain: unlimited,
            rotary,
        })
    }

    /// The joint values at the first pose of a path, from every joint at 0.
    pub fn start(&self, pose: Pose, hint: &[JointHint]) -> Result<Joints, String> {
        let zero = Joints(vec![0.0; self.chain.joints().len()]);
        self.reach(pose, &zero, hint)
    }

    /// The joint values at `to` after a move along `path` from `from` at joint values `q`, or
    /// why the move's hints or its pose do not fit it (module note).
    pub fn step(
        &self,
        from: Pose,
        q: &Joints,
        to: Pose,
        hint: &[JointHint],
        path: Path,
    ) -> Result<Joints, String> {
        let next = self.reach(to, q, hint)?;
        let Some((r, d, pivot)) = self.rotary else {
            return Ok(next);
        };
        let (Some(&q0), Some(&q1)) = (q.0.get(r), next.0.get(r)) else {
            return Ok(next);
        };
        let name = self.chain.joints().get(r).map_or("?", |j| j.name.as_str());
        let turn = q1 - q0;
        let Some((expected, what)) = expected_turn(from, to, d, pivot, path)? else {
            return Ok(next);
        };
        if (turn - expected).abs() < m::PI {
            Ok(next)
        } else {
            Err(format!(
                "joint {name} turns {:.3}° from {:.3}° to {:.3}°, but {what} turns it by \
                 {:.3}°; a hint at the end names the turn",
                turn.to_degrees(),
                q0.to_degrees(),
                q1.to_degrees(),
                expected.to_degrees()
            ))
        }
    }

    pub(crate) fn reach(
        &self,
        pose: Pose,
        prev: &Joints,
        hint: &[JointHint],
    ) -> Result<Joints, String> {
        let hints = resolve(&self.chain, hint)?;
        pathcraft_kin::ik(&self.chain, pose, prev, &hints).map_err(|e| match e {
            KinError::BadHint { .. } => format!(
                "the hints {} do not reach the pose (tool axis {})",
                hint.iter()
                    .map(|h| format!("{} {}°", h.joint, h.deg))
                    .collect::<Vec<_>>()
                    .join(", "),
                pose.axis.get()
            ),
            e => format!(
                "the machine cannot reach the pose (tool axis {}): {e}",
                pose.axis.get()
            ),
        })
    }
}

/// The hints as (joint index, radians): each a rotary joint of `chain`, once, finite.
fn resolve(chain: &Chain, hint: &[JointHint]) -> Result<Vec<(usize, f64)>, String> {
    let mut out: Vec<(usize, f64)> = Vec::with_capacity(hint.len());
    for h in hint {
        let i = chain
            .index(&h.joint)
            .filter(|&i| chain.joints().get(i).is_some_and(|j| j.is_rotary()))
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
        if out.iter().any(|&(j, _)| j == i) {
            return Err(format!("two hints for joint {}", h.joint));
        }
        out.push((i, h.deg.to_radians()));
    }
    Ok(out)
}

/// The joint's turn (radians) the move asks for, with what asks it; `None` where the move
/// leaves the angle free (an axis along the joint's direction at either end of a line). The
/// joint turns about the line through `pivot` along `d`.
///
/// Directions are compared at the angle [`arc_axis_tol`] of a radius (D143): on an arc its
/// radius; on a line (an axis along the joint's direction at either end, two axes opposite)
/// the tip's distance ρ from the joint's axis line, the smaller of the ends' for the pair, so
/// the angle
/// is the one by which the joint's turn moves the tip by `ARC_RADIUS_TOL`, as on an arc. A tip
/// within `ARC_RADIUS_TOL` of that line is an error on a line whose tool axis changes, as an arc
/// of no radius is: the angle would not bound anything there.
///
/// A line that keeps its tool axis (its two axes equal as unit vectors, `AXIS_TOL`) asks for no
/// turn, so its tip may lie on the joint's axis at either end or at both (architecture §12.1,
/// "No singularity at the joint's axis"): the joint's angle comes from the tool axis alone, and
/// what is undefined on the axis is only the scale of the comparison. An end there takes no part
/// in it; with both ends there the two axes, equal, are compared as they are.
fn expected_turn(
    from: Pose,
    to: Pose,
    d: UnitVec3,
    pivot: Vec3,
    path: Path,
) -> Result<Option<(f64, &'static str)>, String> {
    let dv = d.get();
    match path {
        Path::Line => {
            let across = |v: Vec3| v - dv * v.dot(dv);
            // A line that keeps its tool axis asks for no turn, wherever its tip is.
            let still = to.axis.approx_eq(from.axis, AXIS_TOL);
            let mut free = false;
            let mut nearest = f64::INFINITY;
            for end in [from, to] {
                let rho = across(end.p - pivot).length();
                if rho.is_nan() || (rho <= ARC_RADIUS_TOL && !still) {
                    return Err(format!(
                        "the tip {} lies on the rotary joint's axis ({rho} mm from it), where the \
                         tool axis's direction about the joint is not defined; only a line that \
                         keeps its tool axis may end there",
                        end.p
                    ));
                }
                if rho <= ARC_RADIUS_TOL {
                    // No angle is scaled by this end's distance: its axis lies along the
                    // joint's direction only as two unit vectors are equal.
                    free |= angle_to_line(end.axis.get(), dv) <= AXIS_TOL;
                    continue;
                }
                free |= angle_to_line(end.axis.get(), dv) <= arc_axis_tol(rho);
                nearest = nearest.min(rho);
            }
            // Opposite axes define no great circle; the angle is the larger of the two ends'.
            let apart = angle_between(from.axis.get(), to.axis.get());
            let tol = arc_axis_tol(nearest);
            if apart >= m::PI - tol {
                return Err(format!(
                    "tool axis {} is opposite the start axis {} ({:e} rad short of it, at most \
                     {tol:e} rad with the tip {nearest} mm from the joint's axis): no great \
                     circle turns one into the other",
                    to.axis.get(),
                    from.axis.get(),
                    m::PI - apart
                ));
            }
            if free {
                return Ok(None);
            }
            let (a, b) = (across(from.axis.get()), across(to.axis.get()));
            let alpha = m::atan2(dv.dot(a.cross(b)), a.dot(b));
            Ok(Some((-alpha, "the line's great circle")))
        }
        Path::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            let n = normal.get();
            let flat = |v: Vec3| v - n * v.dot(n);
            // Directions are compared at the arc's angular tolerance (D143).
            let tol = arc_axis_tol(flat(from.p - center).length());
            if angle_to_line(from.axis.get(), n) <= tol {
                return Ok(Some((0.0, "the arc (its axis along the tool axis)")));
            }
            if angle_to_line(n, dv) > tol {
                return Err(format!(
                    "the arc turns the tool axis about {}, which is not the direction {} of the \
                     machine's rotary joint",
                    n, dv
                ));
            }
            let along = if n.dot(dv) > 0.0 { 1.0 } else { -1.0 };
            let (u0, u1) = (flat(from.p - center), flat(to.p - center));
            let s = m::atan2(n.dot(u0.cross(u1)), u0.dot(u1));
            let full = flat(to.p - from.p).length() <= ARC_RADIUS_TOL;
            let one = if full {
                TURN
            } else if ccw {
                s.rem_euclid(TURN)
            } else {
                (-s).rem_euclid(TURN)
            };
            let sweep = one + f64::from(turns) * TURN;
            let phi = if ccw { sweep } else { -sweep };
            Ok(Some((-phi * along, "the arc")))
        }
    }
}

/// [`crate::validate_with_joints`] on the machine's kinematic chain `chain`: also every move of
/// a `Simultaneous` block reaches its pose and turns the joints the way it turns the tool
/// (module note). `start` is the setup's start pose. Returns every problem found.
pub fn validate_on_chain(
    program: &Program,
    start: Pose,
    chain: &Chain,
) -> Result<(), Vec<IrError>> {
    let rotary: Vec<&str> = chain
        .joints()
        .iter()
        .filter(|j| j.is_rotary())
        .map(|j| j.name.as_str())
        .collect();
    let mut errs = crate::validate_with_joints(program, start, &rotary)
        .err()
        .unwrap_or_default();
    let fail = |block: usize, item: usize, message: String| IrError {
        code: code::INVALID_IR,
        block,
        item,
        op_id: program
            .blocks
            .get(block)
            .map(|b| b.source.op_id.clone())
            .unwrap_or_default(),
        message,
    };
    let turns = match Turns::new(chain) {
        Ok(t) => t,
        Err(e) => {
            errs.push(fail(0, 0, e));
            return Err(errs);
        }
    };
    let mut at = start;
    let mut q = match turns.start(start, &[]) {
        Ok(q) => q,
        Err(e) => {
            errs.push(fail(0, 0, format!("the start pose: {e}")));
            return Err(errs);
        }
    };
    for (b, block) in program.blocks.iter().enumerate() {
        let simultaneous = block.axis_mode == AxisMode::Simultaneous;
        for (i, item) in block.items.iter().enumerate() {
            let (to, hint, path) = match item {
                Item::Move(mv) => (mv.to, mv.hint.as_slice(), Path::from(mv.shape)),
                Item::Reorient { axis, hint, to } => {
                    (Pose::new(*to, *axis), hint.as_slice(), Path::Line)
                }
                _ => continue,
            };
            if !to.p.is_finite() {
                // validate_with_joints reports it.
                continue;
            }
            if simultaneous {
                match turns.step(at, &q, to, hint, path) {
                    Ok(next) => q = next,
                    Err(e) => {
                        // A hint validate_with_joints refused is reported once.
                        if !errs.iter().any(|e| (e.block, e.item) == (b, i)) {
                            errs.push(fail(b, i, e));
                        }
                        // The next move starts from the pose's own angle.
                        if let Ok(next) = turns.reach(to, &q, hint) {
                            q = next;
                        }
                    }
                }
            } else if let Ok(next) = turns.reach(to, &q, hint) {
                // Fixed and Indexed blocks are the post's to judge on the chain.
                q = next;
            }
            at = to;
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

#[cfg(test)]
mod tests;
