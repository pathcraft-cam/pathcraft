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
//! * **Entries along the tool axis.** A chain is entered from the point above its entry (its
//!   first point, or its lead-in's start) at the tangent height, straight down its tool axis:
//!   by a rapid to [`RAPID_STANDOFF`] above the material the chain reports over its entry
//!   (`material_above`, measured along that point's tool axis), then a plunge. A chain that
//!   reports none, or whose entry is a lead-in's start (where nothing was measured), is
//!   plunged into from the cylinder; one that starts clear of its material is reached by the
//!   rapid alone. Ramps and helices are a fixed-axis chain's (they run along the
//!   chain's first moves in the plane normal to one axis): on a pose chain they are
//!   `unsupported`, and a tool that cannot plunge is an error where the entry enters material.
//! * **Leads on the unrolled plane.** A wrapped operation's leads (`wrap_radius` given) are
//!   laid out on its unrolled plane (along the axis, and arc length at `r_w`), within the
//!   `line_room` the chain reports: a line lead carries the chain's end point on along its end
//!   move's unrolled direction, so it is a helix about the joint's line at the end point's
//!   radius (a line along it where the joint stands still), as a wrapped straight is. A lead
//!   arc is a circle on that plane, no single move of the machine's: it is chorded within the
//!   dialect's `linearize_tol` (D147), which this linking does not do yet, so it is
//!   `unsupported`; so is a lead of an operation that is not wrapped.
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
//!   to the next chain's first pose, or as that pose's hint says (whole turns included), and
//!   the link's end carries the angle as a hint, so the turn count never depends on a guess.
//!   The least turn is taken on a limited joint too: a strategy hints the way round its range
//!   (`PoseChain::check` refuses a chain whose angles leave it), and a link that would leave it
//!   is the post's error (the rotary range along a move, M7.10).
//! * **Feeds within the joints' rates** ([`limit_pose_feeds`]): a feed move whose joint rates
//!   (`kin::joint_rates`, the time being the IR path's length over its feed, as the post's
//!   inverse time `F = f / L` makes it) pass a joint's `max_feed`, whose linear axes together
//!   move faster than the machine's `max_cut`, or that plunges along the tool axis faster than
//!   `max_plunge`, runs at the most the limits allow, and the engine says so with
//!   `feed_limited`. A move that turns no joint is capped in its operation frame as a fixed-axis
//!   move is ([`crate::feed`]). The rates are the move's averages, exact for an arc about the
//!   joint's line (one joint-linear move). A turning straight move, which the post splits into
//!   parts (M7.10), runs its joints faster in some parts than on average: holding each written
//!   part to the joints' limits is the post's, with the inverse time it writes (M7.11).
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

use crate::RAPID_STANDOFF;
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
use pathcraft_job::Lead;
use pathcraft_job::Linking;
use pathcraft_kin::Chain as KinChain;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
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
    /// A wrapped operation's wrap radius `r_w` (mm), whose unrolled plane its leads are laid
    /// out on; `None` for other operations, which take no lead.
    pub wrap_radius: Option<f64>,
}

/// The linked moves of a `Simultaneous` block and where they end: on the clearance cylinder,
/// with the rotary joint's angle as the hint (degrees, unwrapped), which the next operation
/// starts from.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseLinked {
    pub items: Vec<Item>,
    pub end: PosePoint,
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

    /// The angle of the joint in `q`, radians; an error where `q` lacks it (never from
    /// `Turns`, which gives every joint's value).
    fn angle(&self, q: &Joints, op: &str) -> Result<f64, StrategyError> {
        q.0.get(self.index).copied().ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!("the joint values lack joint {}", self.name),
            )
        })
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
    toolpath
        .check(kin)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, op, e))?;
    // A laser's chains are linked by the laser's rules (beam off, the head's focus height),
    // never as a cutter's, which would drop their power.
    if let Some(i) = toolpath.chains.iter().position(PoseChain::is_laser) {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            op,
            format!(
                "chain {i} is a laser's, and linking a laser's chains whose tool axis turns is \
                 not implemented (roadmap M7.18)"
            ),
        ));
    }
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
    let plunge = MoveKind::Feed {
        f: p.feeds.plunge,
        class: FeedClass::Plunge,
    };
    let lead_feed = p.feeds.lead.unwrap_or(p.feeds.cut);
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
        let (lead_in, lead_out) = leads(chain, p, &rot, &turns, i)?;
        // The tool enters where the lead-in starts, or at the chain's first point; a hint on
        // the chain's first point carries over to the lead's start, turned with it.
        let lead_start = lead_in.map(|(pose, turn)| PosePoint {
            pose,
            hint: first
                .hint
                .iter()
                .map(|h| JointHint {
                    joint: h.joint.clone(),
                    deg: if h.joint == rot.name {
                        h.deg + turn * 180.0 / m::PI
                    } else {
                        h.deg
                    },
                })
                .collect(),
        });
        let entry = lead_start.as_ref().unwrap_or(first);
        let u0 = entry.pose.axis;
        let t0 = tangent(&rot, u0, op, &format!("chain {i}'s entry"))?;
        let above = Pose::new(at_height(entry.pose.p, u0, t0), u0);
        link_on_cylinder(&mut b, &rot, above, &entry.hint, i)?;
        // Down the tool axis: a rapid to the standoff above the material the chain reports,
        // a plunge from there (from the cylinder when it reports none).
        let height = entry.pose.p.dot(u0.get());
        // The material is measured over the chain's first point; nothing is known over a
        // lead-in's start, so that entry plunges from the cylinder.
        let material = chain.material_above.filter(|_| lead_in.is_none());
        let stop = match material {
            Some(a) => {
                let stop = height + a + RAPID_STANDOFF;
                if stop > t0 {
                    return Err(StrategyError::new(
                        code::INVALID_VALUE,
                        p.clearance_pointer.clone(),
                        format!(
                            "the clearance cylinder (safe_r {}) is less than {RAPID_STANDOFF} \
                             mm above the material over chain {i}'s entry",
                            p.safe_r
                        ),
                    ));
                }
                stop.max(height)
            }
            None => t0.max(height),
        };
        let what = format!("the entry of chain {i}");
        if stop < t0 || height > t0 {
            b.push(
                MoveKind::Rapid,
                Shape::Line,
                Pose::new(at_height(entry.pose.p, u0, stop), u0),
                entry.hint.clone(),
                &what,
            )?;
        }
        if height < stop {
            // Into material, unless the chain starts clear of it.
            if p.ramp_limit < 90.0 && material.is_none_or(|a| a > 0.0) {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    format!("{op}/linking/entry"),
                    "this tool cannot plunge into material (it does not cut at its centre), and \
                     a chain whose tool axis turns is entered along its tool axis",
                ));
            }
            b.push(plunge, Shape::Line, entry.pose, entry.hint.clone(), &what)?;
        }
        if let Some((_, turn)) = lead_in {
            let kind = MoveKind::Feed {
                f: lead_feed,
                class: FeedClass::LeadIn,
            };
            lead_move(&mut b, &rot, first.pose, -turn, kind, i)?;
        }
        cut(&mut b, chain, p.feeds.cut, i)?;
        if let Some((pose, turn)) = lead_out {
            let kind = MoveKind::Feed {
                f: lead_feed,
                class: FeedClass::LeadOut,
            };
            lead_move(&mut b, &rot, pose, turn, kind, i)?;
        }
        retract(&mut b, &rot, &format!("the retract after chain {i}"))?;
    }
    let angle = rot.angle(&b.q, op)?;
    Ok(PoseLinked {
        end: PosePoint {
            pose: b.at,
            hint: rot.hint(angle),
        },
        items: b.items,
    })
}

/// The shape of a move from `a` to `b` that turns the joint by `turn` (radians) with the tip
/// keeping its distance from the joint's line: an arc about that line sweeping |turn|,
/// counter-clockwise about its direction when the joint turns negatively (a positive joint
/// turn turns the tool by minus its angle). Ends that coincide across the line make an arc of
/// a whole turn (as in G-code), and `turns` counts the turns beyond its first; a turn below
/// half a turn whose ends coincide across the line is a line along it, the axis turning by at
/// most the radius tolerance's angle.
fn about_line(rot: &Rotary, a: Vec3, b: Vec3, turn: f64) -> Result<Shape, String> {
    let d = rot.d;
    let v = b - a;
    let short = (v - d * v.dot(d)).length() <= ARC_RADIUS_TOL;
    if short && turn.abs() < m::PI {
        return Ok(Shape::Line);
    }
    let whole = if short {
        (turn.abs() / TURN).round() - 1.0
    } else {
        (turn.abs() / TURN).floor()
    };
    if !(whole >= 0.0 && whole <= f64::from(u32::MAX)) {
        return Err(format!("the joint's turn of {turn} rad is too large"));
    }
    // A whole number in the range of u32, so the conversion is exact.
    let turns = whole as u32;
    Ok(Shape::Arc {
        center: rot.c,
        normal: rot.dir,
        ccw: turn < 0.0,
        turns,
    })
}

/// A lead's move to `to` at the lead feed, the joint turning by `turn` (radians): straight on
/// the unrolled plane, so a helix about the joint's line (an arc that turns the joint), or a
/// line along it where the joint stands still. Its end carries the joint's angle as a hint.
fn lead_move(
    b: &mut Block,
    rot: &Rotary,
    to: Pose,
    turn: f64,
    kind: MoveKind,
    i: usize,
) -> Result<(), StrategyError> {
    let what = format!("a lead of chain {i}");
    let shape = about_line(rot, b.at.p, to.p, turn)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, b.op, format!("{what}: {e}")))?;
    let hint = rot.hint(rot.angle(&b.q, b.op)? + turn);
    b.push(kind, shape, to, hint, &what)
}

/// A lead's far end and the joint's turn from the chain's end to it (radians).
type LeadEnd = (Pose, f64);

/// The chain's line leads on the unrolled plane (module note): the lead-in's start and the
/// lead-out's end, each the chain's end point carried along its end move's unrolled
/// direction, a rigid turn about the joint's line and a shift along it.
fn leads(
    chain: &PoseChain,
    p: &PoseLinkParams,
    rot: &Rotary,
    turns: &Turns,
    i: usize,
) -> Result<(Option<LeadEnd>, Option<LeadEnd>), StrategyError> {
    let op = p.op_pointer.as_str();
    let mut out = (None, None);
    for (k, lead) in [&p.linking.lead_in, &p.linking.lead_out]
        .into_iter()
        .enumerate()
    {
        let name = if k == 0 { "lead_in" } else { "lead_out" };
        let length = match lead {
            None => continue,
            Some(Lead::Arc { .. }) => {
                return Err(StrategyError::new(
                    code::UNSUPPORTED,
                    format!("{op}/linking/{name}/arc"),
                    "a lead arc on the unrolled plane is no move of the machine's (it would be \
                     chorded within linearize_tol, which is not built yet); use a line lead",
                ));
            }
            Some(Lead::Line { length }) => *length,
        };
        let at = format!("{op}/linking/{name}/line/length");
        let Some(r_w) = p.wrap_radius else {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                at,
                "a lead of a chain whose tool axis turns is laid out on the unrolled plane of a \
                 wrapped operation; this operation has none",
            ));
        };
        if !(r_w.is_finite() && r_w > 0.0) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!("the wrap radius {r_w} mm must be finite and above 0"),
            ));
        }
        let room = chain.line_room.get(k).copied().unwrap_or(0.0);
        if room < length {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "a line lead {length} mm long does not fit at chain {i}'s {}; there is room \
                     for {room:.3} mm",
                    if k == 0 { "start" } else { "end" }
                ),
            ));
        }
        // The end move, from its first point to its second (k = 0) or the chain's last move.
        let n = chain.points.len();
        let (j0, j1) = if k == 0 {
            (0, 1)
        } else {
            (n.saturating_sub(2), n.saturating_sub(1))
        };
        let (Some(a), Some(c)) = (chain.points.get(j0), chain.points.get(j1)) else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "a lead needs a chain with a move",
            ));
        };
        let bend = chain.bend(j0);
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
        let fail = |e: String| StrategyError::new(code::INVALID_VALUE, op, e);
        let qa = turns.start(a.pose, &a.hint).map_err(fail)?;
        let qc = turns
            .step(a.pose, &qa, c.pose, &c.hint, path)
            .map_err(fail)?;
        // Unrolled: along the axis, and arc length at the wrap radius.
        let dx = (c.pose.p - a.pose.p).dot(rot.d);
        let ds = (rot.angle(&qc, op)? - rot.angle(&qa, op)?) * r_w;
        let len = (dx * dx + ds * ds).sqrt();
        if !(len.is_finite() && len > 0.0) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "the chain's end move has no length on the unrolled plane",
            ));
        }
        // Back along the first move, on along the last.
        let sign = if k == 0 { -1.0 } else { 1.0 };
        let end = if k == 0 { a } else { c };
        let shift = dx / len * length * sign;
        let turn = ds / len * length * sign / r_w;
        // The joint turning by `turn` turns the tool by −turn about d.
        let point = rot.c + rot.d * shift + turned(end.pose.p - rot.c, rot.d, -turn);
        let axis = UnitVec3::new(turned(end.pose.axis.get(), rot.d, -turn))
            .ok_or_else(|| fail("a lead's tool axis turns to nothing".to_owned()))?;
        let lead = (Pose::new(point, axis), turn);
        if k == 0 {
            out.0 = Some(lead);
        } else {
            out.1 = Some(lead);
        }
    }
    Ok(out)
}

/// `v` turned about the unit vector `d` by `phi` radians (Rodrigues' formula).
fn turned(v: Vec3, d: Vec3, phi: f64) -> Vec3 {
    let (s, c) = (m::sin(phi), m::cos(phi));
    v * c + d.cross(v) * s + d * (d.dot(v) * (1.0 - c))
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
    let a0 = rot.angle(&b.q, b.op)?;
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
    let shape = about_line(rot, b.at.p, mid, turn)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, b.op, format!("{what}: {e}")))?;
    if shape != Shape::Line || mid != b.at.p || !b.at.axis.approx_eq(to.axis, 0.0) {
        b.push(
            MoveKind::Rapid,
            shape,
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

/// The first beam move of `items` (a `Simultaneous` block starting at `from`) whose feed is
/// above what the limits allow along it: where it ends, its feed, the most allowed and the
/// limit that sets it (a joint's name, `max_cut` or `max_plunge`), as [`limit_pose_feeds`]
/// computes them for a cutter's feed (a turning move's joint rates included). A beam's feed is
/// never lowered (`crate::beam_over_limit`, architecture §3 "Laser operations"): one above
/// its limit is the caller's error. `Err` names a move the chain cannot follow.
pub fn pose_beam_over_limit(
    items: &[Item],
    from: &PosePoint,
    kin: &KinChain,
    limits: &FeedLimits,
) -> Result<Option<(Vec3, f64, f64, String)>, String> {
    let turns = Turns::new(kin)?;
    let mut q = turns
        .start(from.pose, &from.hint)
        .map_err(|e| format!("the start pose: {e}"))?;
    let mut at = from.pose;
    for (i, item) in items.iter().enumerate() {
        let Item::Move(mv) = item else { continue };
        let next = turns
            .step(at, &q, mv.to, &mv.hint, Path::from(mv.shape))
            .map_err(|e| format!("item {i}: {e}"))?;
        if let MoveKind::Beam { f, .. } = mv.kind
            && let Some((allowed, by, _)) = allowed(kin, limits, at, &q, mv, &next)?
            && f > allowed
        {
            return Ok(Some((mv.to.p, f, allowed, by)));
        }
        at = mv.to;
        q = next;
    }
    Ok(None)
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
