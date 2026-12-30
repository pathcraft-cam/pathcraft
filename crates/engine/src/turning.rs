//! Operations whose tool axis turns while it cuts (M7.16; architecture §12.1, "Wrapped 2.5D"
//! and "`Simultaneous`"): a wrapped 2D operation is planned on its unrolled plane
//! (`strategy::wrap`) and rotary finishing on the radial cutter-location surface
//! (`strategy::rotary_finish`); both give pose chains, which `linking::link_poses` links on the
//! setup's kinematic chain into the moves of a `Simultaneous` block, in the workpiece frame.
//! `rotary_rough` is planned by the strategy (M7.15) and not run here: `unsupported_axis_mode`.
//!
//! * The setup holds the part on a rotary joint of the job's machine; without either the
//!   operation is `unsupported_axis_mode` at its tool axis, never planned as if the axis were
//!   +Z (rule 7).
//! * A wrapped operation reads a 2D drawing, in the workpiece frame as every 2D operation does;
//!   the chords of what has no exact pose-chain move stay within the dialect's `linearize_tol`
//!   (D147). Engraved text is not wrapped yet: `unsupported`.
//! * Rotary finishing reads the operation's 3D part in the workpiece frame and the stock's
//!   reach from the rotary axis.
//! * The feeds are held to the joints' rates (`linking::limit_pose_feeds`), with `feed_limited`.
//!   Linking lowers a feed to a limit exactly, on the IR's move; the post writes that move as
//!   lines whose joint words are rounded to its grid, and a short line's rounded turn is a
//!   larger share of it (0.001° on a line that turns 0.15° is 0.65 %), so a line can turn the
//!   joint that much faster than the limit. The post takes up what its rounding of F allows
//!   (0.5 %, `post::inverse`) and refuses the rest (`feed_limit`; it never lowers a feed): an
//!   operation whose feed is held at a joint's limit can stop there, with nothing written.
//!   What keeps such a program below the limit is the owner's to decide (D177; docs/roadmap.md,
//!   "Open").
//! * No rapid enters a machine-frame keep-out (D44): each rapid is checked in the operation
//!   frame of the joint values it starts from, where the tool axis is +Z and the coordinates
//!   are the linear joints' (`kin::part_motion`). A rapid of pose linking moves along the tool
//!   axis or on the clearance cylinder with the joint, which is a straight line of the linear
//!   joints, so the check is the one a fixed-axis rapid gets.
//! * These plans are not kept in the session's plan cache, and what they cut is not part of the
//!   in-process material of a later operation, which then plans as if it were still there (it
//!   may cut air, and never meets material it does not expect).

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::pipeline;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Iso3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::Move;
use pathcraft_ir::Path;
use pathcraft_ir::Shape;
use pathcraft_ir::Turns;
use pathcraft_job::Machine;
use pathcraft_job::OpKind;
use pathcraft_job::ToolAxis;
use pathcraft_kin::Chain;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
use pathcraft_linking::FeedLimits;
use pathcraft_linking::PoseLinkParams;
use pathcraft_linking::keep_out::KeepOut;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::Context;
use pathcraft_strategy::PosePoint;
use pathcraft_strategy::PoseToolpath;
use pathcraft_strategy::StrategyError;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Whether `axis` turns while the tool cuts: a wrapped or a simultaneous one.
pub(crate) fn turns(axis: &ToolAxis) -> bool {
    match axis {
        ToolAxis::Wrapped { .. } | ToolAxis::Simultaneous { .. } => true,
        ToolAxis::Fixed(_) | ToolAxis::Indexed { .. } => false,
    }
}

/// What the pipeline gives a turning operation.
pub(crate) struct Input<'a> {
    pub ctx: &'a Ctx,
    pub loaded: &'a Loaded,
    pub machine: Option<&'a Machine>,
    pub setup: usize,
    pub op: usize,
    pub parts: &'a BTreeMap<String, PartGeom>,
    /// `…/clearance/cylinder/safe_r`.
    pub clearance_pointer: &'a str,
    /// The clearance cylinder's radius: the setup's tangent height.
    pub safe_r: f64,
    /// Where the tool stands: on the clearance cylinder, the joint's angle as the hint.
    pub from: &'a PosePoint,
    pub feed_limits: Option<&'a FeedLimits>,
    pub keep_outs: &'a [KeepOut],
}

/// A turning operation, planned and linked.
pub(crate) struct Linked {
    /// The moves of its `Simultaneous` block, in the workpiece frame.
    pub items: Vec<Item>,
    /// Where they end: on the clearance cylinder, the joint's angle as the hint.
    pub end: PosePoint,
    /// The joint's angle there (degrees, unwrapped) and the motion into its operation frame.
    pub index: (f64, Iso3),
    pub chains: usize,
    pub tool_number: u32,
    pub diagnostics: Vec<Diagnostic>,
}

/// The scallop rotary finishing declares for `op` (mm), for the oracle's expectation: the
/// strategy's own declaration for a stock reaching `stock_r` from the axis
/// (`rotary_finish::declared_scallop`, which says how it relates to the plan's). 0 for any
/// other operation and where the strategy declares none.
pub(crate) fn declared_scallop(
    op: &pathcraft_job::Operation,
    tool: &pathcraft_tool::Tool,
    stock_r: f64,
) -> f64 {
    let OpKind::RotaryFinish(r) = &op.kind else {
        return 0.0;
    };
    pathcraft_strategy::rotary_finish::declared_scallop(
        tool.effective_cutter(),
        &pathcraft_strategy::rotary_finish::RotaryFinish::of(r),
        stock_r,
        op.heights.allowance_z.unwrap_or(0.0),
    )
    .filter(|s| s.is_finite() && *s > 0.0)
    .unwrap_or(0.0)
}

/// The setup's kinematic chain with its one part-side rotary joint: the joint's index.
pub(crate) fn setup_chain(
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    at: &str,
) -> Result<(Chain, usize), CommandError> {
    let refuse =
        |m: String| CommandError::new(code::UNSUPPORTED_AXIS_MODE, m).at(loaded.locate(at));
    let s = loaded
        .job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let pathcraft_job::Workholding::Rotary { joint, .. } = &s.workholding else {
        return Err(refuse(
            "a tool axis that turns while it cuts needs rotary workholding; a table setup \
             machines with +Z only"
                .to_owned(),
        ));
    };
    let chain = machine
        .setup_chain(&s.workholding, None)
        .map_err(|e| refuse(format!("the setup's kinematic chain: {}", e.message)))?;
    let index = chain
        .single_part_rotary()
        .filter(|&i| chain.joints().get(i).is_some_and(|j| &j.name == joint))
        .ok_or_else(|| {
            refuse(format!(
                "the machine's chain has no single part-side rotary joint `{joint}` to turn the \
                 part on"
            ))
        })?;
    Ok((chain, index))
}

/// The motion from the workpiece frame into the operation frame of the rotary joint `index` at
/// `deg` (architecture §12.1, "The operation frame").
pub(crate) fn motion_at(chain: &Chain, index: usize, deg: f64) -> Result<Iso3, String> {
    let mut q = vec![0.0; chain.joints().len()];
    if let Some(slot) = q.get_mut(index) {
        *slot = deg.to_radians();
    }
    pathcraft_kin::part_motion(chain, &Joints(q)).map_err(|e| format!("{e:?}"))
}

/// The largest distance of the stock from the rotary joint's line (mm): of the corners of its
/// box in the workpiece frame, and for cylinder stock at most its radius (a cylinder's box
/// reaches its corners, the cylinder itself only its radius).
pub(crate) fn stock_reach(
    stock: Aabb3,
    shape: &pathcraft_job::StockShape,
    chain: &Chain,
    index: usize,
) -> Option<f64> {
    let joint = chain.joints().get(index)?;
    let JointKind::Rotary { pivot, .. } = joint.kind else {
        return None;
    };
    let u = joint.dir.get();
    let mut reach = 0.0f64;
    for i in 0..8u8 {
        let c = Vec3::new(
            if i & 1 == 0 { stock.min.x } else { stock.max.x },
            if i & 2 == 0 { stock.min.y } else { stock.max.y },
            if i & 4 == 0 { stock.min.z } else { stock.max.z },
        ) - pivot;
        reach = reach.max((c - u * c.dot(u)).length());
    }
    if let pathcraft_job::StockShape::Cylinder { radius, .. } = shape {
        reach = reach.min(*radius);
    }
    reach.is_finite().then_some(reach)
}

/// Plans and links operation `i.op` (module docs). `solids` holds the 3D parts in the frames
/// they were moved into, by part id and frame (the workpiece frame's key is the part id).
pub(crate) fn link(
    i: &Input<'_>,
    solids: &mut BTreeMap<String, Arc<Mesh>>,
) -> Result<Linked, CommandError> {
    let Input {
        ctx, loaded, setup, ..
    } = *i;
    let job = &loaded.job;
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let op = s
        .operations
        .get(i.op)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no operation"))?;
    let op_pointer = format!("/setups/{setup}/operations/{}", i.op);
    let axis_at = match &op.tool_axis {
        ToolAxis::Wrapped { .. } => format!("{op_pointer}/tool_axis/wrapped"),
        _ => format!("{op_pointer}/tool_axis/simultaneous"),
    };
    let refuse =
        |m: &str| CommandError::new(code::UNSUPPORTED_AXIS_MODE, m).at(loaded.locate(&axis_at));
    let Some(machine) = i.machine else {
        return Err(refuse(
            "a tool axis that turns while it cuts is resolved on the machine's kinematic chain, \
             and the job names no machine of the library",
        ));
    };
    let (kin, rotary) = setup_chain(loaded, machine, setup, &axis_at)?;
    let fail = |e: StrategyError| pipeline::strategy_error(loaded, e);
    let bbox = |id: &str| -> Option<Aabb3> { i.parts.get(id).map(PartGeom::bbox) };
    let part = pipeline::op_part(job, op).and_then(|id| i.parts.get(id).map(|p| (id, p)));

    let (c, toolpath, notes, wrap_radius): (Context, PoseToolpath, Vec<_>, Option<f64>) = match &op
        .tool_axis
    {
        ToolAxis::Wrapped { .. } => {
            if op.geometry.text.is_some() {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    "engraved text is not wrapped onto a cylinder yet; wrap a drawing of it",
                )
                .at(loaded.locate(&format!("{op_pointer}/geometry/text"))));
            }
            // `onto` projects along +Z of the unrolled plane, which is no direction on the
            // cylinder (rule 7).
            if matches!(&op.kind, OpKind::Engrave(g) if g.onto.is_some()) {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    "a wrapped engraving cannot follow a 3D part's surface yet (`onto`); \
                     that is M7.40 (D183)",
                )
                .at(loaded.locate(&format!("{op_pointer}/kind/engrave/onto"))));
            }
            let (mut c, wrap) =
                pathcraft_strategy::wrap::unrolled_context(job, machine, setup, i.op, &bbox)
                    .map_err(fail)?;
            c.cancel = ctx.cancel.clone();
            c.feed_cap = pipeline::feed_cap(Some(machine), op);
            match part {
                Some((_, p @ PartGeom::Drawing { .. })) => {
                    c.planar = pipeline::planar_in_workpiece(p, c.wcs_origin).map_err(|e| {
                        CommandError::new(
                            code::INVALID_JOB,
                            format!("the drawing in the workpiece frame: {e}"),
                        )
                        .at(loaded.locate(&format!("{op_pointer}/geometry/part")))
                    })?;
                }
                Some((id, PartGeom::Solid(_))) => {
                    return Err(CommandError::new(
                        code::UNSUPPORTED,
                        format!(
                            "part `{id}` is a 3D part; a wrapped operation lays a 2D drawing \
                                 (DXF or SVG) on the cylinder"
                        ),
                    )
                    .at(loaded.locate(&format!("{op_pointer}/geometry/part"))));
                }
                None => {}
            }
            let dialect =
                pathcraft_post::dialects::by_id(&machine.controller.dialect).ok_or_else(|| {
                    CommandError::new(
                        code::UNSUPPORTED,
                        format!(
                            "no post for controller dialect `{}` in this build",
                            machine.controller.dialect
                        ),
                    )
                    .at(loaded.locate("/machine"))
                })?;
            let plan =
                pathcraft_strategy::wrap::plan_wrapped(&op.kind, &c, &wrap, dialect.linearize_tol)
                    .map_err(|e| {
                        pipeline::drawing_error(loaded, setup, op, i.parts, c.wcs_origin, e)
                    })?;
            // Pieces joined across the seam (M7.27) are one region on the cylinder; the
            // reference the oracle judges against does not join them yet (D181), so such a
            // plan would be judged against a part without that region: refused, never run.
            if let Some(first) = plan.joined_at_seam.first() {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    format!(
                        "the drawing's curves {} meet across the cylinder's seam and are one \
                         region there; the verification reference does not join them yet \
                         (owner question D181), so this wrapped operation is not run (curve \
                         {} is the first)",
                        plan.joined_at_seam
                            .iter()
                            .map(|c| (c + 1).to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                        first + 1
                    ),
                )
                .at(loaded.locate(&format!("{op_pointer}/geometry"))));
            }
            (c, plan.toolpath, plan.diagnostics, Some(wrap.radius))
        }
        ToolAxis::Simultaneous { .. } => {
            let OpKind::RotaryFinish(r) = &op.kind else {
                return Err(refuse(&format!(
                    "{} turns the part under a radial tool, which this build does not \
                         machine yet",
                    op.kind.name()
                )));
            };
            // The operation as a fixed-axis one resolves the tool, the heights, the stock
            // and the fixtures in the workpiece frame and the clearance cylinder's tangent
            // height; its axis is then the operation's own again, never +Z (rule 7).
            let mut fixed = job.clone();
            if let Some(o) = fixed
                .setups
                .get_mut(setup)
                .and_then(|s| s.operations.get_mut(i.op))
            {
                o.tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
            }
            let mut c =
                Context::from_job_on(&fixed, Some(machine), setup, i.op, &bbox).map_err(fail)?;
            c.tool_axis = op.tool_axis.clone();
            c.cancel = ctx.cancel.clone();
            let part_at = || loaded.locate(&format!("{op_pointer}/geometry/part"));
            let Some((id, PartGeom::Solid(m))) = part else {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    "rotary finishing machines a 3D part (STL, STEP or 3MF)",
                )
                .at(part_at()));
            };
            let mesh = match solids.get(id) {
                Some(m) => Arc::clone(m),
                None => {
                    let moved = Arc::new(
                        pipeline::solid_in_frame(m, c.wcs_origin, &Iso3::IDENTITY)
                            .map_err(|e| e.at(part_at()))?,
                    );
                    solids.insert(id.to_owned(), Arc::clone(&moved));
                    moved
                }
            };
            let stock_r = stock_reach(c.stock, &s.stock.shape, &kin, rotary)
                .ok_or_else(|| refuse("the stock has no finite reach from the rotary axis"))?;
            let plan = pathcraft_strategy::rotary_finish::plan(
                &pathcraft_strategy::rotary_finish::RotaryFinish::of(r),
                &c,
                &kin,
                &mesh,
                stock_r,
            )
            .map_err(fail)?;
            (c, plan.toolpath, plan.diagnostics, None)
        }
        ToolAxis::Fixed(_) | ToolAxis::Indexed { .. } => {
            return Err(refuse("the tool axis does not turn while it cuts"));
        }
    };
    ctx.checkpoint()?;
    let mut diagnostics: Vec<Diagnostic> = notes
        .iter()
        .map(|d| {
            let severity = match d.severity {
                pathcraft_strategy::Severity::Warning => Severity::Warning,
                pathcraft_strategy::Severity::Info => Severity::Info,
            };
            let at = d.at.filter(|p| p.is_finite()).map(|p| [p.x, p.y, p.z]);
            Diagnostic::new(
                severity,
                d.code,
                d.message.clone(),
                Some(loaded.locate_at(&d.pointer, at)),
            )
        })
        .collect();

    let params = PoseLinkParams {
        op_pointer: op_pointer.clone(),
        clearance_pointer: i.clearance_pointer.to_owned(),
        safe_r: i.safe_r,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: c.tool.ramp_limit(),
        wrap_radius,
    };
    let mut linked =
        pathcraft_linking::link_poses(&toolpath, &params, &kin, i.from).map_err(fail)?;
    ctx.checkpoint()?;
    let bug = |m: String| {
        CommandError::new(
            code::INVALID_TOOLPATH,
            format!("linking on the machine's kinematic chain: {m} (a PathCraft bug)"),
        )
        .at(Location::Op {
            op_id: op.id.clone(),
        })
    };
    if let Some(limits) = i.feed_limits {
        let lowered = pathcraft_linking::limit_pose_feeds(&mut linked.items, i.from, &kin, limits)
            .map_err(bug)?;
        if let Some(d) = pipeline::feed_limited_note(loaded, &op_pointer, &op.id, &lowered) {
            diagnostics.push(d);
        }
    }
    if !i.keep_outs.is_empty() {
        let (items, start) =
            rapids_in_operation_frames(&linked.items, i.from, &kin).map_err(bug)?;
        pathcraft_linking::keep_out::check_keep_outs(
            &items,
            start,
            i.keep_outs,
            c.tool.effective_diameter() / 2.0,
            i.clearance_pointer,
        )
        .map_err(fail)?;
    }
    let deg = kin
        .joints()
        .get(rotary)
        .and_then(|j| hinted(&linked.end.hint, &j.name))
        .ok_or_else(|| bug("the block's end names no angle of the rotary joint".to_owned()))?;
    let index = (deg, motion_at(&kin, rotary, deg).map_err(bug)?);
    Ok(Linked {
        index,
        items: linked.items,
        end: linked.end,
        chains: toolpath.chains.len(),
        tool_number: c.tool.number,
        diagnostics,
    })
}

/// The moves of `items` (a `Simultaneous` block from `from`) as straight moves of the linear
/// joints with the tool axis +Z: each end point in the operation frame of its own joint values
/// (module docs), for the keep-out check, which reads the rapids. Returns them and the start.
fn rapids_in_operation_frames(
    items: &[Item],
    from: &PosePoint,
    kin: &Chain,
) -> Result<(Vec<Item>, Vec3), String> {
    let turns = Turns::new(kin)?;
    let mut q = turns
        .start(from.pose, &from.hint)
        .map_err(|e| format!("the start pose: {e}"))?;
    let frame = |q: &Joints, p: Vec3| -> Result<Vec3, String> {
        pathcraft_kin::part_motion(kin, q)
            .map(|m| m.point(p))
            .map_err(|e| format!("{e:?}"))
    };
    let mut at = from.pose;
    let start = frame(&q, at.p)?;
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let Item::Move(mv) = item else { continue };
        let next = turns
            .step(at, &q, mv.to, &mv.hint, Path::from(mv.shape))
            .map_err(|e| format!("item {i}: {e}"))?;
        // A pose's point in the operation frame of its own joint values is the linear joints'
        // values there, and the box stands still in those coordinates at every angle.
        let to = Item::Move(Move {
            kind: mv.kind,
            shape: Shape::Line,
            to: Pose::new(frame(&next, mv.to.p)?, UnitVec3::Z),
            hint: Vec::new(),
        });
        out.push(to);
        q = next;
        at = mv.to;
    }
    Ok((out, start))
}

/// The joint hint of `joint` in `hint`, degrees.
pub(crate) fn hinted(hint: &[JointHint], joint: &str) -> Option<f64> {
    hint.iter().find(|h| h.joint == joint).map(|h| h.deg)
}
