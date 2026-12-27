//! Linking for pose chains (M7.12; architecture §12.1): the chains of simultaneous and wrapped
//! work ([`pathcraft_strategy::PoseChain`]), whose tool axis turns, linked on a machine with one
//! part-side rotary joint into the moves of a `Simultaneous` block, in the workpiece frame.
//!
//! The clearance surface is the cylinder of radius `safe_r` about the rotary joint's line
//! (§12.1, "Cylindrical clearance"). Seen along a tool axis `u` across that line it is the
//! plane at the tangent height `t = c·u + safe_r` (`c` the joint's pivot): a tool whose tip is
//! at least that high along its axis lies wholly on or beyond the cylinder, at every angle of
//! the joint. Every rapid keeps to the strict rapid policy's rotary case (§3, D64): it moves
//! only along the tool axis, or with the tip at the tangent height.
//!
//! * **Entries along the tool axis.** A chain is entered from the point above its first one
//!   at the tangent height, straight down its tool axis at the plunge feed. A pose chain
//!   reports no material under its entry, so the descent is a plunge from the cylinder, never a
//!   rapid into it. Ramps and helices are a fixed-axis chain's (they run along the chain's
//!   first moves in the plane normal to one axis): on a pose chain they are `unsupported`, and a
//!   tool that cannot plunge is an error, as on a fixed axis.
//! * **Links on the clearance cylinder.** After a chain the tool retracts up its axis to the
//!   tangent height. Between two points at the tangent height the link turns the joint and moves
//!   the linear axis along the joint's line together, the tip keeping its distance from that
//!   line: in the IR an arc about the joint's line (a helix when the ends differ along it),
//!   which the post writes as one line with a linear and a rotary word (§12.1, "Wrapped
//!   2.5D"). The controller interpolates those two joints linearly with the others standing
//!   still, so the tip stays at the tangent height whatever the turn, and the joint turns the
//!   way the arc turns the tool (`ir::validate_on_chain`). A tip beside the line through the
//!   joint's axis along the tool axis (machine Y off the axis, for A about X) is then brought
//!   across at the tangent height with the axis standing still. The joint turns the least way
//!   to the next chain's first pose, or as that pose's hint says (whole turns included, and a
//!   limited joint's way round its range), and the link's end carries the angle as a hint, so
//!   the turn count never depends on a guess.
//! * **Feeds within the joints' rates** ([`limit_pose_feeds`]): a feed move whose joint rates
//!   (`kin::joint_rates`, the time being the IR path's length over its feed, as the post's
//!   inverse time `F = f / L` makes it) pass a joint's `max_feed`, whose linear axes together
//!   move faster than the machine's `max_cut`, or that plunges along the tool axis faster than
//!   `max_plunge`, runs at the most the limits allow, and the engine says so with
//!   `feed_limited`. A move that turns no joint is capped in its operation frame as a fixed-axis
//!   move is ([`crate::feed`]).
//!
//! Every move is checked on the machine's kinematic chain as it is built (`ir::Turns`, the rule
//! `ir::validate_on_chain` applies), so a link the chain would refuse is an error here, never
//! IR. The chains keep the strategy's order: no tour on the cylinder is planned (a permitted
//! reorder is left unused, which costs only travel).
//!
//! Source: the tangent plane of the clearance cylinder is `geom::ClearanceSurface`'s
//! (elementary geometry). The joint-space motion of one part-side rotary joint, a turn about
//! its line by minus the joint's angle (architecture §12.1): R. M. Murray, Z. Li, S. S. Sastry,
//! "A Mathematical Introduction to Robotic Manipulation" (CRC Press, 1994), §3.2. The signed
//! angle between two vectors seen across an axis is the atan2 of the projections' cross and dot
//! products (ibid., Paden-Kahan Subproblem 1). The joint rates are `kin::joint_rates` (M7.4).

use crate::feed::FeedLimits;
use crate::feed::Limited;
use pathcraft_geom::ClearanceSurface;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::ARC_RADIUS_TOL;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Path;
use pathcraft_ir::Shape;
use pathcraft_ir::Turns;
use pathcraft_job::Entry;
use pathcraft_job::Feeds;
use pathcraft_job::Linking;
use pathcraft_kin::Chain as KinChain;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
use pathcraft_strategy::Diagnostic;
use pathcraft_strategy::PoseBend;
use pathcraft_strategy::PoseChain;
use pathcraft_strategy::PosePoint;
use pathcraft_strategy::PoseToolpath;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::code;

const TURN: f64 = 2.0 * m::PI;

/// What linking pose chains needs besides the toolpath and the machine's kinematic chain.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseLinkParams {
    /// JSON pointer of the operation (for errors).
    pub op_pointer: String,
    /// JSON pointer of `safe_r` (`…/clearance/cylinder/safe_r`), for errors.
    pub clearance_pointer: String,
    /// The clearance cylinder's radius about the rotary joint's line (mm).
    pub safe_r: f64,
    pub feeds: Feeds,
    pub linking: Linking,
    /// The tool's steepest ramp into material, degrees (90: it can plunge).
    pub ramp_limit: f64,
}

/// The linked moves of a `Simultaneous` block and where they end: on the clearance cylinder,
/// with the rotary joint's angle as the hint (degrees, unwrapped), which the next operation
/// starts from.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseLinked {
    pub items: Vec<Item>,
    pub end: PosePoint,
    pub diagnostics: Vec<Diagnostic>,
}

/// The machine's one part-side rotary joint and its clearance cylinder.
struct Rotary {
    /// The joint's index in the chain.
    index: usize,
    name: String,
    /// Its direction and a point of its line.
    d: Vec3,
    dir: UnitVec3,
    c: Vec3,
    cylinder: ClearanceSurface,
}

impl Rotary {
    fn of(kin: &KinChain, p: &PoseLinkParams) -> Result<Rotary, StrategyError> {
        let unsupported = |why: String| {
            StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{}/tool_axis", p.op_pointer),
                why,
            )
        };
        let index = kin.single_part_rotary().ok_or_else(|| {
            unsupported(
                "pose chains are linked on a machine with one rotary joint, on the part side"
                    .to_owned(),
            )
        })?;
        let Some(joint) = kin.joints().get(index) else {
            return Err(unsupported(format!("the chain has no joint #{index}")));
        };
        let JointKind::Rotary { pivot, .. } = joint.kind else {
            return Err(unsupported(format!("joint {} is not rotary", joint.name)));
        };
        let cylinder = ClearanceSurface::cylinder(pivot, joint.dir, p.safe_r).map_err(|e| {
            StrategyError::new(
                code::INVALID_VALUE,
                p.clearance_pointer.clone(),
                e.to_string(),
            )
        })?;
        Ok(Rotary {
            index,
            name: joint.name.clone(),
            d: joint.dir.get(),
            dir: joint.dir,
            c: pivot,
            cylinder,
        })
    }

    /// The angle of the joint in `q`, radians.
    fn angle(&self, q: &Joints) -> f64 {
        q.0.get(self.index).copied().unwrap_or(0.0)
    }

    fn hint(&self, rad: f64) -> Vec<JointHint> {
        vec![JointHint {
            joint: self.name.clone(),
            deg: rad * 180.0 / m::PI,
        }]
    }
}

/// The builder of a `Simultaneous` block: every move checked on the chain as it is added.
struct Block<'a> {
    items: Vec<Item>,
    at: Pose,
    q: Joints,
    turns: &'a Turns,
    op: &'a str,
}

impl Block<'_> {
    fn push(
        &mut self,
        kind: MoveKind,
        shape: Shape,
        to: Pose,
        hint: Vec<JointHint>,
        what: &str,
    ) -> Result<(), StrategyError> {
        if let Shape::Arc { center, normal, .. } = shape
            && let Some(problem) = pathcraft_ir::turning_arc_problem(self.at, to, center, normal)
        {
            return Err(self.refused(what, &problem));
        }
        self.q = self
            .turns
            .step(self.at, &self.q, to, &hint, Path::from(shape))
            .map_err(|e| self.refused(what, &e))?;
        self.items.push(Item::Move(Move {
            kind,
            shape,
            to,
            hint,
        }));
        self.at = to;
        Ok(())
    }

    fn refused(&self, what: &str, why: &str) -> StrategyError {
        StrategyError::new(
            code::INVALID_VALUE,
            self.op,
            format!("{what}: the machine's kinematic chain refuses it: {why}"),
        )
    }
}

/// The tangent height along `axis`, or `unsupported_axis_mode` for an axis that is not across
/// the joint's line.
fn tangent(rot: &Rotary, axis: UnitVec3, op: &str, what: &str) -> Result<f64, StrategyError> {
    rot.cylinder.tangent_height(axis).map_err(|e| {
        StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{op}/tool_axis"),
            format!("{what}: {e}"),
        )
    })
}

/// `p` moved along `axis` to the height `t` along it.
fn at_height(p: Vec3, axis: UnitVec3, t: f64) -> Vec3 {
    let u = axis.get();
    p + u * (t - p.dot(u))
}

/// Links `toolpath` on the machine's kinematic chain `kin`, starting from `from` (a pose with
/// the joint's angle as its hint, as [`PoseLinked::end`] gives it; without a hint, the angle
/// `ik` takes from 0). See the module note.
pub fn link_poses(
    toolpath: &PoseToolpath,
    p: &PoseLinkParams,
    kin: &KinChain,
    from: &PosePoint,
) -> Result<PoseLinked, StrategyError> {
    let op = p.op_pointer.as_str();
    let rot = Rotary::of(kin, p)?;
    match p.linking.entry {
        Entry::Plunge => {}
        Entry::Ramp { .. } | Entry::Helix { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op}/linking/entry"),
                "a chain whose tool axis turns is entered along its tool axis: a ramp or a helix \
                 runs in the plane of one fixed axis, so use a plunge entry",
            ));
        }
    }
    if p.ramp_limit < 90.0 && !toolpath.chains.is_empty() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/linking/entry"),
            "this tool cannot plunge into material (it does not cut at its centre), and a chain \
             whose tool axis turns is entered along its tool axis",
        ));
    }
    for (name, lead) in [
        ("lead_in", &p.linking.lead_in),
        ("lead_out", &p.linking.lead_out),
    ] {
        if lead.is_some() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/linking/{name}"),
                "this operation reports no room for a lead beside its chains",
            ));
        }
    }
    toolpath
        .check(kin)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, op, e))?;
    let turns = Turns::new(kin).map_err(|e| StrategyError::new(code::INVALID_VALUE, op, e))?;
    let q = turns
        .start(from.pose, &from.hint)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, op, format!("the start pose: {e}")))?;
    let mut b = Block {
        items: Vec::new(),
        at: from.pose,
        q,
        turns: &turns,
        op,
    };
    let rapid = MoveKind::Rapid;
    let plunge = MoveKind::Feed {
        f: p.feeds.plunge,
        class: FeedClass::Plunge,
    };
    // Onto the cylinder along the start's axis.
    retract(
        &mut b,
        &rot,
        "the move from the start onto the clearance cylinder",
    )?;
    for (i, chain) in toolpath.chains.iter().enumerate() {
        let Some(first) = chain.points.first() else {
            continue;
        };
        let u0 = first.pose.axis;
        let t0 = tangent(&rot, u0, op, &format!("chain {i}'s first point"))?;
        let above = Pose::new(at_height(first.pose.p, u0, t0), u0);
        link_on_cylinder(&mut b, &rot, above, &first.hint, i)?;
        // Down the tool axis onto the chain (up it, for a chain that starts beyond the
        // cylinder: a rapid).
        let height = first.pose.p.dot(u0.get());
        if height < t0 {
            b.push(
                plunge,
                Shape::Line,
                first.pose,
                first.hint.clone(),
                &format!("the entry of chain {i}"),
            )?;
        } else if height > t0 {
            b.push(
                rapid,
                Shape::Line,
                first.pose,
                first.hint.clone(),
                &format!("the entry of chain {i}"),
            )?;
        }
        cut(&mut b, chain, p.feeds.cut, i)?;
        retract(&mut b, &rot, &format!("the retract after chain {i}"))?;
    }
    let angle = rot.angle(&b.q);
    Ok(PoseLinked {
        end: PosePoint {
            pose: b.at,
            hint: rot.hint(angle),
        },
        items: b.items,
        diagnostics: Vec::new(),
    })
}

/// The chain's own moves at the cut feed times their scales.
fn cut(b: &mut Block, chain: &PoseChain, feed: f64, i: usize) -> Result<(), StrategyError> {
    for (k, point) in chain.points.iter().enumerate().skip(1) {
        let j = k - 1;
        let shape = match chain.bend(j) {
            PoseBend::Straight => Shape::Line,
            PoseBend::Arc {
                center,
                normal,
                ccw,
            } => Shape::Arc {
                center,
                normal,
                ccw,
                turns: 0,
            },
        };
        let scale = chain.feed_scale.get(j).copied().unwrap_or(1.0);
        b.push(
            MoveKind::Feed {
                f: feed * scale,
                class: FeedClass::Cut,
            },
            shape,
            point.pose,
            point.hint.clone(),
            &format!("move {j} of chain {i}"),
        )?;
    }
    Ok(())
}

/// A rapid along the tool axis to the tangent height, where the tip is not there yet.
fn retract(b: &mut Block, rot: &Rotary, what: &str) -> Result<(), StrategyError> {
    let u = b.at.axis;
    let t = tangent(rot, u, b.op, what)?;
    let to = at_height(b.at.p, u, t);
    if to != b.at.p {
        b.push(
            MoveKind::Rapid,
            Shape::Line,
            Pose::new(to, u),
            Vec::new(),
            what,
        )?;
    }
    Ok(())
}

/// The link at the tangent height from where the tool is (on the cylinder) to `to` (on the
/// cylinder above chain `i`'s first point, whose hints are `hint`): an arc about the joint's
/// line turning the joint and moving along it, then straight across at the tool axis it
/// ends at (module note).
fn link_on_cylinder(
    b: &mut Block,
    rot: &Rotary,
    to: Pose,
    hint: &[JointHint],
    i: usize,
) -> Result<(), StrategyError> {
    let what = format!("the link to chain {i}");
    let (d, c) = (rot.d, rot.c);
    let (u0, u1) = (b.at.axis.get(), to.axis.get());
    let a0 = rot.angle(&b.q);
    // The joint's turn: as the next pose's hint says, else the least, minus the turn about d
    // that takes the tool axis from u0 to u1 (a positive joint turn turns the tool by minus
    // its angle, architecture §12.1).
    let flat = |v: Vec3| v - d * v.dot(d);
    let (f0, f1) = (flat(u0), flat(u1));
    let beta = m::atan2(d.dot(f0.cross(f1)), f0.dot(f1));
    let a1 = match hint.iter().find(|h| h.joint == rot.name) {
        Some(h) => h.deg * m::PI / 180.0,
        None => a0 - beta,
    };
    let turn = a1 - a0;
    if !turn.is_finite() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            b.op,
            format!("{what}: the joint's turn {turn} is not finite"),
        ));
    }
    // The tip's place across the axis at the start, carried round to the end's tool axis.
    let s = b.at.p - c;
    let across0 = d.cross(u0);
    let w0 = s.dot(across0);
    let h0 = s.dot(u0);
    let x1 = (to.p - c).dot(d);
    let mid = c + d * x1 + u1 * h0 + d.cross(u1) * w0;
    let end_hint = rot.hint(a1);
    // Ends that differ by no more than the IR's radius tolerance are one point: the arc ends
    // on the next chain's own point.
    let mid = if (to.p - mid).length() <= ARC_RADIUS_TOL {
        to.p
    } else {
        mid
    };
    let short = flat(mid - b.at.p).length() <= ARC_RADIUS_TOL;
    if !short || turn.abs() >= m::PI {
        // The arc sweeps |turn| about d, counter-clockwise when the joint turns negatively.
        // Ends that coincide across the axis make an arc of a whole turn (as in G-code), and
        // `turns` counts the turns beyond its first.
        let whole = if short {
            (turn.abs() / TURN).round() - 1.0
        } else {
            (turn.abs() / TURN).floor()
        };
        if !(whole >= 0.0 && whole <= f64::from(u32::MAX)) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                b.op,
                format!("{what}: the joint's turn of {turn} rad is too large"),
            ));
        }
        // A whole number in the range of u32, so the conversion is exact.
        let turns = whole as u32;
        b.push(
            MoveKind::Rapid,
            Shape::Arc {
                center: c,
                normal: rot.dir,
                ccw: turn < 0.0,
                turns,
            },
            Pose::new(mid, to.axis),
            end_hint.clone(),
            &what,
        )?;
    } else if mid != b.at.p || !b.at.axis.approx_eq(to.axis, 0.0) {
        // A turn too small for an arc: straight along the joint's line, the axis turning by
        // at most the radius tolerance's angle.
        b.push(
            MoveKind::Rapid,
            Shape::Line,
            Pose::new(mid, to.axis),
            end_hint.clone(),
            &what,
        )?;
    }
    if to.p != b.at.p {
        b.push(MoveKind::Rapid, Shape::Line, to, end_hint, &what)?;
    }
    Ok(())
}

/// Lowers the feed of every feed move of `items` (a `Simultaneous` block starting at `from`)
/// that would pass a limit of the machine, to the most the limits allow; see the module note.
/// `limits` gives `max_cut`, `max_plunge` and the post's feed resolution, and the linear axes in
/// the machine frame (their directions in the operation frame, where the tool axis is +Z); the
/// joints' own `max_feed` come from `kin`. A move that turns a joint runs in inverse time, so
/// its lowered feed is not rounded to the feed resolution. `Err` names a move the chain cannot
/// follow (linking's own output never has one).
pub fn limit_pose_feeds(
    items: &mut [Item],
    from: &PosePoint,
    kin: &KinChain,
    limits: &FeedLimits,
) -> Result<Limited, String> {
    let turns = Turns::new(kin)?;
    let mut q = turns
        .start(from.pose, &from.hint)
        .map_err(|e| format!("the start pose: {e}"))?;
    let mut at = from.pose;
    let mut out = Limited::default();
    for (i, item) in items.iter_mut().enumerate() {
        let Item::Move(mv) = item else { continue };
        let next = turns
            .step(at, &q, mv.to, &mv.hint, Path::from(mv.shape))
            .map_err(|e| format!("item {i}: {e}"))?;
        if let MoveKind::Feed { f, class } = mv.kind
            && let Some((allowed, by, exact)) = allowed(kin, limits, at, &q, mv, &next)?
            && f > allowed
        {
            let lowered = if exact {
                allowed
            } else {
                limits.written_at_most(allowed)
            };
            if lowered < f {
                mv.kind = MoveKind::Feed { f: lowered, class };
                out.moves += 1;
                out.first.get_or_insert(mv.to.p);
                if out.slowest.is_none_or(|(s, _)| lowered < s) {
                    out.slowest = Some((lowered, f));
                }
                if !out.by.contains(&by) {
                    out.by.push(by);
                }
            }
        }
        at = mv.to;
        q = next;
    }
    Ok(out)
}

/// The fastest feed of `mv` from `at` (joint values `q`) to joint values `next`, the limit that
/// sets it and whether the feed is written in inverse time (not rounded to the feed steps);
/// `None` for a move of no length.
fn allowed(
    kin: &KinChain,
    limits: &FeedLimits,
    at: Pose,
    q: &Joints,
    mv: &Move,
    next: &Joints,
) -> Result<Option<(f64, String, bool)>, String> {
    let turning = kin
        .joints()
        .iter()
        .zip(q.0.iter().zip(&next.0))
        .any(|(j, (a, b))| j.is_rotary() && a != b);
    if !turning {
        // In the operation frame of q the tool axis is +Z and the linear axes are the
        // machine's: the fixed-axis limits hold as they are.
        let frame = pathcraft_kin::part_motion(kin, q).map_err(|e| e.to_string())?;
        let shape = match mv.shape {
            Shape::Line => Shape::Line,
            Shape::Arc {
                center,
                normal,
                ccw,
                turns,
            } => {
                let n = UnitVec3::new(frame.vector(normal.get()))
                    .ok_or_else(|| "an arc's normal turns to nothing".to_owned())?;
                Shape::Arc {
                    center: frame.point(center),
                    normal: n,
                    ccw,
                    turns,
                }
            }
        };
        return Ok(crate::feed::allowed_feed(
            frame.point(at.p),
            frame.point(mv.to.p),
            &shape,
            limits,
        )
        .map(|(f, by)| (f, by, false)));
    }
    // The IR path's length: a line's chord, an arc's helix.
    let length = match mv.shape {
        Shape::Line => (mv.to.p - at.p).length(),
        Shape::Arc { center, normal, .. } => {
            let n = normal.get();
            let r = {
                let v = at.p - center;
                (v - n * v.dot(n)).length()
            };
            let rise = (mv.to.p - at.p).dot(n);
            let sweep = kin
                .joints()
                .iter()
                .zip(q.0.iter().zip(&next.0))
                .filter(|(j, _)| j.is_rotary())
                .map(|(_, (a, b))| (b - a).abs())
                .fold(0.0, f64::max);
            (sweep * r * sweep * r + rise * rise).sqrt()
        }
    };
    if !(length.is_finite() && length > 0.0) {
        return Ok(None);
    }
    // The joint rates at a feed of 1 mm/min: the move takes `length` minutes.
    let rates = pathcraft_kin::joint_rates(kin, q, next, length).map_err(|e| e.to_string())?;
    let mut best: Option<(f64, String)> = None;
    let mut take = |f: f64, by: String| {
        if f.is_finite() && best.as_ref().is_none_or(|(b, _)| f < *b) {
            best = Some((f, by));
        }
    };
    let mut linear = 0.0;
    for (j, &rate) in kin.joints().iter().zip(&rates) {
        if rate > 0.0 {
            take(j.max_feed / rate, j.name.clone());
        }
        if !j.is_rotary() {
            linear += rate * rate;
        }
    }
    let linear = linear.sqrt();
    if linear > 0.0 {
        take(limits.max_cut / linear, "max_cut".to_owned());
    }
    Ok(best.map(|(f, by)| (f, by, true)))
}

#[cfg(test)]
mod tests;
