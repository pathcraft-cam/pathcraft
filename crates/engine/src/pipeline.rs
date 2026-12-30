//! The job pipeline (architecture §9): strategy and linking into IR, the post into G-code, and
//! the oracle on the G-code. A program is written only when the oracle finds nothing of severity
//! `block` (golden rule 1); nothing here can skip the verification.

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::load::sibling;
use crate::plan_cache;
use crate::progress::Stage;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Iso3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::MoveKind;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Axis;
use pathcraft_job::Machine;
use pathcraft_linking::LinkParams;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::Context;
use pathcraft_strategy::SetupContext;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::material::Carried;
use pathcraft_strategy::material::Cut;
use pathcraft_strategy::material::InProcess;
use pathcraft_strategy::material::Position;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Serialize, JsonSchema)]
pub struct OpSummary {
    pub op: String,
    pub chains: usize,
    pub rapids: usize,
    pub feeds: usize,
    /// Length of all feed moves, mm.
    pub feed_length: f64,
    /// Length of all rapid moves, mm.
    pub rapid_length: f64,
}

/// One setup, generated and checked by `ir::validate`.
pub(crate) struct Generated {
    pub setup_index: usize,
    pub setup_id: String,
    pub program: Program,
    pub start: Pose,
    /// The setup's stock, WCS origin, safe_z and fixtures.
    pub context: SetupContext,
    /// Parts in the job frame, by id.
    pub parts: BTreeMap<String, PartGeom>,
    pub summaries: Vec<OpSummary>,
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) fn strategy_error(loaded: &Loaded, e: StrategyError) -> CommandError {
    if e.code == code::CANCELLED {
        return crate::cancelled();
    }
    let mut err = CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer));
    // The particulars as diagnostics: the curves as data, the place in the message only (its
    // frame is the caller's; `drawing_error` knows the workpiece frame's).
    err.diagnostics = e
        .details
        .iter()
        .map(|d| detail(d, d.message.clone(), None, None))
        .collect();
    err
}

/// A strategy error's detail as a diagnostic at its curves.
fn detail(
    d: &pathcraft_strategy::ErrorDetail,
    message: String,
    part: Option<&str>,
    at: Option<[f64; 3]>,
) -> Diagnostic {
    let severity = if d.code == code::SELECT_OUTER_CURVES {
        Severity::Info
    } else {
        Severity::Error
    };
    // An index past `u32` cannot occur: a drawing's curves are capped far below it at import.
    // Should one ever, it becomes the largest index, which names no curve, and is never cut
    // short to a wrong one.
    let curves = d
        .curves
        .iter()
        .map(|&c| u32::try_from(c).unwrap_or(u32::MAX))
        .collect();
    Diagnostic::new(
        severity,
        d.code,
        message,
        Some(Location::Curves {
            part: part.map(str::to_owned),
            curves,
            at,
        }),
    )
}

/// [`strategy_error`] for an error of operation `op` planned on its drawing in the workpiece
/// frame (`planar_in_workpiece` with `origin`): each detail's place becomes a point of the
/// workpiece frame at its curves, and the messages also give it where the drawing lies in the
/// job, which is where the drawing program shows it when the part is not moved (Y up, as an
/// SVG is read). A part the setup machines as nested instances has no one such place, so only
/// the workpiece frame's is given.
pub(crate) fn drawing_error(
    loaded: &Loaded,
    setup: usize,
    op: &pathcraft_job::Operation,
    parts: &BTreeMap<String, PartGeom>,
    origin: Vec3,
    e: StrategyError,
) -> CommandError {
    let job = &loaded.job;
    let id = op_part(job, op);
    let Some(PartGeom::Drawing { z, .. }) = id.and_then(|id| parts.get(id)) else {
        return strategy_error(loaded, e);
    };
    if e.details.is_empty() {
        return strategy_error(loaded, e);
    }
    let nested = job
        .setups
        .get(setup)
        .and_then(|s| s.nesting.as_ref())
        .is_some_and(|n| n.instances.iter().any(|i| Some(i.part.as_str()) == id));
    const UNMOVED: [[f64; 4]; 3] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let unmoved = job
        .parts
        .iter()
        .find(|p| Some(p.id.as_str()) == id)
        .is_some_and(|p| p.transform == UNMOVED);
    // The place of a detail as the messages give it beside the workpiece frame's.
    let elsewhere = |at: pathcraft_geom::Vec2| -> Option<String> {
        if nested {
            return None;
        }
        let p = pathcraft_geom::Vec2::new(at.x + origin.x, at.y + origin.y);
        Some(if unmoved {
            format!("{p} in the drawing (Y up)")
        } else {
            format!("{p} in the job's coordinates")
        })
    };
    let worded = |d: &pathcraft_strategy::ErrorDetail| -> String {
        match d.at.and_then(elsewhere) {
            Some(place) => format!("{} in the program's coordinates, {place}", d.message),
            None => d.message.clone(),
        }
    };
    let mut message = e.message.clone();
    if let Some(first) = e.details.first()
        && let Some(rest) = e.message.strip_prefix(&first.message)
    {
        message = format!("{}{rest}", worded(first));
    }
    let mut err = CommandError::new(e.code, message).at(loaded.locate(&e.pointer));
    err.diagnostics = e
        .details
        .iter()
        .map(|d| {
            let at = d.at.map(|p| [p.x, p.y, z - origin.z]);
            detail(d, worded(d), id, at)
        })
        .collect();
    err
}

pub(crate) fn setup_index(loaded: &Loaded, setup: Option<&str>) -> Result<usize, CommandError> {
    let job = &loaded.job;
    let at = || Location::Param {
        pointer: "/setup".into(),
    };
    match setup {
        Some(id) => job.setups.iter().position(|s| s.id == id).ok_or_else(|| {
            CommandError::new(code::UNKNOWN_REFERENCE, format!("no setup `{id}`")).at(at())
        }),
        None if job.setups.len() == 1 => Ok(0),
        None => Err(CommandError::new(
            code::INVALID_PARAMS,
            format!(
                "the job has {} setups; name one with `setup`",
                job.setups.len()
            ),
        )
        .at(at())),
    }
}

/// Imports every part of the job (a changed file is an error) in the job frame.
pub(crate) fn load_parts(
    ctx: &Ctx,
    loaded: &Loaded,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<BTreeMap<String, PartGeom>, CommandError> {
    load_parts_with_faces(ctx, loaded, diagnostics).map(|(parts, _)| parts)
}

/// The faces of a part and the SHA-256 of the file they count in (`crate::faces`).
pub(crate) type PartFaces = (Arc<crate::faces::Faces>, String);

/// A job's parts in the job frame, and each part's faces, by part id.
pub(crate) type PartsWithFaces = (BTreeMap<String, PartGeom>, BTreeMap<String, PartFaces>);

/// [`load_parts`], with each part's faces by its id.
pub(crate) fn load_parts_with_faces(
    ctx: &Ctx,
    loaded: &Loaded,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<PartsWithFaces, CommandError> {
    let mut parts = BTreeMap::new();
    let mut faces = BTreeMap::new();
    for (i, part) in loaded.job.parts.iter().enumerate() {
        ctx.checkpoint()?;
        let read = crate::load::load_part_with_faces(ctx, loaded, i, part, true)?;
        diagnostics.extend(read.diagnostics);
        parts.insert(part.id.clone(), read.geom);
        faces.insert(part.id.clone(), (read.faces, read.sha256));
    }
    Ok((parts, faces))
}

/// The largest `height` of part `id`'s vertices (job frame), for its exact top in a turned
/// operation frame (`Context::from_job_parts`); `None` for a drawing or an unknown part.
pub(crate) fn part_top_by(
    parts: &BTreeMap<String, PartGeom>,
    id: &str,
    height: &dyn Fn(Vec3) -> f64,
) -> Option<f64> {
    match parts.get(id)? {
        PartGeom::Solid(m) => m.vertices().iter().map(|&v| height(v)).reduce(f64::max),
        PartGeom::Drawing { .. } => None,
    }
}

/// The parts of setup `setup` as it machines them, in the job frame: every part of the job,
/// a part with instances in the setup as all of them, each on the stock (the cheap check,
/// first), their layout checked (`crate::nesting`).
pub(crate) fn setup_parts(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<BTreeMap<String, PartGeom>, CommandError> {
    let parts = load_parts(ctx, loaded, diagnostics)?;
    let placed =
        crate::nesting::placed_parts(loaded, setup, parts.clone(), crate::nesting::Stock::Holds)?;
    crate::nesting::check_stored(loaded, setup, &parts, &ctx.cancel, diagnostics)?;
    Ok(placed)
}

/// A setup's stock, WCS origin, safe_z and fixtures, which its operations share whichever head
/// they work with; a setup without operations is an error.
pub(crate) fn setup_context(
    loaded: &Loaded,
    machine: Option<&pathcraft_job::Machine>,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<SetupContext, CommandError> {
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    let has_ops = loaded
        .job
        .setups
        .get(setup)
        .is_some_and(|s| !s.operations.is_empty());
    if !has_ops {
        return Err(
            CommandError::new(code::INVALID_JOB, "the setup has no operations")
                .at(loaded.locate(&format!("/setups/{setup}/operations"))),
        );
    }
    pathcraft_strategy::setup_context_on(&loaded.job, machine, setup, &bbox)
        .map_err(|e| strategy_error(loaded, e))
}

/// A setup's stock and WCS origin, which need no operation (`view.scene`, M2b.10).
pub(crate) fn setup_frame(
    loaded: &Loaded,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<pathcraft_strategy::SetupFrame, CommandError> {
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    pathcraft_strategy::setup_frame(&loaded.job, setup, &bbox)
        .map_err(|e| strategy_error(loaded, e))
}

/// The program starts on the clearance surface above the WCS origin (architecture §4).
pub(crate) fn start_pose(first: &SetupContext) -> Pose {
    Pose::new(Vec3::new(0.0, 0.0, first.safe_z), UnitVec3::Z)
}

pub(crate) fn generate(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
) -> Result<Generated, CommandError> {
    // An inlay's links resolved into plain operations (D79, `crate::inlay`).
    let resolved = crate::inlay::resolve(ctx, loaded)?;
    let loaded = resolved.as_ref().unwrap_or(loaded);
    let job = &loaded.job;
    let mut diagnostics = Vec::new();
    let setup_index = setup_index(loaded, setup)?;
    // A plug's bounds and fit (an error stops its setup; the fit is an info).
    if let Some(inlays) = &loaded.inlays {
        diagnostics.extend(inlays.of_setup(setup_index)?);
    }
    let setup = job
        .setups
        .get(setup_index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let parts = setup_parts(ctx, loaded, setup_index, &mut diagnostics)?;
    let machine = job.resolve_machine(&ctx.machines);
    let first = setup_context(loaded, machine, setup_index, &parts)?;
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    let top_by = |id: &str, h: &dyn Fn(Vec3) -> f64| part_top_by(&parts, id, h);
    // A rotary setup's operations are planned and linked in their operation frames, under the
    // clearance cylinder's tangent height there, and written in the workpiece frame as Indexed
    // blocks with a reorientation between index positions (architecture §12.1). Rotary
    // workholding goes with a cylinder, table workholding with a plane; any other pairing is
    // refused, never linked as if its axis were +Z (rule 7).
    let (rotary_joint, clearance_pointer) = match (&setup.workholding, &setup.clearance) {
        (pathcraft_job::Workholding::Table, pathcraft_job::Clearance::Plane { .. }) => (
            None,
            format!("/setups/{setup_index}/clearance/plane/safe_z"),
        ),
        (
            pathcraft_job::Workholding::Rotary { joint, .. },
            pathcraft_job::Clearance::Cylinder { .. },
        ) => (
            Some(joint.as_str()),
            format!("/setups/{setup_index}/clearance/cylinder/safe_r"),
        ),
        (pathcraft_job::Workholding::Table, pathcraft_job::Clearance::Cylinder { .. })
        | (pathcraft_job::Workholding::Rotary { .. }, pathcraft_job::Clearance::Plane { .. }) => {
            return Err(CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!(
                    "setup `{}` pairs its workholding with the other kind of clearance surface: \
                     rotary workholding links on a cylinder, table workholding on a plane",
                    setup.id
                ),
            )
            .at(loaded.locate(&format!("/setups/{setup_index}/clearance"))));
        }
    };
    let rotary = rotary_joint.is_some();
    let spinup = job
        .resolve_machine(&ctx.machines)
        .map_or(0.0, |m| m.spindle.spinup_s);

    let feed_limits = job.resolve_machine(&ctx.machines).map(feed_limits);
    // The 3D parts in the workpiece frame, or an indexed operation's frame (by part and angle,
    // `frame_key`), moved once for every operation that machines them there.
    let mut solids: BTreeMap<String, Arc<Mesh>> = BTreeMap::new();

    let start = start_pose(&first);
    let mut at = start;
    let mut blocks = Vec::new();
    let mut summaries = Vec::new();
    let mut current_tool: Option<String> = None;
    // The speed and direction the spindle turns at, if it runs: an operation with the same tool,
    // speed and direction as the one before it keeps it running, with no restart and no
    // spin-up dwell. A tool change stops it (a new file starts with the spindle off).
    let mut spindle: Option<(f64, SpindleDir)> = None;
    // What the enabled operations before the current one cut, in order: the in-process
    // material each strategy that reads it gets (architecture §3), shared by them; kept only
    // when an operation of the setup reads it (a cut copies its plan's chains, which the plan
    // cache holds too).
    // Each cut with the frame it was planned in: an operation's material takes its own frame's
    // cuts off as they were made, and the other index positions' through the carried material
    // (architecture §12.1, D174).
    let mut cuts: Vec<(String, Arc<Cut>)> = Vec::new();
    // The index positions so far: each frame's motion, stock box and round stock, and what it
    // cut as the carried material reads it, kept while the frame's cuts stay the same.
    let mut frames: BTreeMap<String, Frame> = BTreeMap::new();
    let joint_axis = pathcraft_strategy::rotary_axis(job, machine, setup_index);
    let any_reads = setup
        .operations
        .iter()
        .any(|o| o.enabled && pathcraft_strategy::reads_material(&o.kind));
    // The plan keys of the enabled operations so far (`plan_cache`): the material's.
    let mut keys: Vec<plan_cache::Key> = Vec::new();
    // A laser setup's operations are planned, linked and armed by `laser` (one head per setup).
    let laser = crate::laser::is_laser_setup(setup);
    // The keep-outs that stay put while the part turns, the same in every operation frame.
    // A laser's rapids clear them too (D161).
    let fixed_keep_outs = crate::keep_outs::machine_keep_outs(loaded, machine, setup_index)?;
    // A setup that uses `retract: minimum` is linked with its keep-down rapids (M2h.16, D121),
    // which keep their clearance from every fixture, machine-frame ones and mounted units'
    // bodies included.
    let mut keep_down = if crate::keep_down::is_keep_down(setup) {
        Some(crate::keep_down::rapids(
            loaded,
            setup_index,
            &first,
            &fixed_keep_outs,
            &ctx.cancel,
            &mut diagnostics,
        )?)
    } else {
        if rotary && !laser && crate::keep_down::uses_minimum(setup) {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                pathcraft_linking::MINIMUM_RETRACTS,
                "minimum: this setup turns the part on a rotary axis, and keep-down rapids model \
                 the material and fixtures of a table setup only, so its operations retract \
                 fully between cuts as under `full`",
                Some(loaded.locate(&format!("/setups/{setup_index}/workholding"))),
            ));
        }
        None
    };
    // The index position the tool is at: the joint's angle and the motion from the workpiece
    // frame into its operation frame. The program starts at the angle 0.
    let mut index = (0.0, Iso3::IDENTITY);
    if laser {
        let l = crate::laser::blocks(
            ctx,
            loaded,
            setup_index,
            &parts,
            start,
            feed_limits.as_ref(),
            &fixed_keep_outs.iter().map(|k| k.bounds).collect::<Vec<_>>(),
            &mut diagnostics,
        )?;
        blocks = l.blocks;
        summaries = l.summaries;
    }
    // The progress report's count (`progress`): the enabled operations, then the post and the
    // verification.
    let enabled = setup.operations.iter().filter(|o| o.enabled).count();
    let steps = enabled.saturating_add(2);
    let mut k = 0usize;
    for (j, op) in setup.operations.iter().enumerate() {
        if laser {
            break;
        }
        if !op.enabled {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                "disabled",
                format!("operation {} is disabled", op.id),
                Some(Location::Op {
                    op_id: op.id.clone(),
                }),
            ));
            continue;
        }
        ctx.checkpoint()?;
        let name = if op.name.is_empty() {
            op.id.clone()
        } else {
            op.name.clone()
        };
        ctx.progress.stage(
            Stage::Plan {
                k: k.saturating_add(1),
                n: enabled,
                name: name.clone(),
            },
            k,
            steps,
        );
        k = k.saturating_add(1);
        // A tool axis that turns while it cuts (a wrapped or a simultaneous one): pose chains,
        // linked on the machine's chain into a `Simultaneous` block (`crate::turning`).
        if crate::turning::turns(&op.tool_axis) {
            let from = pathcraft_strategy::PosePoint {
                pose: at,
                hint: rotary_joint
                    .map(|joint| JointHint {
                        joint: joint.to_owned(),
                        deg: index.0,
                    })
                    .into_iter()
                    .collect(),
            };
            let t = crate::turning::link(
                &crate::turning::Input {
                    ctx,
                    loaded,
                    machine,
                    setup: setup_index,
                    op: j,
                    parts: &parts,
                    clearance_pointer: &clearance_pointer,
                    safe_r: first.safe_z,
                    from: &from,
                    feed_limits: feed_limits.as_ref(),
                    keep_outs: &fixed_keep_outs,
                },
                &mut solids,
            )?;
            diagnostics.extend(t.diagnostics);
            let mut items = head_items(
                op,
                t.tool_number,
                spinup,
                &mut current_tool,
                &mut spindle,
                None,
            );
            summaries.push(summarize(&op.id, t.chains, at, &t.items));
            items.extend(t.items);
            // The joint stands where the block left it: the next operation starts from that
            // angle, and an indexed one turns from it to its own.
            at = t.end.pose;
            index = t.index;
            blocks.push(Block {
                source: OpRef {
                    op_id: op.id.clone(),
                    region: None,
                },
                axis_mode: AxisMode::Simultaneous,
                items,
            });
            continue;
        }
        // Engraved text (D78): its font, read through the host, before the plan's key, which
        // names the font's bytes.
        let text_field = |field: &str| {
            loaded.locate(&format!(
                "/setups/{setup_index}/operations/{j}/geometry/text/{field}"
            ))
        };
        let text_at = text_field("font");
        let text = match &op.geometry.text {
            Some(t) => Some((t, crate::text::load(ctx, t, &text_at)?)),
            None => None,
        };
        let fail = |e: StrategyError| strategy_error(loaded, e);
        let mut c =
            Context::from_job_parts(job, machine, setup_index, j, &bbox, &top_by).map_err(fail)?;
        let motion =
            pathcraft_strategy::operation_motion(job, machine, setup_index, j).map_err(fail)?;
        // A diagnostic's place, from the operation frame the strategy planned in to the
        // workpiece frame (M2l.12); a place that is not finite is left out.
        let to_workpiece = motion.inverse();
        let in_workpiece = |at: Option<Vec3>| {
            at.map(|p| to_workpiece.point(p))
                .filter(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite())
                .map(|p| [p.x, p.y, p.z])
        };
        let frame = frame_key(&op.tool_axis);
        c.cancel = ctx.cancel.clone();
        c.feed_cap = feed_cap(job.resolve_machine(&ctx.machines), op);
        // A face selection names faces the part has (M2h.11), before anything is planned.
        // The strategy cuts by the faces' triangles (M2h.12), in the mesh's order, which the
        // workpiece frame keeps (`faces` module).
        c.faces = crate::faces::check_selection(ctx, loaded, setup_index, j, op)?.map(Arc::from);
        // Picked edges (D137): checked against the part's edges, which the strategy then reads
        // with its face runs (M2j.16).
        c.part_edges = crate::faces::check_edges(ctx, loaded, setup_index, j, op)?;
        // A thread on a 3D part's faces (D139): its target is checked before anything else,
        // so an error of the faces comes ahead of a strategy's refusal, and the strategy cuts it
        // as a drawing's circle (M5.54).
        c.thread_faces =
            crate::faces::check_thread_faces(ctx, loaded, setup_index, j, op, c.wcs_origin)?;
        // A face selection the strategy does not cut is refused before the solid is prepared,
        // so no error of the part's frame comes ahead of it.
        if let Some(e) =
            pathcraft_strategy::faces_refused(&op.kind, &op.geometry.select, &c.op_pointer)
        {
            return Err(fail(e));
        }
        let reads = pathcraft_strategy::reads_material(&op.kind);
        let part = op_part(job, op).and_then(|id| parts.get(id).map(|p| (id, p)));
        let key = op_key(
            loaded,
            setup,
            op,
            &c,
            &parts,
            &keys,
            text.as_ref().map(|(_, f)| f.sha256.as_str()),
        );
        // The 3D part an engraving is projected onto (M5.14): its surface is the strategy's
        // `solid` (its file is in the key, `op_key`).
        let onto = onto_part(op);
        // The text's layout runs whether or not its plan is kept, so its warnings are reported
        // on every run (the plan keeps only the strategy's). In the workpiece frame already:
        // `at` is a point of it.
        let text_curves = match &text {
            Some((t, f)) => {
                let (curves, notes) = crate::text::curves(f, t, &c.stock, &text_field)?;
                diagnostics.extend(notes);
                Some(curves)
            }
            None => None,
        };
        let plan = match ctx.session.plan_cache.get(&key) {
            Some(plan) => {
                ctx.progress.cached(&name);
                plan
            }
            None => {
                if let Some(curves) = text_curves {
                    c.planar = Some(curves);
                }
                if let Some((id, p)) = part {
                    c.planar = planar_in_workpiece(p, c.wcs_origin).map_err(|e| {
                        CommandError::new(
                            code::INVALID_JOB,
                            format!("the drawing in the workpiece frame: {e}"),
                        )
                        .at(loaded.locate(&format!("{}/geometry/part", c.op_pointer)))
                    })?;
                    // A profile on a 3D part reads its picked walls or its silhouette
                    // (M2j.5).
                    if let PartGeom::Solid(m) = p
                        && (op.kind.needs_solid()
                            || c.faces.is_some()
                            || c.part_edges.is_some()
                            || matches!(op.kind, pathcraft_job::OpKind::Profile(_)))
                    {
                        let at_frame = format!("{id}{frame}");
                        let solid = match solids.get(&at_frame) {
                            Some(s) => Arc::clone(s),
                            None => {
                                let s = Arc::new(
                                    solid_in_frame(m, c.wcs_origin, &motion).map_err(|e| {
                                        e.at(loaded
                                            .locate(&format!("{}/geometry/part", c.op_pointer)))
                                    })?,
                                );
                                solids.insert(at_frame, Arc::clone(&s));
                                s
                            }
                        };
                        c.solid = Some(solid);
                    }
                }
                if let Some(id) = onto {
                    let at = || loaded.locate(&format!("{}/kind/engrave/onto/part", c.op_pointer));
                    let Some(PartGeom::Solid(m)) = parts.get(id) else {
                        return Err(CommandError::new(
                            code::INVALID_JOB,
                            format!("part `{id}` is not a 3D part to engrave onto"),
                        )
                        .at(at()));
                    };
                    let at_frame = format!("{id}{frame}");
                    let solid = match solids.get(&at_frame) {
                        Some(s) => Arc::clone(s),
                        None => {
                            let s = Arc::new(
                                solid_in_frame(m, c.wcs_origin, &motion).map_err(|e| e.at(at()))?,
                            );
                            solids.insert(at_frame, Arc::clone(&s));
                            s
                        }
                    };
                    c.solid = Some(solid);
                }
                // Only an operation that reads the material gets it, so a plan of any other
                // is the same whatever came before it (its key leaves the material out).
                if reads {
                    let material = InProcess::new(
                        c.op_pointer.clone(),
                        c.stock,
                        cuts.iter()
                            .filter(|(f, _)| *f == frame)
                            .map(|(_, cut)| Arc::clone(cut))
                            .collect(),
                    );
                    // Round stock (D117): its round section where the material is read.
                    let material = match pathcraft_strategy::round_stock(
                        job,
                        setup_index,
                        c.wcs_origin,
                        &motion,
                    ) {
                        Some(r) => material.with_round(r),
                        None => material,
                    };
                    // What the other index positions cut (D174), in the frames' own order.
                    let mut others = Vec::new();
                    for (key, f) in frames.iter_mut().filter(|(key, _)| **key != frame) {
                        let theirs: Vec<Arc<Cut>> = cuts
                            .iter()
                            .filter(|(k, _)| k == key)
                            .map(|(_, cut)| Arc::clone(cut))
                            .collect();
                        if theirs.is_empty() {
                            continue;
                        }
                        let position = match &f.position {
                            Some((n, p)) if *n == theirs.len() => Arc::clone(p),
                            _ => {
                                let p = Arc::new(Position::new(f.motion, f.stock, f.round, theirs));
                                f.position = Some((p.cuts().len(), Arc::clone(&p)));
                                p
                            }
                        };
                        others.push(position);
                    }
                    c.material = Some(Arc::new(match joint_axis {
                        Some(axis) if !others.is_empty() => material.with_carried(Arc::new(
                            Carried::new(axis, motion, others).with_cancel(ctx.cancel.clone()),
                        )),
                        _ => material,
                    }));
                }
                #[cfg(test)]
                tests_hook::record(&op.id, &c);
                let plan = Arc::new(pathcraft_strategy::plan(&op.kind, &c).map_err(|e| {
                    drawing_error(loaded, setup_index, op, &parts, c.wcs_origin, e)
                })?);
                // A plan is kept only when it ran to its end before any cancel.
                ctx.checkpoint()?;
                ctx.session.plan_cache.insert(key, &plan);
                plan
            }
        };
        keys.push(key);
        for d in &plan.diagnostics {
            let severity = match d.severity {
                pathcraft_strategy::Severity::Warning => Severity::Warning,
                pathcraft_strategy::Severity::Info => Severity::Info,
            };
            diagnostics.push(Diagnostic::new(
                severity,
                d.code,
                d.message.clone(),
                Some(loaded.locate_at(&d.pointer, in_workpiece(d.at))),
            ));
        }
        let mut items = Vec::new();
        // Another index position: the joint turns alone on the clearance surface, so the tip
        // keeps its operation-frame place (the linear joint values) and lands at `to` in the
        // workpiece frame (D64). The turn follows the block's tool change, which comes first
        // in a program (`ir::validate`), and precedes its spindle start.
        let mut turn = None;
        if let Some(joint) = rotary_joint {
            let deg = index_angle(loaded, setup_index, j, op, joint)?;
            if deg != index.0 {
                let q = index.1.point(at.p);
                let back = motion.inverse();
                let axis = UnitVec3::new(back.vector(UnitVec3::Z.get())).ok_or_else(|| {
                    link_bug(&op.id, "the operation frame turns +Z to nothing".to_owned())
                })?;
                let to = back.point(q);
                turn = Some(Item::Reorient {
                    axis,
                    hint: vec![JointHint {
                        joint: joint.to_owned(),
                        deg,
                    }],
                    to,
                });
                at = Pose::new(to, axis);
                index = (deg, motion);
            }
        }
        // Linking works in the operation frame, where the tool axis is +Z.
        let along = UnitVec3::new(motion.vector(at.axis.get()));
        if !along.is_some_and(|a| a.approx_eq(UnitVec3::Z, 1e-9)) {
            return Err(link_bug(
                &op.id,
                format!(
                    "the tool axis {} is not +Z in the operation frame",
                    at.axis.get()
                ),
            ));
        }
        let from = Pose::new(motion.point(at.p), UnitVec3::Z);
        ctx.progress.stage(
            Stage::Link {
                k,
                n: enabled,
                name,
            },
            k.saturating_sub(1),
            steps,
        );
        let params = LinkParams {
            op_pointer: c.op_pointer.clone(),
            clearance_pointer: clearance_pointer.clone(),
            safe_z: c.safe_z,
            feeds: op.feeds,
            linking: op.linking.clone(),
            ramp_limit: c.tool.ramp_limit(),
            tool_radius: c.tool.effective_diameter() / 2.0,
        };
        let mut linked = match keep_down.as_mut() {
            Some(k) => {
                k.hold_end = crate::keep_down::holds_end(setup, j);
                pathcraft_linking::link_keep_down(&plan.toolpath, &params, from, k, &c.tool)
            }
            None => pathcraft_linking::link(&plan.toolpath, &params, from),
        }
        .map_err(fail)?;
        ctx.checkpoint()?;
        for d in &linked.diagnostics {
            let severity = match d.severity {
                pathcraft_strategy::Severity::Warning => Severity::Warning,
                pathcraft_strategy::Severity::Info => Severity::Info,
            };
            diagnostics.push(Diagnostic::new(
                severity,
                d.code,
                d.message.clone(),
                Some(loaded.locate_at(&d.pointer, in_workpiece(d.at))),
            ));
        }
        // The operation frame's axes are the machine's linear axes, so the feed limits apply as
        // they are.
        if let Some(limits) = &feed_limits {
            let lowered = pathcraft_linking::limit_feeds(&mut linked.items, from.p, limits);
            if let Some(d) = feed_limited_note(loaded, &c.op_pointer, &op.id, &lowered) {
                diagnostics.push(d);
            }
        }
        // No rapid enters a machine-frame fixture or a mounted rotary unit's body (D44); the
        // workpiece-frame fixtures are the oracle's.
        pathcraft_linking::keep_out::check_keep_outs(
            &linked.items,
            from.p,
            &fixed_keep_outs,
            params.tool_radius,
            &clearance_pointer,
        )
        .map_err(fail)?;
        items.extend(head_items(
            op,
            c.tool.number,
            spinup,
            &mut current_tool,
            &mut spindle,
            turn,
        ));
        summaries.push(summarize(
            &op.id,
            plan.toolpath.chains.len(),
            from,
            &linked.items,
        ));
        // Back into the workpiece frame, which the IR is written in.
        if motion == Iso3::IDENTITY {
            items.extend(linked.items);
            at = linked.end;
        } else {
            let back = motion.inverse();
            let in_frame = Program {
                setup: setup.id.clone(),
                blocks: vec![Block {
                    source: OpRef {
                        op_id: op.id.clone(),
                        region: None,
                    },
                    axis_mode: AxisMode::Indexed,
                    items: linked.items,
                }],
            };
            let moved = in_frame
                .moved(&back, UnitVec3::Z)
                .map_err(|e| link_bug(&op.id, e.to_string()))?;
            items.extend(moved.blocks.into_iter().flat_map(|b| b.items));
            at = Pose::new(back.point(linked.end.p), index_axis(&back, &op.id)?);
        }
        if any_reads {
            if rotary && !frames.contains_key(&frame) {
                frames.insert(
                    frame.clone(),
                    Frame {
                        motion,
                        stock: c.stock,
                        round: pathcraft_strategy::round_stock(
                            job,
                            setup_index,
                            c.wcs_origin,
                            &motion,
                        ),
                        position: None,
                    },
                );
            }
            cuts.push((
                frame,
                Arc::new(Cut {
                    op_pointer: c.op_pointer.clone(),
                    tool: c.tool.clone(),
                    toolpath: plan.toolpath.clone(),
                }),
            ));
        }
        blocks.push(Block {
            source: OpRef {
                op_id: op.id.clone(),
                region: None,
            },
            axis_mode: if rotary {
                AxisMode::Indexed
            } else {
                AxisMode::Fixed
            },
            items,
        });
    }
    // A laser block disarms its laser itself; a spindle program ends with the spindle off.
    if let Some(last) = blocks.last_mut()
        && !laser
    {
        last.items.push(Item::Spindle {
            rpm: 0.0,
            dir: SpindleDir::Off,
        });
    }
    let program = Program {
        setup: setup.id.clone(),
        blocks,
    };
    validate_program(&program, start, machine, setup)?;
    Ok(Generated {
        setup_index,
        setup_id: setup.id.clone(),
        program,
        start,
        context: first,
        parts,
        summaries,
        diagnostics,
    })
}

/// What an operation's block starts with: the tool change when its tool is not the one in the
/// spindle (which stops it), the turn to its index position, and the spindle start with the
/// spin-up dwell unless it already runs at the operation's speed and direction.
fn head_items(
    op: &pathcraft_job::Operation,
    number: u32,
    spinup: f64,
    current_tool: &mut Option<String>,
    spindle: &mut Option<(f64, SpindleDir)>,
    turn: Option<Item>,
) -> Vec<Item> {
    let mut items = Vec::new();
    if current_tool.as_deref() != Some(op.tool.as_str()) {
        items.push(Item::ToolChange {
            tool: op.tool.clone(),
            number,
        });
        *current_tool = Some(op.tool.clone());
        *spindle = None;
    }
    items.extend(turn);
    let want = crate::keep_down::spindle(op);
    if *spindle != Some(want) {
        items.push(Item::Spindle {
            rpm: want.0,
            dir: want.1,
        });
        if spinup > 0.0 {
            items.push(Item::Dwell { seconds: spinup });
        }
        *spindle = Some(want);
    }
    items
}

/// A generated program's IR checks (architecture §4): hints name the machine's rotary joints,
/// and a program with a `Simultaneous` block is judged on the setup's kinematic chain
/// (`ir::validate_on_chain`), the only check that judges such a block in full (invariant 2);
/// without a machine to give the chain it is `unsupported_axis_mode`. A failure is a PathCraft
/// bug (`invalid_toolpath`), with the IR's errors as diagnostics.
pub(crate) fn validate_program(
    program: &Program,
    start: Pose,
    machine: Option<&Machine>,
    setup: &pathcraft_job::Setup,
) -> Result<(), CommandError> {
    let simultaneous = program
        .blocks
        .iter()
        .any(|b| b.axis_mode == AxisMode::Simultaneous);
    let result = match (simultaneous, machine) {
        (true, Some(m)) => {
            let origin = m.wcs_hint.get(&setup.wcs.register).copied();
            let chain = m.setup_chain(&setup.workholding, origin).map_err(|e| {
                CommandError::new(
                    code::INVALID_JOB,
                    format!("the machine's kinematic chain: {e}"),
                )
            })?;
            pathcraft_ir::validate_on_chain(program, start, &chain)
        }
        (true, None) => {
            return Err(CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                "a toolpath whose tool axis turns on its moves (a Simultaneous block) is checked \
                 on the machine's kinematic chain, and the job names no machine",
            ));
        }
        (false, _) => {
            // Hints name the machine's rotary joints.
            let joints: Vec<&str> = machine
                .map(|m| {
                    m.axes
                        .iter()
                        .filter_map(|a| match a {
                            Axis::Rotary { name, .. } => Some(name.as_str()),
                            Axis::Linear { .. } => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            pathcraft_ir::validate_with_joints(program, start, &joints)
        }
    };
    result.map_err(|errs| {
        let mut e = CommandError::new(
            code::INVALID_TOOLPATH,
            "the generated toolpath breaks an IR invariant (a PathCraft bug)",
        );
        e.diagnostics = errs
            .iter()
            .map(|x| {
                Diagnostic::new(
                    Severity::Error,
                    x.code,
                    x.to_string(),
                    Some(Location::Op {
                        op_id: x.op_id.clone(),
                    }),
                )
            })
            .collect();
        e
    })
}

/// The angle (degrees) operation `j` of setup `setup` sets the rotary workholding's `joint` to:
/// 0 for the fixed +Z axis, the indexed angle otherwise (`operation_motion` resolved its frame
/// from the same value). A wrapped or simultaneous axis stands at no one angle (`crate::turning`
/// links it) and is `unsupported_axis_mode` here (rule 7).
fn index_angle(
    loaded: &Loaded,
    setup: usize,
    j: usize,
    op: &pathcraft_job::Operation,
    joint: &str,
) -> Result<f64, CommandError> {
    let at = || loaded.locate(&format!("/setups/{setup}/operations/{j}/tool_axis"));
    match &op.tool_axis {
        pathcraft_job::ToolAxis::Fixed(_) => Ok(0.0),
        pathcraft_job::ToolAxis::Indexed { joints } => {
            joints.get(joint).copied().ok_or_else(|| {
                CommandError::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    format!("an indexed operation gives the angle of `{joint}`, and only it"),
                )
                .at(at())
            })
        }
        pathcraft_job::ToolAxis::Wrapped { .. } | pathcraft_job::ToolAxis::Simultaneous { .. } => {
            Err(CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                "only fixed and indexed tool axes are linked at one angle of the rotary joint",
            )
            .at(at()))
        }
    }
}

/// The tool axis +Z of an operation frame in the workpiece frame (`back` the motion out of it).
fn index_axis(back: &Iso3, op_id: &str) -> Result<UnitVec3, CommandError> {
    UnitVec3::new(back.vector(UnitVec3::Z.get()))
        .ok_or_else(|| link_bug(op_id, "the operation frame turns +Z to nothing".to_owned()))
}

/// A frame change during linking that cannot happen with a valid motion: a PathCraft bug.
fn link_bug(op_id: &str, message: String) -> CommandError {
    CommandError::new(
        code::INVALID_TOOLPATH,
        format!("linking in the operation frame: {message} (a PathCraft bug)"),
    )
    .at(Location::Op {
        op_id: op_id.to_owned(),
    })
}

/// The highest factor on `op`'s cut feed at which `machine` runs a cutting move: its `max_cut`
/// over the cut feed (`pathcraft_strategy::Context::feed_cap`). `None` for an operation whose
/// strategy does not read it (`pathcraft_strategy::reads_feed_cap`), so that its plan is kept
/// across an edit of the feeds; without a machine; or for a cut feed that gives no finite
/// positive factor.
pub(crate) fn feed_cap(machine: Option<&Machine>, op: &pathcraft_job::Operation) -> Option<f64> {
    if !pathcraft_strategy::reads_feed_cap(&op.kind) {
        return None;
    }
    let cap = machine?.feeds.max_cut / op.feeds.cut;
    (cap.is_finite() && cap > 0.0).then_some(cap)
}

/// The machine's feed limits in the workpiece frame: its linear axes (v1 has no rotated
/// workpiece frame, so their directions are the machine's), `max_plunge` and `max_cut`, and
/// the feed resolution of its dialect's post (a feed lowered to a limit is one it writes
/// exactly).
fn feed_limits(m: &Machine) -> pathcraft_linking::FeedLimits {
    pathcraft_linking::FeedLimits {
        axes: m
            .axes
            .iter()
            .filter_map(|a| match a {
                Axis::Linear {
                    name,
                    dir,
                    max_feed,
                    ..
                } => Some((name.clone(), Vec3::new(dir[0], dir[1], dir[2]), *max_feed)),
                Axis::Rotary { .. } => None,
            })
            .collect(),
        max_plunge: m.feeds.max_plunge,
        max_cut: m.feeds.max_cut,
        feed_steps: pathcraft_post::dialects::by_id(&m.controller.dialect).map_or(1.0, |d| match d
            .units
        {
            pathcraft_post::dialects::Units::Mm => pow10(d.decimals.feed_mm),
            pathcraft_post::dialects::Units::Inch => pow10(d.decimals.feed_inch) / 25.4,
        }),
    }
}

/// 10 to the `n` (at most 9; `f64::powi` is not used for output, architecture §10).
fn pow10(n: usize) -> f64 {
    (0..n.min(9)).fold(1.0, |a, _| a * 10.0)
}

/// The info that linking lowered feeds to the machine's limits (golden rule 2: nothing is
/// changed without a diagnostic), `None` when it lowered none.
pub(crate) fn feed_limited_note(
    loaded: &Loaded,
    op_pointer: &str,
    op_id: &str,
    l: &pathcraft_linking::Limited,
) -> Option<Diagnostic> {
    let (slowest, asked) = l.slowest?;
    let r = |x: f64| (x * 10.0).round() / 10.0;
    let first = l.first.map_or_else(String::new, |p| {
        format!(
            "; the first ends at ({}, {}, {})",
            r3(p.x),
            r3(p.y),
            r3(p.z)
        )
    });
    Some(Diagnostic::new(
        Severity::Info,
        code::FEED_LIMITED,
        format!(
            "operation {op_id}: {} moves run slower than their programmed feed to stay within \
             the machine's limits ({}), the slowest at F{} instead of F{}{first}",
            l.moves,
            l.by.join(", "),
            r(slowest),
            r(asked)
        ),
        Some(loaded.locate(&format!("{op_pointer}/feeds"))),
    ))
}

/// `x` rounded to 0.001 (for messages).
fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// One index position of a rotary setup, for the material carried from it (D174): the motion
/// into its operation frame, the stock's box and round stock there, and its cuts as a
/// [`Position`] with their count, shared by the operations that read it until it cuts again.
struct Frame {
    motion: Iso3,
    stock: Aabb3,
    round: Option<pathcraft_strategy::material::Round>,
    position: Option<(usize, Arc<Position>)>,
}

/// Which frame an operation is planned in, for the solids it shares and the material it reads:
/// empty for the workpiece frame, `@A=90` for an indexed operation at A = 90°, `@wrapped:A` and
/// `@simultaneous:radial` for the axes that turn as they cut.
fn frame_key(axis: &pathcraft_job::ToolAxis) -> String {
    match axis {
        pathcraft_job::ToolAxis::Fixed(_) => String::new(),
        pathcraft_job::ToolAxis::Indexed { joints } => {
            joints.iter().map(|(j, d)| format!("@{j}={d}")).collect()
        }
        // No single frame (`operation_motion` refuses them); a key of their own, never the
        // workpiece frame's.
        pathcraft_job::ToolAxis::Wrapped { joint, .. } => format!("@wrapped:{joint}"),
        pathcraft_job::ToolAxis::Simultaneous { policy } => format!("@simultaneous:{policy}"),
    }
}

/// A 3D part (in the job frame) moved into the frame `motion` turns the workpiece frame into
/// (an indexed operation's operation frame, M6.11; the identity for the workpiece frame).
pub(crate) fn solid_in_frame(
    m: &Mesh,
    origin: Vec3,
    motion: &pathcraft_geom::Iso3,
) -> Result<Mesh, CommandError> {
    if *motion == pathcraft_geom::Iso3::IDENTITY {
        return solid_in_workpiece(m, origin);
    }
    Mesh::new(
        m.vertices()
            .iter()
            .map(|&v| motion.point(v - origin))
            .collect(),
        m.triangles().to_vec(),
    )
    .map_err(|e| {
        CommandError::new(
            code::IMPORT_FAILED,
            format!("part in the operation frame: {e}"),
        )
    })
}

/// A 3D part (in the job frame) moved into the workpiece frame: minus the WCS origin (v1 has no
/// rotated workpiece frame).
pub(crate) fn solid_in_workpiece(m: &Mesh, origin: Vec3) -> Result<Mesh, CommandError> {
    Mesh::new(
        m.vertices().iter().map(|&v| v - origin).collect(),
        m.triangles().to_vec(),
    )
    .map_err(|e| CommandError::new(code::IMPORT_FAILED, format!("part in the WCS: {e}")))
}

/// The scallop an operation declares (oracle.md §3, `scallop_max`): the cusp its passes leave
/// where they are closest, in closed form. A raster's on a flat floor at its stepover s (a
/// ball R: `R − √(R² − (s/2)²)`; a bull-nose: its corner's, where the flats do not overlap; a
/// flat end mill: none), a waterline's on a vertical wall at its step-down (a ball's; the
/// straight side of a flat or bull-nose end mill leaves none). Slopes leave more (the effective
/// stepover `s / cos θ`), which the coverage metric shows. Other operations declare none.
pub(crate) fn declared_scallop(op: &pathcraft_job::Operation, tool: &pathcraft_tool::Tool) -> f64 {
    let cutter = tool.effective_cutter();
    let big_r = cutter.diameter() / 2.0;
    let cusp = |r: f64, s: f64| {
        let half = s / 2.0;
        if half <= 0.0 {
            0.0
        } else if half >= r {
            r
        } else {
            r - (r * r - half * half).sqrt()
        }
    };
    match &op.kind {
        pathcraft_job::OpKind::Dropcutter(d) => match cutter {
            pathcraft_tool::Cutter::Ball { .. } => cusp(big_r, d.stepover),
            pathcraft_tool::Cutter::Bull { r, .. } => {
                // The flats of neighbouring passes overlap up to 2 (R − r); beyond, the corners
                // meet as two circles of radius r.
                cusp(r, d.stepover - 2.0 * (big_r - r))
            }
            pathcraft_tool::Cutter::Flat { .. } => 0.0,
            // Refused before planning (`pathcraft_job::cutter_problem`): nothing to declare.
            pathcraft_tool::Cutter::Vbit { .. }
            | pathcraft_tool::Cutter::Chamfer { .. }
            | pathcraft_tool::Cutter::Engraver { .. }
            | pathcraft_tool::Cutter::ThreadMill { .. }
            | pathcraft_tool::Cutter::Drill { .. } => 0.0,
        },
        pathcraft_job::OpKind::Waterline(_) => match cutter {
            pathcraft_tool::Cutter::Ball { .. } => {
                let step = op
                    .heights
                    .step_down
                    .unwrap_or(pathcraft_strategy::facing::DEFAULT_STEP_DOWN * cutter.diameter());
                cusp(big_r, step)
            }
            pathcraft_tool::Cutter::Bull { .. } | pathcraft_tool::Cutter::Flat { .. } => 0.0,
            pathcraft_tool::Cutter::Vbit { .. }
            | pathcraft_tool::Cutter::Chamfer { .. }
            | pathcraft_tool::Cutter::Engraver { .. }
            | pathcraft_tool::Cutter::ThreadMill { .. }
            | pathcraft_tool::Cutter::Drill { .. } => 0.0,
        },
        _ => 0.0,
    }
}

/// The length of a move from `from`: straight, or along its arc or helix (a start and end that
/// coincide in the arc plane are a full turn, as the post writes them).
fn move_length(from: Vec3, m: &pathcraft_ir::Move) -> f64 {
    match m.shape {
        pathcraft_ir::Shape::Line => (m.to.p - from).length(),
        pathcraft_ir::Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            let n = normal.get();
            let flat = |v: Vec3| v - n * v.dot(n);
            let (u, e) = (flat(from - center), flat(m.to.p - center));
            let r = u.length();
            let tau = 2.0 * pathcraft_geom::m::PI;
            let a = pathcraft_geom::m::atan2(n.dot(u.cross(e)), u.dot(e));
            let sweep = if (e - u).length() <= 1e-9 {
                tau
            } else {
                let s = (if ccw { a } else { -a }).rem_euclid(tau);
                if s <= 0.0 { tau } else { s }
            } + f64::from(turns) * tau;
            let along = sweep * r;
            let h = (m.to.p - from).dot(n);
            (along * along + h * h).sqrt()
        }
    }
}

pub(crate) fn summarize(op: &str, chains: usize, from: Pose, items: &[Item]) -> OpSummary {
    let mut s = OpSummary {
        op: op.to_owned(),
        chains,
        rapids: 0,
        feeds: 0,
        feed_length: 0.0,
        rapid_length: 0.0,
    };
    let mut at = from.p;
    for item in items {
        if let Item::Move(m) = item {
            let len = move_length(at, m);
            match m.kind {
                MoveKind::Rapid => {
                    s.rapids += 1;
                    s.rapid_length += len;
                }
                MoveKind::Feed { .. } | MoveKind::Beam { .. } => {
                    s.feeds += 1;
                    s.feed_length += len;
                }
            }
            at = m.to.p;
        }
    }
    s
}

pub(crate) fn machine<'a>(ctx: &'a Ctx, loaded: &'a Loaded) -> Result<&'a Machine, CommandError> {
    loaded.job.resolve_machine(&ctx.machines).ok_or_else(|| {
        CommandError::new(
            code::UNKNOWN_REFERENCE,
            "the job's machine is not in the machine library",
        )
        .at(loaded.locate("/machine"))
    })
}

/// The posted files of a setup, with the dialect they were written for (the engine's tests;
/// the commands use [`post_mapped`]).
#[cfg(test)]
pub(crate) fn post(
    loaded: &Loaded,
    machine: &Machine,
    g: &Generated,
) -> Result<(Vec<pathcraft_post::PostedFile>, pathcraft_post::Dialect), CommandError> {
    post_mapped(loaded, machine, g).map(|(p, d)| (p.files, d))
}

/// [`post`] with the lines each IR item wrote.
pub(crate) fn post_mapped(
    loaded: &Loaded,
    machine: &Machine,
    g: &Generated,
) -> Result<(pathcraft_post::Posted, pathcraft_post::Dialect), CommandError> {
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
    post_with(loaded, machine, g, dialect)
}

/// [`post_mapped`] with `dialect` in place of the machine's (the commands post with the
/// machine's own; a test posts with a copy that writes what no dialect is verified for yet).
pub(crate) fn post_with(
    loaded: &Loaded,
    machine: &Machine,
    g: &Generated,
    dialect: pathcraft_post::Dialect,
) -> Result<(pathcraft_post::Posted, pathcraft_post::Dialect), CommandError> {
    let setup = loaded
        .job
        .setups
        .get(g.setup_index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let tool_names: BTreeMap<u32, String> = loaded
        .job
        .tools
        .iter()
        .map(|t| (t.tool.number, t.tool.name.clone()))
        .collect();
    let posted = pathcraft_post::post_mapped(&pathcraft_post::PostInput {
        program: &g.program,
        start: g.start,
        safe_z: g.context.safe_z,
        machine,
        workholding: &setup.workholding,
        dialect: &dialect,
        wcs: setup.wcs.register,
        job_name: &loaded.job.meta.name,
        tool_names: &tool_names,
        keep_down: crate::keep_down::is_keep_down(setup),
    })
    .map_err(|e| {
        let mut err = CommandError::new(e.code, e.to_string());
        if let Some(op) = e.op_id {
            err = err.at(Location::Op { op_id: op });
        } else if let pathcraft_job::Workholding::Rotary { .. } = setup.workholding {
            // What the post refuses for the setup as a whole (a dialect without verified rotary
            // words, a machine whose chain it cannot drive) comes from turning the part.
            err = err.at(loaded.locate(&format!("/setups/{}/workholding/rotary", g.setup_index)));
        }
        err
    })?;
    Ok((posted, dialect))
}

/// The plan key of operation `op` of `setup` in its context `c` (`plan_cache::key`): its part
/// as the job states it, when it has one, and `earlier`, the keys of the enabled operations
/// before it, when it reads the in-process material. [`generate`] and [`plan_states`] both key
/// by it, so what one reports held is what the other takes.
fn op_key(
    loaded: &Loaded,
    setup: &pathcraft_job::Setup,
    op: &pathcraft_job::Operation,
    c: &Context,
    parts: &BTreeMap<String, PartGeom>,
    earlier: &[plan_cache::Key],
    font: Option<&str>,
) -> plan_cache::Key {
    let job = &loaded.job;
    let reads = pathcraft_strategy::reads_material(&op.kind);
    let source_of = |id: &str| {
        Some(id)
            .filter(|id| parts.contains_key(*id))
            .and_then(|id| job.parts.iter().find(|p| p.id == id))
            .map(|p| (sibling(loaded.path.as_deref(), &p.source.path), p))
    };
    let source = op_part(job, op).and_then(source_of);
    // The part an engraving is projected onto (M5.14), as the operation's own.
    let onto = onto_part(op).and_then(source_of);
    plan_cache::key(
        &op.kind,
        c,
        source
            .as_ref()
            .map(|(path, part)| part_source(setup, path, part))
            .as_ref(),
        onto.as_ref()
            .map(|(path, part)| part_source(setup, path, part))
            .as_ref(),
        reads.then_some(earlier),
        op.geometry.text.as_ref().map(|t| (t, font)),
    )
}

/// The part an engraving is projected onto (`kind.engrave.onto`, M5.14), if any.
fn onto_part(op: &pathcraft_job::Operation) -> Option<&str> {
    op.kind.onto().map(|(part, _)| part)
}

/// Part `part` at `path` as a plan's key names it, with its instances' placements in `setup`.
fn part_source<'a>(
    setup: &pathcraft_job::Setup,
    path: &'a str,
    part: &'a pathcraft_job::Part,
) -> plan_cache::PartSource<'a> {
    plan_cache::PartSource {
        path,
        part,
        placements: setup
            .instances_of(&part.id)
            .map(|(_, i)| i.placement)
            .collect(),
    }
}

/// Whether the session holds the plan of each operation of setup `setup` (M2g.3, the owner's
/// review 4): the setup's id and, per operation in run order, its id and its state. Keyed as
/// [`generate`] keys them, so an operation reported held is not planned again by the next
/// calculation, and only the rest are. Imports the parts as `generate` does (from the session's
/// part cache when they did not change); plans nothing.
pub(crate) fn plan_states(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
) -> Result<(String, Vec<(String, PlanState)>), CommandError> {
    let resolved = crate::inlay::resolve(ctx, loaded)?;
    let loaded = resolved.as_ref().unwrap_or(loaded);
    let job = &loaded.job;
    let mut diagnostics = Vec::new();
    let setup_index = setup_index(loaded, setup)?;
    let setup = job
        .setups
        .get(setup_index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let parts = setup_parts(ctx, loaded, setup_index, &mut diagnostics)?;
    let machine = job.resolve_machine(&ctx.machines);
    setup_context(loaded, machine, setup_index, &parts)?;
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    let top_by = |id: &str, h: &dyn Fn(Vec3) -> f64| part_top_by(&parts, id, h);
    let mut keys = Vec::new();
    let mut out = Vec::with_capacity(setup.operations.len());
    for (j, op) in setup.operations.iter().enumerate() {
        if !op.enabled {
            out.push((op.id.clone(), PlanState::Disabled));
            continue;
        }
        ctx.checkpoint()?;
        // A laser plan is not kept in the plan cache (`laser`): it is planned every time.
        if op.kind.head() == pathcraft_job::Head::Laser {
            out.push((op.id.clone(), PlanState::ToPlan));
            continue;
        }
        let mut c = Context::from_job_parts(job, machine, setup_index, j, &bbox, &top_by)
            .map_err(|e| strategy_error(loaded, e))?;
        c.feed_cap = feed_cap(machine, op);
        // Engraved text's font as `generate` keys it; one that does not read keys as none, so
        // the operation shows to plan and the calculation reports why.
        let font = op.geometry.text.as_ref().and_then(|t| {
            crate::text::load(
                ctx,
                t,
                &Location::Job {
                    pointer: String::new(),
                    at: None,
                },
            )
            .ok()
            .map(|f| f.sha256)
        });
        let key = op_key(loaded, setup, op, &c, &parts, &keys, font.as_deref());
        let state = if ctx.session.plan_cache.holds(&key) {
            PlanState::Held
        } else {
            PlanState::ToPlan
        };
        out.push((op.id.clone(), state));
        keys.push(key);
    }
    Ok((setup.id.clone(), out))
}

/// Whether the session holds an operation's plan ([`plan_states`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    /// The session holds its plan: the next calculation takes it.
    Held,
    /// The next calculation plans it: it never was, or something its strategy reads changed.
    ToPlan,
    /// Switched off (`enabled: false`): not planned.
    Disabled,
}

/// The id of an operation's part: its own, or the job's only part (as `Context::from_job`).
pub(crate) fn op_part<'a>(
    job: &'a pathcraft_job::Job,
    op: &'a pathcraft_job::Operation,
) -> Option<&'a str> {
    job.operation_part(op)
}

/// A drawing's curves moved into the workpiece frame (XY by minus the WCS origin); `None` for a
/// solid.
pub(crate) fn planar_in_workpiece(
    part: &PartGeom,
    origin: Vec3,
) -> Result<Option<Vec<pathcraft_geom::Polyline>>, pathcraft_geom::GeomError> {
    let PartGeom::Drawing { curves, .. } = part else {
        return Ok(None);
    };
    let d = pathcraft_geom::Vec2::new(-origin.x, -origin.y);
    curves
        .iter()
        .map(|c| c.translated(d))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// The finished shape the oracle judges a setup against, in the WCS (D30): the setup's
/// `verify_part`; else the operations' one 3D part; else, when every operation works on a
/// drawing, the part derived from them (`derive`). The note says which, and the id is the job
/// part's when the shape is one.
fn verification_part(
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<(Mesh, Diagnostic, Option<String>), CommandError> {
    let job = &loaded.job;
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let at = |field: &str| loaded.locate(&format!("/setups/{setup}{field}"));
    let note =
        |message: String| Diagnostic::new(Severity::Info, code::VERIFY_PART, message, Some(at("")));
    let solid = |id: &str| -> Result<Mesh, CommandError> {
        match parts.get(id) {
            Some(PartGeom::Solid(m)) => solid_in_workpiece(m, context.wcs_origin),
            Some(PartGeom::Drawing { .. }) => Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "part `{id}` is a 2D drawing; `verify_part` names a 3D part (STL, STEP or 3MF)"
                ),
            )
            .at(at("/verify_part"))),
            None => Err(CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!("no geometry for part `{id}`"),
            )),
        }
    };
    if let Some(id) = &s.verify_part {
        return Ok((
            solid(id)?,
            note(format!("verified against `verify_part` `{id}`")),
            Some(id.clone()),
        ));
    }
    let mut ids: Vec<&str> = s
        .operations
        .iter()
        .filter_map(|o| op_part(job, o))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    // Engraved text has no part (`Job::operation_part`), and the reference derives none for an
    // engraving (D75): a setup whose operations name no part but engrave text says so.
    if ids.is_empty()
        && let Some((j, op)) = s
            .operations
            .iter()
            .enumerate()
            .find(|(_, o)| o.enabled && o.geometry.text.is_some())
    {
        return Err(CommandError::new(
            code::UNSUPPORTED,
            format!(
                "operation `{}` engraves text, and no part to verify engraved text against can \
                 be derived; set the setup's `verify_part` to an STL, STEP or 3MF model of the \
                 engraved shape. Without a part to verify against no G-code is written",
                op.id
            ),
        )
        .at(at(&format!("/operations/{j}/geometry/text"))));
    }
    let drawing = |id: &&str| matches!(parts.get(*id), Some(PartGeom::Drawing { .. }));
    match ids.as_slice() {
        [one] if !drawing(one) => Ok((
            solid(one)?,
            note(format!("verified against part `{one}`")),
            Some((*one).to_owned()),
        )),
        list if !list.is_empty() && list.iter().all(drawing) => {
            // A setup whose drawings are wrapped onto the cylinder (M7.7, D69): the cylinder
            // minus what the wrapped operations remove, the reference's own reading of the wrap
            // (D33). What it does not model (an operation that is not wrapped among them, an
            // engraving, overlapping removals) is its `unsupported`, at its pointer.
            if wraps(s) {
                if let Some((code, field, message)) = wrapped_part_refusal(s) {
                    return Err(CommandError::new(code, message).at(at(&field)));
                }
                let drawings = drawings(parts, context.wcs_origin)?;
                let view = |id: &str| -> Option<pathcraft_reference::PartView> {
                    Some(pathcraft_reference::PartView {
                        curves: Some(drawings.get(id)?.as_slice()),
                        top: 0.0,
                        solid: None,
                    })
                };
                let mesh = pathcraft_reference::wrap::wrapped_part(job, setup, machine, &view)
                    .map_err(|e| {
                        CommandError::new(
                            e.code,
                            format!(
                                "cannot derive the part to verify the wrapped operations \
                                 against: {}; set the setup's `verify_part` to an STL, STEP or \
                                 3MF model of the finished shape. Without a part to verify \
                                 against no G-code is written",
                                e.message
                            ),
                        )
                        .at(loaded.locate(&e.pointer))
                    })?;
                let n = mesh.triangle_count();
                return Ok((
                    mesh,
                    note(format!(
                        "verified against the cylinder less what the wrapped operations remove \
                         ({n} triangles); `verify_part` with a model of the finished shape \
                         checks more"
                    )),
                    None,
                ));
            }
            if let Some((field, message)) = derived_part_refusal(s) {
                return Err(CommandError::new(code::UNSUPPORTED, message).at(at(&field)));
            }
            let cuts = setup_cuts(loaded, setup, context, parts)?;
            let mesh = pathcraft_reference::derive::derived_part(context.stock, &cuts).map_err(|e| {
                CommandError::new(
                    code::UNSUPPORTED,
                    format!(
                        "cannot derive the part to verify against: {e}; set the setup's `verify_part` to an STL, STEP or 3MF model of the finished shape"
                    ),
                )
                .at(at("/verify_part"))
            })?;
            let n = mesh.triangle_count();
            Ok((
                mesh,
                note(format!(
                    "verified against a part derived from the drawing and the operations ({n} triangles); `verify_part` with a model of the finished shape checks more"
                )),
                None,
            ))
        }
        _ => Err(CommandError::new(
            code::UNSUPPORTED,
            "verification needs one finished shape per setup: the operations work on several parts or mix 3D parts and drawings; name it with `verify_part`",
        )
        .at(at(""))),
    }
}

/// Whether an enabled operation of the setup is wrapped onto its cylinder.
fn wraps(s: &pathcraft_job::Setup) -> bool {
    s.operations
        .iter()
        .any(|o| o.enabled && matches!(o.tool_axis, pathcraft_job::ToolAxis::Wrapped { .. }))
}

/// Why the reference's wrapped part (`pathcraft_reference::wrap`, "Where it stops") cannot be
/// derived for setup `s`, as far as the setup alone says: every enabled operation is wrapped,
/// about one joint with one radius, and is a pocket, an inside profile, a profile on the
/// curves or a drill. The error code and the pointer within the setup are the ones the
/// reference refuses with (an operation that is not wrapped is `unsupported_axis_mode`, rule
/// 7); a test holds the two together. What it refuses from the drawing, the stock or the
/// machine it says itself, at Calculate.
pub(crate) fn wrapped_part_refusal(
    s: &pathcraft_job::Setup,
) -> Option<(&'static str, String, String)> {
    use pathcraft_job::OpKind;
    use pathcraft_job::ProfileSide;
    use pathcraft_job::ToolAxis;
    let set = "set the setup's `verify_part` to an STL, STEP or 3MF model of the finished shape. \
               Without a part to verify against no G-code is written";
    let enabled = || s.operations.iter().enumerate().filter(|(_, o)| o.enabled);
    let mut wrap: Option<(&str, Option<u64>)> = None;
    for (j, o) in enabled() {
        let ToolAxis::Wrapped { joint, radius } = &o.tool_axis else {
            return Some((
                code::UNSUPPORTED_AXIS_MODE,
                format!("/operations/{j}/tool_axis"),
                format!(
                    "operation `{}` is not wrapped, and the part of a setup with wrapped \
                     operations is derived only where all of them are; {set}",
                    o.id
                ),
            ));
        };
        let this = (joint.as_str(), radius.map(f64::to_bits));
        if wrap.is_some_and(|w| w != this) {
            return Some((
                code::UNSUPPORTED,
                format!("/operations/{j}/tool_axis"),
                format!(
                    "operation `{}` is wrapped about another joint or with another radius \
                     than those before it, and the part is derived for one joint and one \
                     radius; {set}",
                    o.id
                ),
            ));
        }
        wrap = Some(this);
    }
    for (j, o) in enabled() {
        let (field, what) = match &o.kind {
            OpKind::Pocket(_) | OpKind::Drill(_) => continue,
            OpKind::Profile(p) => match p.side {
                ProfileSide::Inside | ProfileSide::On => continue,
                ProfileSide::Outside => (
                    "geometry",
                    "is a wrapped outside profile, which removes the cylinder up to its ends"
                        .to_owned(),
                ),
            },
            other => ("kind", format!("is a wrapped {}", other.name())),
        };
        return Some((
            code::UNSUPPORTED,
            format!("/operations/{j}/{field}"),
            format!(
                "operation `{}` {what}, and the part of a wrapped setup is derived from \
                 pockets, inside profiles, profiles on the curves and drilling; {set}",
                o.id
            ),
        ));
    }
    None
}

/// Why no part to verify against can be derived for setup `s`, whose operations work on
/// drawings only: its pointer within the setup and the message; `None` when one can be. The
/// one rule for Calculate (`verification_part`) and the app, which offers to judge a setup
/// against its drawing only where this is `None` (M2l.13).
///
/// A setup with a wrapped operation is judged against the reference's wrapped part instead
/// (M7.7): [`wrapped_part_refusal`] is the rule for it.
pub fn derived_part_refusal(s: &pathcraft_job::Setup) -> Option<(String, String)> {
    if wraps(s) {
        return wrapped_part_refusal(s).map(|(_, field, message)| (field, message));
    }
    // The derived part (D36) covers table setups only: a rotary setup's drawings are read in
    // the operation frames of their angles (D65), which the reference does not turn.
    if matches!(s.workholding, pathcraft_job::Workholding::Rotary { .. }) {
        return Some((
            "/verify_part".to_owned(),
            "this setup turns the part on a rotary axis and its operations work on drawings \
             only: no part to verify against can be derived for a rotary setup; set the \
             setup's `verify_part` to an STL, STEP or 3MF model of the finished shape. Without \
             a part to verify against no G-code is written"
                .to_owned(),
        ));
    }
    let enabled = || s.operations.iter().enumerate().filter(|(_, o)| o.enabled);
    // The derived part has vertical walls and flat floors, and a V-carving's sloped walls
    // (`pathcraft-reference`, M5.37); it has no bevel to judge a chamfer against.
    if let Some((_, o)) =
        enabled().find(|(_, o)| matches!(o.kind, pathcraft_job::OpKind::Chamfer(_)))
    {
        return Some((
            "/verify_part".to_owned(),
            format!(
                "operation `{}` (chamfer) bevels edges, and the part derived from a drawing has \
                 none (vertical walls and flat floors only); set the setup's `verify_part` to \
                 an STL, STEP or 3MF model of the finished, chamfered shape",
                o.id
            ),
        ));
    }
    // Nor has it a thread (the reference derives none): the oracle judges a thread against the
    // analytic thread it is given (`thread_specs`) inside its ring, and against the part's
    // model everywhere else.
    if let Some((_, o)) =
        enabled().find(|(_, o)| matches!(o.kind, pathcraft_job::OpKind::Thread(_)))
    {
        return Some((
            "/verify_part".to_owned(),
            format!(
                "operation `{}` (thread) cuts a thread, and the part derived from a drawing has \
                 none (vertical walls and flat floors only); set the setup's `verify_part` to \
                 an STL, STEP or 3MF model of the finished, threaded part",
                o.id
            ),
        ));
    }
    // The reference derives no part for an engraving (owner question D75): its own error would
    // speak of 3D operations, so the engine says what is missing.
    if let Some((j, o)) =
        enabled().find(|(_, o)| matches!(o.kind, pathcraft_job::OpKind::Engrave(_)))
    {
        return Some((
            format!("/operations/{j}/kind"),
            format!(
                "operation `{}` is an engraving, and no part to verify an engraving against can \
                 be derived from a drawing yet; set the setup's `verify_part` to an STL, STEP or \
                 3MF model of the engraved shape. Without a part to verify against no G-code is \
                 written",
                o.id
            ),
        ));
    }
    // Nor for isolation passes (M5.9): the reference takes an outside profile to remove
    // everything around the regions, not a band of passes.
    if let Some((j, o)) = enabled().find(
        |(_, o)| matches!(&o.kind, pathcraft_job::OpKind::Profile(p) if p.isolation.is_some()),
    ) {
        return Some((
            format!("/operations/{j}/kind/profile/isolation"),
            format!(
                "operation `{}` has isolation passes: isolation is judged against a verify part; \
                 the reference does not model isolation bands. Set the setup's `verify_part` to \
                 an STL, STEP or 3MF model of the isolated board. Without a part to verify \
                 against no G-code is written",
                o.id
            ),
        ));
    }
    None
}

/// Why setup `setup` of `job` (as the job file writes it) cannot be judged against a part
/// derived from its drawings, or `None` when it can: the parts its operations name
/// (`Job::operation_part`; a facing names none) are all drawings (DXF, SVG) and
/// [`derived_part_refusal`] has nothing against the setup. A job or setup that does not read is
/// a refusal too, never taken for derivable. The one question the app asks before it offers to
/// judge a setup against its drawing in place of its `verify_part` (M2l.13). Passing it does
/// not promise that Calculate succeeds: the reference can still refuse the drawing's shape.
pub fn drawing_judgement_refusal(job: &serde_json::Value, setup: usize) -> Option<String> {
    let Ok(parts) = serde_json::from_value::<Vec<pathcraft_job::Part>>(job["parts"].clone()) else {
        return Some("the job's parts could not be read".to_owned());
    };
    let Some(value) = job["setups"].get(setup) else {
        return Some(format!("the job has no setup {setup}"));
    };
    let Ok(s) = serde_json::from_value::<pathcraft_job::Setup>(value.clone()) else {
        return Some("the setup could not be read".to_owned());
    };
    let named: Vec<&str> = s
        .operations
        .iter()
        .filter(|o| o.geometry.text.is_none())
        .filter_map(|o| match (&o.geometry.part, parts.as_slice()) {
            (Some(id), _) => Some(id.as_str()),
            (None, [only]) => Some(only.id.as_str()),
            _ => None,
        })
        .collect();
    let drawing = |id: &str| {
        parts.iter().any(|p| {
            p.id == id
                && matches!(
                    p.source.format,
                    pathcraft_job::PartFormat::Dxf | pathcraft_job::PartFormat::Svg
                )
        })
    };
    if named.is_empty() {
        return Some("the setup's operations name no drawing".to_owned());
    }
    if let Some(id) = named.iter().find(|id| !drawing(id)) {
        return Some(format!("part `{id}` is no drawing"));
    }
    derived_part_refusal(&s).map(|(_, message)| message)
}

/// The setup's drawings in the workpiece frame, by part id, as the reference reads them.
pub(crate) fn drawings(
    parts: &BTreeMap<String, PartGeom>,
    origin: Vec3,
) -> Result<BTreeMap<&str, Vec<pathcraft_geom::Polyline>>, CommandError> {
    let mut drawings = BTreeMap::new();
    for (id, p) in parts {
        if let Some(curves) = planar_in_workpiece(p, origin).map_err(|e| {
            CommandError::new(
                code::INVALID_JOB,
                format!("the drawing in the workpiece frame: {e}"),
            )
        })? {
            drawings.insert(id.as_str(), curves);
        }
    }
    Ok(drawings)
}

/// What each enabled operation of a setup on a drawing removes, for the derived part: read by
/// `pathcraft-reference` from the job, with its own reading of the selection (D36), never from
/// the strategies or the toolpaths.
fn setup_cuts(
    loaded: &Loaded,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<Vec<pathcraft_reference::derive::Cut>, CommandError> {
    let origin = context.wcs_origin;
    let drawings = drawings(parts, origin)?;
    let view = |id: &str| -> Option<pathcraft_reference::PartView> {
        let p = parts.get(id)?;
        Some(pathcraft_reference::PartView {
            curves: drawings.get(id).map(Vec::as_slice),
            top: p.bbox().max.z - origin.z,
            solid: None,
        })
    };
    pathcraft_reference::setup_cuts(&loaded.job, setup, &view)
        .map_err(|e| CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer)))
}

/// The profile tabs of a setup as the oracle's ignore regions (D47): rebuilt by
/// `pathcraft-reference` from the job, never from the toolpaths; each excuses exactly its tab,
/// up to its top (oracle.md §2 step 4). With `ctx`, a 3D part whose walls a profile with tabs
/// picks is read with its faces and handed to the reference as its solid (M2j.3); nothing else
/// changes.
pub(crate) fn tab_regions(
    ctx: Option<&Ctx>,
    loaded: &Loaded,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<Vec<pathcraft_oracle::IgnoreRegion>, CommandError> {
    let origin = context.wcs_origin;
    let drawings = drawings(parts, origin)?;
    let solids = picked_solids(ctx, loaded, setup, parts, origin, &|op| {
        matches!(&op.kind, pathcraft_job::OpKind::Profile(p) if p.tabs.is_some())
            && matches!(
                op.geometry.select,
                pathcraft_job::Selection::Faces(_) | pathcraft_job::Selection::All
            )
    })?;
    let view = |id: &str| -> Option<pathcraft_reference::PartView> {
        let p = parts.get(id)?;
        Some(pathcraft_reference::PartView {
            curves: drawings.get(id).map(Vec::as_slice),
            top: p.bbox().max.z - origin.z,
            solid: solids.get(id).map(solid_view),
        })
    };
    let tabs = pathcraft_reference::tabs::setup_tabs(&loaded.job, setup, &view)
        .map_err(|e| CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer)))?;
    Ok(tabs
        .into_iter()
        .map(|t| pathcraft_oracle::IgnoreRegion {
            shape: pathcraft_oracle::RegionShape::Tab {
                span: t.span.iter().map(|p| [p.x, p.y]).collect(),
                radius: t.radius,
            },
            top: Some(t.top),
        })
        .collect())
}

/// A setup's declared regions (`verify_ignore`, D141) as the oracle's ignore regions: each
/// polygon as it is written, in the workpiece XY plane, up to its top. The job's validation
/// has refused a bad polygon and a setup not cut along +Z.
pub(crate) fn declared_regions(
    s: &pathcraft_job::Setup,
) -> impl Iterator<Item = pathcraft_oracle::IgnoreRegion> + '_ {
    s.verify_ignore
        .iter()
        .map(|r| pathcraft_oracle::IgnoreRegion {
            shape: pathcraft_oracle::RegionShape::Polygon(r.polygon.clone()),
            top: r.top,
        })
}

/// A 3D part for the reference's reading of its picked faces: its mesh in the workpiece frame,
/// its face runs, whether it is a STEP part, and a STEP part's edges ([`picked_solids`]).
type PickedSolid = (
    Mesh,
    Vec<usize>,
    bool,
    Vec<pathcraft_reference::bevel::Edge>,
);

/// The reference's view of a solid [`picked_solids`] read.
pub(crate) fn solid_view(s: &PickedSolid) -> pathcraft_reference::SolidView<'_> {
    let (mesh, runs, step, edges) = s;
    pathcraft_reference::SolidView {
        mesh,
        faces: if *step {
            pathcraft_reference::faces::PartFaces::Step {
                face_runs: runs,
                triangles: mesh.triangle_count(),
            }
        } else {
            pathcraft_reference::faces::PartFaces::Mesh(mesh)
        },
        edges,
    }
}

/// The 3D parts of setup `setup` whose faces an enabled profile with tabs picks, or whose
/// silhouette it follows (`select: all`, M2j.18), each in the
/// workpiece frame with its face runs and whether it is a STEP part (M2j.3): read with its
/// faces as `target_triangles` reads them, only with `ctx` and only for such a part.
pub(crate) fn picked_solids(
    ctx: Option<&Ctx>,
    loaded: &Loaded,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
    origin: Vec3,
    wants: &dyn Fn(&pathcraft_job::Operation) -> bool,
) -> Result<BTreeMap<String, PickedSolid>, CommandError> {
    let mut out = BTreeMap::new();
    let (Some(ctx), Some(s)) = (ctx, loaded.job.setups.get(setup)) else {
        return Ok(out);
    };
    for op in &s.operations {
        let picks = op.enabled && wants(op);
        let id = match (&op.geometry.part, loaded.job.parts.as_slice()) {
            (Some(id), _) => id.as_str(),
            (None, [only]) => only.id.as_str(),
            _ => continue,
        };
        if !picks || out.contains_key(id) {
            continue;
        }
        let Some(PartGeom::Solid(mesh)) = parts.get(id) else {
            continue;
        };
        let Some((index, part)) = loaded
            .job
            .parts
            .iter()
            .enumerate()
            .find(|(_, p)| p.id == id)
        else {
            continue;
        };
        let read = crate::load::load_part_with_faces(ctx, loaded, index, part, true)?;
        let step = part.source.format == pathcraft_job::PartFormat::Step;
        let edges = read
            .faces
            .edges()
            .iter()
            .map(|e| pathcraft_reference::bevel::Edge {
                vertices: e.vertices.clone(),
                faces: e.faces.clone(),
            })
            .collect();
        out.insert(
            id.to_owned(),
            (
                solid_in_workpiece(mesh, origin)?,
                read.faces.runs(),
                step,
                edges,
            ),
        );
    }
    Ok(out)
}

/// The allowance a setup's final stock is judged with (D82): the smallest one of its enabled
/// operations, an operation without one counting as 0; a setup without enabled operations
/// keeps 0. A roughing allowance is left for a later finishing pass, so it must not dilate the
/// part the whole program is judged against; a disabled operation cuts nothing.
pub(crate) fn final_allowance(
    operations: &[pathcraft_job::Operation],
    f: fn(&pathcraft_job::Heights) -> Option<f64>,
) -> f64 {
    operations
        .iter()
        .filter(|o| o.enabled)
        .map(|o| f(&o.heights).unwrap_or(0.0))
        .reduce(f64::min)
        .unwrap_or(0.0)
}

/// The oracle's plain inputs for one setup (oracle.md §1: the oracle never sees the job),
/// without target faces: the tests' entry, which reads no file ([`verify_input_for`] is the
/// pipeline's).
#[cfg(test)]
pub(crate) fn verify_input(
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
    start: Pose,
) -> Result<(pathcraft_oracle::VerifyInput, Diagnostic), CommandError> {
    verify_input_part(None, loaded, machine, setup, context, parts, start).map(|(i, n, _)| (i, n))
}

/// The oracle's plain inputs for one setup (oracle.md §1: the oracle never sees the job), with
/// the faces the program is to finish (M2h.12, oracle.md §2 step 4
/// "Target faces"): the verification reference's reading of the job (D36,
/// `pathcraft_reference::faces::target_triangles`) over the verified part's faces, read from
/// its file here; `None` (the whole part) when no operation selects faces of it.
pub(crate) fn verify_input_for(
    ctx: &Ctx,
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
    start: Pose,
) -> Result<(pathcraft_oracle::VerifyInput, Diagnostic), CommandError> {
    let (mut input, note, part_id) =
        verify_input_part(Some(ctx), loaded, machine, setup, context, parts, start)?;
    if let Some(VerifiedPart { id, bevelled }) = part_id {
        // A bevelled part (M2j.15) counts its faces over its own triangles: the reference's
        // runs, in the part's face order.
        input.expect.target_triangles =
            target_triangles(ctx, loaded, setup, &id, bevelled.as_ref())?;
        if is_rotary(loaded, setup) {
            // The rotary coverage (M6.8) reads the faces of the part file's triangles; a part
            // with bevels taken off has other triangles, and its faces are not derived here.
            if bevelled.is_some() {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    format!(
                        "part `{id}` is verified with the bevels of a chamfer on picked edges \
                         taken off; a chamfer on picked edges is not verified on a rotary setup"
                    ),
                )
                .at(loaded.locate(&format!("/setups/{setup}"))));
            }
            input.expect.faces = Some(part_faces(ctx, loaded, &id, input.part.triangle_count())?);
        }
    }
    Ok((input, note))
}

/// Whether setup `setup` turns the part on a rotary axis.
pub(crate) fn is_rotary(loaded: &Loaded, setup: usize) -> bool {
    loaded
        .job
        .setups
        .get(setup)
        .is_some_and(|s| matches!(s.workholding, pathcraft_job::Workholding::Rotary { .. }))
}

/// The face of each triangle of part `id`, which a rotary setup's coverage is reported by
/// (M6.8, oracle.md §2 step 4a): a STEP part's B-rep faces, a mesh's planar faces
/// (`crate::faces`), the triangles of a mesh's curved surfaces together as one face after them.
/// `triangles` is the verified mesh's count, which must be the part file's: a part placed more
/// than once in the setup has its triangles once per instance and is `unsupported`.
fn part_faces(
    ctx: &Ctx,
    loaded: &Loaded,
    id: &str,
    triangles: usize,
) -> Result<Vec<u32>, CommandError> {
    let Some((index, part)) = loaded
        .job
        .parts
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == id)
    else {
        return Err(CommandError::new(
            code::UNKNOWN_REFERENCE,
            format!("no part `{id}`"),
        ));
    };
    let read = crate::load::load_part_with_faces(ctx, loaded, index, part, true)?;
    let PartGeom::Solid(mesh) = &read.geom else {
        return Err(CommandError::new(
            code::UNSUPPORTED,
            format!("part `{id}` is a 2D drawing; a rotary setup is verified against a 3D part"),
        ));
    };
    if mesh.triangle_count() != triangles {
        return Err(CommandError::new(
            code::UNSUPPORTED,
            format!(
                "part `{id}` has {} triangles and the setup verifies {triangles}: a part placed \
                 more than once is not verified on a rotary setup; set the setup's \
                 `verify_part` to one model of the finished shape",
                mesh.triangle_count()
            ),
        )
        .at(loaded.locate(&format!("/parts/{index}"))));
    }
    let faces = &read.faces;
    let curved = u32::try_from(faces.len()).unwrap_or(u32::MAX);
    Ok((0..triangles)
        .map(|t| {
            faces
                .face_of(t)
                .and_then(|f| u32::try_from(f).ok())
                .unwrap_or(curved)
        })
        .collect())
}

/// The target of part `id` in setup `setup` ([`verify_input_for`]).
fn target_triangles(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    id: &str,
    bevelled: Option<&pathcraft_reference::bevel::Bevelled>,
) -> Result<Option<Vec<bool>>, CommandError> {
    let job = &loaded.job;
    // No operation of the setup selects faces: the whole part, without reading its faces.
    let selects_faces = job.setups.get(setup).is_some_and(|s| {
        s.operations
            .iter()
            .any(|o| matches!(o.geometry.select, pathcraft_job::Selection::Faces(_)))
    });
    let Some((index, part)) = job.parts.iter().enumerate().find(|(_, p)| p.id == id) else {
        return Ok(None);
    };
    if !selects_faces {
        return Ok(None);
    }
    if let Some(b) = bevelled {
        let faces = pathcraft_reference::faces::PartFaces::Step {
            face_runs: &b.face_runs,
            triangles: b.mesh.triangle_count(),
        };
        return pathcraft_reference::faces::target_triangles_bevelled(
            job, setup, id, faces, &b.bevels,
        )
        .map_err(|e| {
            CommandError::new(
                e.code,
                format!("the faces to verify the program against: {}", e.message),
            )
            .at(loaded.locate(&e.pointer))
        });
    }
    let read = crate::load::load_part_with_faces(ctx, loaded, index, part, true)?;
    let PartGeom::Solid(mesh) = &read.geom else {
        return Ok(None);
    };
    let runs = read.faces.runs();
    let faces = match part.source.format {
        pathcraft_job::PartFormat::Step => pathcraft_reference::faces::PartFaces::Step {
            face_runs: &runs,
            triangles: mesh.triangle_count(),
        },
        pathcraft_job::PartFormat::Stl | pathcraft_job::PartFormat::ThreeMf => {
            pathcraft_reference::faces::PartFaces::Mesh(mesh)
        }
        pathcraft_job::PartFormat::Dxf | pathcraft_job::PartFormat::Svg => return Ok(None),
    };
    pathcraft_reference::faces::target_triangles(job, setup, id, faces).map_err(|e| {
        CommandError::new(
            e.code,
            format!("the faces to verify the program against: {}", e.message),
        )
        .at(loaded.locate(&e.pointer))
    })
}

/// The part a setup is verified against: its id and, for a part with bevels taken off
/// (M2j.15), the reference's face runs over the bevelled triangles.
struct VerifiedPart {
    id: String,
    bevelled: Option<pathcraft_reference::bevel::Bevelled>,
}

/// The oracle's plain inputs for one setup and the part it verifies against (`None` for a
/// laser setup).
fn verify_input_part(
    ctx: Option<&Ctx>,
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
    start: Pose,
) -> Result<
    (
        pathcraft_oracle::VerifyInput,
        Diagnostic,
        Option<VerifiedPart>,
    ),
    CommandError,
> {
    let job = &loaded.job;
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    // A laser setup: the head against the stock, and the burns against the drawing
    // (`laser::laser_input`), never a part derived from cuts.
    let laser = crate::laser::is_laser_setup(s);
    let (part, note, part_id) = if laser {
        let (mesh, note) = crate::laser::verification_part(context)?;
        (mesh, note, None)
    } else {
        verification_part(loaded, machine, setup, context, parts)?
    };
    // A chamfer on picked edges (D137, M2j.15): the part with the bevels the job asks for taken
    // off, derived by the reference from the job and the part alone.
    let mut bevelled_runs = None;
    let part = match (ctx, laser, part_id.as_deref()) {
        (Some(_), false, Some(id)) => {
            let solids = picked_solids(ctx, loaded, setup, parts, context.wcs_origin, &|op| {
                matches!(op.kind, pathcraft_job::OpKind::Chamfer(_))
                    && matches!(op.geometry.select, pathcraft_job::Selection::Edges(_))
            })?;
            let view = |p: &str| {
                Some(pathcraft_reference::PartView {
                    curves: None,
                    top: 0.0,
                    solid: solids.get(p).map(solid_view),
                })
            };
            match pathcraft_reference::bevel::bevelled_part(job, setup, id, &view)
                .map_err(|e| CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer)))?
            {
                Some(b) => {
                    let mesh = b.mesh.clone();
                    bevelled_runs = Some(b);
                    mesh
                }
                None => part,
            }
        }
        _ => part,
    };
    // A STEP part is a tessellation; the oracle's report states its tolerance (oracle.md §1).
    let tessellation_tol = part_id
        .as_deref()
        .and_then(|id| job.parts.iter().find(|p| p.id == id))
        .and_then(|p| crate::load::tessellation_tolerance(p.source.format));

    let profile = match machine.controller.dialect.as_str() {
        // GRBL's laser mode reads S as power and M4 as dynamic power (oracle.md §2b).
        "grbl-1.1" if laser => pathcraft_gcode::Profile::grbl_1_1().laser_mode(),
        "grbl-1.1" => pathcraft_gcode::Profile::grbl_1_1(),
        // RS274NGC with the LinuxCNC additions (gcode.md §4): G61 is exact path, and its arc
        // tolerance (0.002 mm) is stricter than LinuxCNC's own (gcode.md §5 item 6).
        "linuxcnc" if !laser => pathcraft_gcode::Profile::rs274ngc(),
        // FluidNC as its documentation gives it (gcode.md §2 items 12 and 13; the values are the
        // owner's, D94). Its post writes no laser work, so there is no laser mode to read.
        "fluidnc" if !laser => pathcraft_gcode::Profile::fluidnc(),
        // Stock Smoothieware as its documentation gives it (oracle.md §2 step 1; D100, D101,
        // D102). Its post writes no laser work.
        "smoothieware" if !laser => pathcraft_gcode::Profile::smoothieware(),
        other if laser => {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "controller dialect `{other}` has no laser mode to verify a laser setup in"
                ),
            )
            .at(loaded.locate("/machine")));
        }
        other => {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!("no reader profile for controller dialect `{other}`"),
            ));
        }
    }
    // The controller's arc tolerance as the machine states it (D94): the verifier blocks a
    // value above its gouge tolerance (`arc_tolerance`), whatever the dialect.
    .with_arc_tolerance(machine.controller.arc_tolerance_mm);
    let origin = machine.wcs_hint.get(&s.wcs.register).copied();
    let kinematics = machine.chain(origin).map_err(|e| {
        CommandError::new(code::INVALID_JOB, e.to_string()).at(loaded.locate("/machine"))
    })?;
    let axes = machine
        .axes
        .iter()
        .filter_map(|a| match a {
            Axis::Linear {
                name,
                min,
                max,
                max_feed,
                ..
            } => name.chars().next().map(|c| pathcraft_oracle::AxisLimit {
                name: c,
                min: Some(*min),
                max: Some(*max),
                max_feed: *max_feed,
            }),
            Axis::Rotary {
                name,
                range,
                max_feed,
                ..
            } => name.chars().next().map(|c| {
                let (min, max) = match range {
                    pathcraft_job::RotaryRange::Continuous(_) => (None, None),
                    pathcraft_job::RotaryRange::Limited { min, max } => (Some(*min), Some(*max)),
                };
                pathcraft_oracle::AxisLimit {
                    name: c,
                    min,
                    max,
                    max_feed: *max_feed,
                }
            }),
        })
        .collect();
    let allowance =
        |f: fn(&pathcraft_job::Heights) -> Option<f64>| final_allowance(&s.operations, f);
    let tolerances = pathcraft_oracle::Tolerances::owner().map_err(|e| {
        CommandError::new(code::INVALID_TOOLPATH, format!("oracle tolerances: {e}"))
    })?;
    let (fixtures, clearance) = oracle_fixtures_and_clearance(loaded, machine, setup, s, context)?;
    // The stock's reach from the rotary axis, which rotary finishing and roughing declare their
    // scallop at (`strategy::rotary_finish`); read only where an operation cuts around the axis.
    let rotary_reach = if s.operations.iter().any(|o| {
        o.enabled
            && matches!(
                o.kind,
                pathcraft_job::OpKind::RotaryFinish(_) | pathcraft_job::OpKind::RotaryRough(_)
            )
    }) {
        let (chain, index) =
            crate::turning::setup_chain(loaded, machine, setup, &format!("/setups/{setup}"))?;
        crate::turning::stock_reach(context.stock, &s.stock.shape, &chain, index)
    } else {
        None
    };
    let input = pathcraft_oracle::VerifyInput {
        part,
        stock: oracle_stock(s, context),
        dialect: profile,
        // The tools a program of this build can call: a tool of a kind no operation cuts with
        // (none since `engrave` and `chamfer` came; every kind is listed so a new cutter kind
        // decides) is left out, so a job that merely lists one is verified as before, and a
        // file that calls it is the oracle's `unknown_tool`, which blocks.
        tools: job
            .tools
            .iter()
            .filter(|t| pathcraft_job::some_operation_takes(&t.tool.cutter))
            .map(|t| (t.tool.number, t.tool.clone()))
            .collect(),
        kinematics,
        limits: pathcraft_oracle::Limits {
            axes,
            max_cut_feed: machine.feeds.max_cut,
            rpm_min: machine.spindle.min_rpm,
            rpm_max: machine.spindle.max_rpm,
            wcs_origin: origin.map(|o| Vec3::new(o[0], o[1], o[2])),
        },
        expect: pathcraft_oracle::Expectations {
            allowance_xy: allowance(|h| h.allowance_xy),
            allowance_z: allowance(|h| h.allowance_z),
            // The default for finishing, or the largest scallop an enabled operation declares.
            scallop_max: s
                .operations
                .iter()
                .filter(|o| o.enabled)
                .filter_map(|o| {
                    job.tool(&o.tool).map(|t| {
                        declared_scallop(o, &t.tool).max(
                            rotary_reach
                                .map_or(0.0, |r| crate::turning::declared_scallop(o, &t.tool, r)),
                        )
                    })
                })
                .fold(tolerances.scallop_max_default_mm, f64::max),
            clearance,
            // A setup that uses `retract: minimum` is judged under the keep-down policy with the
            // owner's clearance (M2h.16, D121); every other under the strict one.
            rapid_policy: if crate::keep_down::is_keep_down(s) {
                pathcraft_oracle::RapidPolicy::KeepDown {
                    clearance: tolerances.rapid_keep_down_min_mm,
                }
            } else {
                pathcraft_oracle::RapidPolicy::Retract
            },
            ignore_regions: {
                let mut regions = if laser {
                    Vec::new()
                } else {
                    tab_regions(ctx, loaded, setup, context, parts)?
                };
                regions.extend(declared_regions(s));
                regions
            },
            // Set by `verify_input_for` for a rotary setup's part (`part_faces`).
            faces: None,
            // Set by `verify_input_for` from the job's face selections (M2h.12).
            target_triangles: None,
        },
        resolution: pathcraft_oracle::Resolution::owner(&tolerances),
        start: start.p,
        tessellation_tol,
        fixtures,
    };
    let verified = part_id.map(|id| VerifiedPart {
        id,
        bevelled: bevelled_runs,
    });
    Ok((input, note, verified))
}

/// The oracle's stock of setup `s`, in the WCS: round stock of a rotary setup as the cylinder
/// it is (the oracle judges a rotary setup on the tri-dexel stock, which models it, D68), every
/// other as the box of its context.
fn oracle_stock(s: &pathcraft_job::Setup, context: &SetupContext) -> pathcraft_oracle::StockShape {
    let boxed = pathcraft_oracle::StockShape::Box {
        min: context.stock.min,
        max: context.stock.max,
    };
    let pathcraft_job::Workholding::Rotary { .. } = s.workholding else {
        return boxed;
    };
    let pathcraft_job::StockShape::Cylinder {
        axis,
        center,
        radius,
        length,
    } = s.stock.shape
    else {
        return boxed;
    };
    // The job gives the cylinder's middle in the job frame; the oracle one end face's centre
    // in the WCS. `Job::validate` has checked the axis, the radius and the length.
    match UnitVec3::new(Vec3::new(axis[0], axis[1], axis[2])) {
        Some(a) => pathcraft_oracle::StockShape::Cylinder {
            base: Vec3::new(center[0], center[1], center[2])
                - context.wcs_origin
                - a.get() * (length / 2.0),
            axis: a,
            radius,
            length,
        },
        None => boxed,
    }
}

/// The oracle's fixtures of setup `s` (in the WCS where they turn with the part, machine
/// coordinates where they do not) and its clearance surface. The mounted rotary units' bodies
/// (D44) are among the machine-frame fixtures, which is what a cylinder's
/// `unit_body_in_fixtures` states: it is set here, beside the code that adds them, and nowhere
/// else. A workholding with the other kind of clearance surface is `unsupported_axis_mode`
/// (rule 7).
fn oracle_fixtures_and_clearance(
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    s: &pathcraft_job::Setup,
    context: &SetupContext,
) -> Result<(Vec<pathcraft_oracle::KeepOut>, pathcraft_oracle::Clearance), CommandError> {
    // Fixtures in the WCS (the job gives them in the job frame, architecture §3).
    let mut fixtures: Vec<pathcraft_oracle::KeepOut> = s
        .fixtures
        .iter()
        .map(|f| {
            let pathcraft_job::FixtureShape::Box { min, max } = f.shape;
            let (min, max) = (
                Vec3::new(min[0], min[1], min[2]),
                Vec3::new(max[0], max[1], max[2]),
            );
            match f.frame {
                pathcraft_job::FixtureFrame::Workpiece => pathcraft_oracle::KeepOut {
                    name: f.name.clone(),
                    min: min - context.wcs_origin,
                    max: max - context.wcs_origin,
                    frame: pathcraft_oracle::FixtureFrame::Workpiece,
                },
                pathcraft_job::FixtureFrame::Machine => pathcraft_oracle::KeepOut {
                    name: f.name.clone(),
                    min,
                    max,
                    frame: pathcraft_oracle::FixtureFrame::Machine,
                },
            }
        })
        .collect();
    // The mounted rotary units' bodies, in machine coordinates (D44).
    let bodies = crate::keep_outs::mounted_bodies(machine, s);
    fixtures.extend(bodies.into_iter().map(|(name, a, b)| {
        let (a, b) = (Vec3::new(a[0], a[1], a[2]), Vec3::new(b[0], b[1], b[2]));
        pathcraft_oracle::KeepOut {
            name,
            min: a.min(b),
            max: a.max(b),
            frame: pathcraft_oracle::FixtureFrame::Machine,
        }
    }));
    let clearance = match (&s.workholding, &s.clearance) {
        (pathcraft_job::Workholding::Table, pathcraft_job::Clearance::Plane { .. }) => {
            pathcraft_oracle::Clearance::Plane { z: context.safe_z }
        }
        (pathcraft_job::Workholding::Rotary { .. }, pathcraft_job::Clearance::Cylinder { .. }) => {
            // The axis runs through the WCS origin (D63) along the joint's direction; the
            // radius is the job's `safe_r` (D64, its default filled in), the stock as far as the
            // setup's context gives it.
            let stock =
                pathcraft_job::rotary::StockSolid::of(&s.stock.shape).unwrap_or_else(|| {
                    let (lo, hi) = (
                        context.stock.min + context.wcs_origin,
                        context.stock.max + context.wcs_origin,
                    );
                    pathcraft_job::rotary::StockSolid::Box {
                        min: [lo.x, lo.y, lo.z],
                        max: [hi.x, hi.y, hi.z],
                    }
                });
            let cylinder = || loaded.locate(&format!("/setups/{setup}/clearance/cylinder"));
            let radii = loaded
                .job
                .cylinder_radii(setup, machine, &stock)
                .ok_or_else(|| {
                    CommandError::new(
                        code::UNSUPPORTED_AXIS_MODE,
                        "a clearance cylinder needs rotary workholding on a rotary axis of the \
                         machine",
                    )
                    .at(cylinder())
                })?
                .map_err(|e| CommandError::new(code::INVALID_JOB, e.message).at(cylinder()))?;
            let axis = pathcraft_job::rotary::setup_axis(s, machine)
                .and_then(|(d, _)| UnitVec3::new(Vec3::new(d[0], d[1], d[2])))
                .ok_or_else(|| {
                    CommandError::new(
                        code::UNSUPPORTED_AXIS_MODE,
                        "the setup's rotary joint is no rotary axis of the machine",
                    )
                    .at(loaded.locate(&format!("/setups/{setup}/workholding/rotary/joint")))
                })?;
            pathcraft_oracle::Clearance::Cylinder {
                point: Vec3::ZERO,
                axis,
                radius: radii.safe_r,
                // Every mounted unit's body was added to `fixtures` above.
                unit_body_in_fixtures: true,
            }
        }
        (pathcraft_job::Workholding::Table, pathcraft_job::Clearance::Cylinder { .. })
        | (pathcraft_job::Workholding::Rotary { .. }, pathcraft_job::Clearance::Plane { .. }) => {
            return Err(CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                "rotary workholding is verified on a cylinder, table workholding on a plane",
            )
            .at(loaded.locate(&format!("/setups/{setup}/clearance"))));
        }
    };
    Ok((fixtures, clearance))
}

/// The report as diagnostics: `block` findings are errors, `warn` warnings, metrics info.
pub(crate) fn report_diagnostics(
    report: &pathcraft_oracle::Report,
    names: &[String],
) -> Vec<Diagnostic> {
    report
        .findings
        .iter()
        .map(|f| {
            let severity = match f.severity {
                pathcraft_oracle::Severity::Block => Severity::Error,
                pathcraft_oracle::Severity::Warn => Severity::Warning,
                pathcraft_oracle::Severity::Metric => Severity::Info,
            };
            let location = (f.line > 0).then(|| Location::File {
                path: names.get(f.file).cloned().unwrap_or_default(),
                pointer: None,
                line: Some(f.line),
                column: Some(f.column),
            });
            Diagnostic::new(severity, f.code, f.message.clone(), location)
        })
        .collect()
}

/// The lines of the posted program one operation wrote: a run of lines of one file. The
/// oracle's findings name a file and a line; with these a front end names the operation a
/// finding is in (the Verify tab's groups, architecture §9.1, M2b.12), and the oracle reports
/// the radial engagement per operation ([`op_spans`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OpLines {
    /// The operation's id.
    pub op: String,
    /// An index into the posted files (the oracle's `file`).
    pub file: usize,
    /// The run's first line, 1-based.
    pub first: usize,
    /// The run's last line, 1-based, included.
    pub last: usize,
}

/// Where each operation of `program` is in its posted files, from the post's line map
/// (`lines`, in program order): one run per stretch of lines an operation wrote in one file,
/// in program order. A tool change is the setup's, not its operation's: with one file per
/// tool it writes the file's header and preamble too, so its lines are in no run, nor are the
/// program's end and the lines of an item whose block the program lacks.
pub(crate) fn op_lines(program: &Program, lines: &[pathcraft_post::ItemLines]) -> Vec<OpLines> {
    let mut out: Vec<OpLines> = Vec::new();
    for l in lines.iter().filter(|l| l.count > 0) {
        let Some(block) = program.blocks.get(l.block) else {
            continue;
        };
        if matches!(
            block.items.get(l.item),
            Some(Item::ToolChange { .. }) | None
        ) {
            continue;
        }
        let op = &block.source.op_id;
        let last = l.first.saturating_add(l.count - 1);
        match out.last_mut() {
            Some(run) if run.op == *op && run.file == l.file => run.last = run.last.max(last),
            _ => out.push(OpLines {
                op: op.clone(),
                file: l.file,
                first: l.first,
                last,
            }),
        }
    }
    out
}

/// The largest radial engagement (degrees) an operation of this kind means to cut at, when
/// the kind declares one: the oracle compares the operation's measured maximum with it
/// (oracle.md §2 step 3c, D71): `adaptive` declares its `target_engagement_deg`, and so does
/// `zlevel` with adaptive passes (its `adaptive.target_engagement_deg`); the other kinds declare
/// none. Every kind is named, so a new one has to say whether it declares a target.
pub(crate) fn engagement_target(kind: &pathcraft_job::OpKind) -> Option<f64> {
    use pathcraft_job::OpKind;
    match kind {
        OpKind::Adaptive(a) => Some(a.target_engagement_deg),
        OpKind::Facing(_)
        | OpKind::Profile(_)
        | OpKind::Pocket(_)
        | OpKind::Drill(_)
        | OpKind::Dropcutter(_)
        | OpKind::Waterline(_)
        | OpKind::Engrave(_)
        | OpKind::Vcarve(_)
        | OpKind::Chamfer(_)
        | OpKind::Thread(_)
        | OpKind::LaserLine(_)
        | OpKind::LaserFill(_)
        | OpKind::RotaryRough(_)
        | OpKind::RotaryFinish(_) => None,
        OpKind::Zlevel(z) => z.adaptive.as_ref().map(|a| a.target_engagement_deg),
    }
}

/// The operations as the oracle's engagement measurement takes them (oracle.md §1,
/// "Operations"): one span per run of lines in `ops`, named by the operation's id, with the
/// target its kind declares ([`engagement_target`]; none for an id `operations` lacks). The
/// runs of one operation share its name, and so its entry in the report.
pub(crate) fn op_spans(
    ops: &[OpLines],
    operations: &[pathcraft_job::Operation],
) -> Vec<pathcraft_oracle::OpSpan> {
    ops.iter()
        .map(|run| pathcraft_oracle::OpSpan {
            name: run.op.clone(),
            file: run.file,
            first_line: run.first,
            last_line: run.last,
            target_deg: operations
                .iter()
                .find(|o| o.id == run.op)
                .and_then(|o| engagement_target(&o.kind)),
        })
        .collect()
}

/// The operations of `setup` (none for a setup the job lacks).
fn setup_operations(loaded: &Loaded, setup: usize) -> &[pathcraft_job::Operation] {
    loaded
        .job
        .setups
        .get(setup)
        .map_or(&[][..], |s| s.operations.as_slice())
}

/// The report as JSON for command output.
pub(crate) fn report_value(report: &pathcraft_oracle::Report) -> serde_json::Value {
    serde_json::from_str(&report.to_json()).unwrap_or(serde_json::Value::Null)
}

/// A setup generated, posted and judged by the oracle; nothing is written yet.
pub(crate) struct Checked {
    pub generated: Generated,
    pub dialect: String,
    pub input: pathcraft_oracle::VerifyInput,
    /// The posted programs and the oracle's verdict on them.
    pub judged: crate::verified::Judged,
    /// The lines each IR item of the program wrote in the posted files.
    pub lines: Vec<pathcraft_post::ItemLines>,
}

/// The cycle-time estimate of `files` on the job's machine (`engine::cycle_time`), beside the
/// oracle's report; when there is none, a warning says why.
pub(crate) fn cycle_time(
    machine: &Machine,
    files: &[pathcraft_oracle::ProgramFile],
    input: &pathcraft_oracle::VerifyInput,
    ops: &[OpLines],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<crate::cycle_time::CycleTime> {
    let limits = crate::cycle_time::Limits::of_machine(machine);
    match crate::cycle_time::estimate_files(files, input, &limits, ops) {
        Ok(t) => Some(t),
        Err(e) => {
            diagnostics.push(e.diagnostic());
            None
        }
    }
}

/// The threads setup `setup`'s enabled `thread` operations cut, as the oracle judges them
/// (oracle.md §2c item 4): derived by `pathcraft-reference` from the job alone, by the contract
/// of architecture §3 `thread` (D33), never from the strategy or the toolpaths. Empty for a
/// setup without threads.
pub(crate) fn thread_specs(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    context: &SetupContext,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<Vec<pathcraft_oracle::thread::ThreadSpec>, CommandError> {
    use pathcraft_oracle::thread::Hand;
    use pathcraft_oracle::thread::ThreadKind;
    let origin = context.wcs_origin;
    let drawings = drawings(parts, origin)?;
    // A thread on a 3D part's faces (D139, M5.55): the part read with its faces.
    let solids = picked_solids(Some(ctx), loaded, setup, parts, origin, &|op| {
        matches!(op.kind, pathcraft_job::OpKind::Thread(_))
            && matches!(op.geometry.select, pathcraft_job::Selection::Faces(_))
    })?;
    let view = |id: &str| -> Option<pathcraft_reference::PartView> {
        let p = parts.get(id)?;
        Some(pathcraft_reference::PartView {
            curves: drawings.get(id).map(Vec::as_slice),
            top: p.bbox().max.z - origin.z,
            solid: solids.get(id).map(solid_view),
        })
    };
    let threads =
        pathcraft_reference::thread::setup_threads(&loaded.job, setup, &view, context.stock.max.z)
            .map_err(|e| CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer)))?;
    Ok(threads
        .into_iter()
        .map(|t| pathcraft_oracle::thread::ThreadSpec {
            axis_point: t.axis_point,
            axis_dir: t.axis_dir,
            major_d: t.major_d,
            pitch: t.pitch,
            crest_d: t.crest_d,
            root_d: t.root_d,
            hand: match t.hand {
                pathcraft_job::ThreadHand::Right => Hand::Right,
                pathcraft_job::ThreadHand::Left => Hand::Left,
            },
            kind: match t.side {
                pathcraft_job::ThreadSide::Internal => ThreadKind::Internal,
                pathcraft_job::ThreadSide::External => ThreadKind::External,
            },
            z_lo: t.z_lo,
            z_hi: t.z_hi,
            phase_z: t.phase_z,
        })
        .collect())
}

/// The operations' spans the oracle measures the radial engagement over (oracle.md §2 step 3c):
/// `spans` on a table setup; none on a rotary setup, where the oracle measures no engagement
/// (it is measured on the heightmap, and a rotary setup is judged on the tri-dexel stock, D68),
/// with the warning `engagement_not_measured` for each operation that declares an engagement
/// target. A
/// rotary setup that cuts a thread is `unsupported`: the reference derives its threads in the
/// workpiece frame along +Z, not in an operation frame.
pub(crate) fn engagement_spans<'a>(
    loaded: &Loaded,
    setup: usize,
    spans: &'a [pathcraft_oracle::OpSpan],
    threads: &[pathcraft_oracle::thread::ThreadSpec],
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Option<&'a [pathcraft_oracle::OpSpan]>, CommandError> {
    if !is_rotary(loaded, setup) {
        return Ok(Some(spans));
    }
    let ops = setup_operations(loaded, setup);
    if !threads.is_empty()
        && let Some(j) = ops
            .iter()
            .position(|o| o.enabled && matches!(o.kind, pathcraft_job::OpKind::Thread(_)))
    {
        return Err(CommandError::new(
            code::UNSUPPORTED_AXIS_MODE,
            "a thread on a setup that turns the part on a rotary axis is not verified: the \
             analytic thread the oracle judges against is derived along +Z of the workpiece \
             frame, not in an operation frame; no G-code is written",
        )
        .at(loaded.locate(&format!("/setups/{setup}/operations/{j}/kind"))));
    }
    // Nothing checks a declared target there: a warning per operation that declares one.
    for (j, o) in ops.iter().enumerate() {
        if o.enabled && engagement_target(&o.kind).is_some() {
            diagnostics.push(Diagnostic::new(
                Severity::Warning,
                code::ENGAGEMENT_NOT_MEASURED,
                format!(
                    "operation `{}` declares a radial engagement target, and the oracle does not \
                     yet measure the engagement on a setup that turns the part on a rotary axis: \
                     nothing checks that the program keeps the target",
                    o.id
                ),
                Some(loaded.locate(&format!("/setups/{setup}/operations/{j}"))),
            ));
        }
    }
    Ok(None)
}

/// Generate, post and verify one setup (`job.run`, `sim.render_png`).
pub(crate) fn check_setup(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
) -> Result<Checked, CommandError> {
    // Resolved once for the plan and its verification alike (D79, `crate::inlay`).
    let resolved = crate::inlay::resolve(ctx, loaded)?;
    let loaded = resolved.as_ref().unwrap_or(loaded);
    let mut g = generate(ctx, loaded, setup)?;
    let machine = machine(ctx, loaded)?;
    ctx.progress.after_ops(Stage::Post);
    let (
        pathcraft_post::Posted {
            files: posted,
            lines,
        },
        dialect,
    ) = post_mapped(loaded, machine, &g)?;
    ctx.checkpoint()?;
    let (input, note) = verify_input_for(
        ctx,
        loaded,
        machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )?;
    ctx.checkpoint()?;
    ctx.progress.after_ops(Stage::Verify);
    // Each operation's lines, for the radial engagement per operation (oracle.md §2 step 3c).
    let spans = op_spans(
        &op_lines(&g.program, &lines),
        setup_operations(loaded, g.setup_index),
    );
    // The oracle checks the token itself (docs/oracle.md §2 step 3): a cancel during the
    // verification returns `cancelled` and no report, so nothing of it is kept.
    let files: Vec<(u32, String)> = posted.into_iter().map(|f| (f.tool, f.text)).collect();
    let judged = match crate::laser::laser_input(loaded, machine, g.setup_index, &g.parts)? {
        Some((laser, focus)) => {
            let onto =
                crate::laser::onto_solids(loaded, g.setup_index, &g.parts, g.context.wcs_origin)?;
            crate::verified::judge_laser(files, &input, &laser, &focus, onto, &ctx.cancel)?
        }
        None => {
            let threads = thread_specs(ctx, loaded, g.setup_index, &g.context, &g.parts)?;
            let spans =
                engagement_spans(loaded, g.setup_index, &spans, &threads, &mut g.diagnostics)?;
            crate::verified::judge_threads(files, &input, spans, &threads, &ctx.cancel)?
        }
    };
    ctx.checkpoint()?;
    g.diagnostics.push(note);
    Ok(Checked {
        generated: g,
        dialect: dialect.id.to_owned(),
        input,
        judged,
        lines,
    })
}

/// G-code files judged by the oracle against a setup (`gcode.verify`, `sim.render_png`).
pub(crate) struct CheckedFiles {
    pub input: pathcraft_oracle::VerifyInput,
    pub report: pathcraft_oracle::Report,
    pub stock: Option<pathcraft_oracle::heightmap::Heightmap>,
    /// Import diagnostics of the parts, then the report as diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// The files as the oracle judged them.
    pub files: Vec<pathcraft_oracle::ProgramFile>,
    /// The lines each operation wrote in the files ([`OpLines`]) when they are the program the
    /// job posts for the setup, byte for byte ([`posted_lines`]); empty otherwise.
    pub ops: Vec<OpLines>,
}

/// The info that G-code files are not the program the job posts for the setup, so their lines
/// name no operation: the report's radial engagement is the whole program's
/// (`outside_operations`), and findings and the cycle time are not split by operation.
pub const LINES_NOT_ATTRIBUTED: &str = "lines_not_attributed";

/// The lines each operation of the setup wrote in `files`, when the files are the program the
/// job posts for it (generated and posted as `job.run` does, the plans from the session's
/// cache where it has them), byte for byte and in the same order; otherwise why they cannot
/// be attributed. Only a cancel is an error: a job whose program cannot be generated still has
/// its files verified, without operations.
fn posted_lines(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
    files: &[pathcraft_oracle::ProgramFile],
) -> Result<Result<Vec<OpLines>, String>, CommandError> {
    let posted = generate(ctx, loaded, setup).and_then(|g| {
        let machine = machine(ctx, loaded)?;
        let (posted, _) = post_mapped(loaded, machine, &g)?;
        Ok((g, posted))
    });
    let (g, posted) = match posted {
        Ok(p) => p,
        Err(e) if e.code == code::CANCELLED => return Err(e),
        Err(e) => {
            return Ok(Err(format!(
                "the job's program for the setup could not be made to compare them with ({}: {})",
                e.code, e.message
            )));
        }
    };
    if posted.files.len() != files.len() {
        return Ok(Err(format!(
            "the job posts {} file(s) for the setup, and {} were given",
            posted.files.len(),
            files.len()
        )));
    }
    for (i, (p, f)) in posted.files.iter().zip(files).enumerate() {
        if p.text.as_bytes() != f.text.as_slice() {
            return Ok(Err(format!(
                "file {} ({}) is not the file the job posts for the setup",
                i.saturating_add(1),
                f.name
            )));
        }
    }
    Ok(Ok(op_lines(&g.program, &posted.lines)))
}

/// Verifies the files at `gcode` (in order, one sequence) against a setup; `tools` gives the T
/// number loaded for each file, or is empty.
pub(crate) fn check_files(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
    gcode: &[String],
    tools: &[u32],
) -> Result<CheckedFiles, CommandError> {
    if gcode.is_empty() {
        return Err(
            CommandError::new(code::INVALID_PARAMS, "give at least one G-code file").at(
                Location::Param {
                    pointer: "/gcode".into(),
                },
            ),
        );
    }
    if !tools.is_empty() && tools.len() != gcode.len() {
        return Err(
            CommandError::new(code::INVALID_PARAMS, "give one tool per file, or none").at(
                Location::Param {
                    pointer: "/tools".into(),
                },
            ),
        );
    }
    let resolved = crate::inlay::resolve(ctx, loaded)?;
    let loaded = resolved.as_ref().unwrap_or(loaded);
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let setup_id = setup;
    let setup = setup_index(loaded, setup_id)?;
    let parts = setup_parts(ctx, loaded, setup, &mut diagnostics)?;
    let machine = machine(ctx, loaded)?;
    let context = setup_context(loaded, Some(machine), setup, &parts)?;
    let start = Pose::new(Vec3::new(0.0, 0.0, context.safe_z), UnitVec3::Z);
    let (input, note) = verify_input_for(ctx, loaded, machine, setup, &context, &parts, start)?;
    ctx.checkpoint()?;
    diagnostics.push(note);
    let mut files = Vec::new();
    for (i, path) in gcode.iter().enumerate() {
        files.push(pathcraft_oracle::ProgramFile {
            name: path.clone(),
            text: ctx.read(path)?,
            tool: tools.get(i).copied(),
        });
    }
    // The operations' lines when the files are the job's own program; otherwise the oracle
    // measures the engagement for the whole program, and an info says why.
    let ops = match posted_lines(ctx, loaded, setup_id, &files)? {
        Ok(ops) => ops,
        Err(why) => {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                LINES_NOT_ATTRIBUTED,
                format!(
                    "{why}, so their lines name no operation: the radial engagement is reported \
                     for the whole program"
                ),
                None,
            ));
            Vec::new()
        }
    };
    let spans = op_spans(&ops, setup_operations(loaded, setup));
    // A cancelled verification is no report (docs/oracle.md §2 step 3, "Cancellation").
    let (report, stock) = match crate::laser::laser_input(loaded, machine, setup, &parts)? {
        Some((laser, focus)) => (
            pathcraft_oracle::verify_laser_focus_cancellable(
                &files,
                &input,
                &laser,
                &focus,
                &ctx.cancel,
            )
            .map_err(|_| crate::cancelled())?,
            None,
        ),
        None => {
            let spans = engagement_spans(loaded, setup, &spans, &[], &mut diagnostics)?;
            pathcraft_oracle::verify_threads(&files, &input, spans, &[], &ctx.cancel)
                .map_err(|_| crate::cancelled())?
        }
    };
    ctx.checkpoint()?;
    diagnostics.extend(report_diagnostics(&report, gcode));
    Ok(CheckedFiles {
        input,
        report,
        stock,
        diagnostics,
        files,
        ops,
    })
}

/// Test-only record of the in-process material each operation's strategy is given.
#[cfg(test)]
pub(crate) mod tests_hook {
    use pathcraft_strategy::Context;
    use pathcraft_strategy::material::InProcess;
    use std::cell::RefCell;
    use std::sync::Arc;

    thread_local! {
        static SEEN: RefCell<Vec<(String, Option<Arc<InProcess>>)>> = const { RefCell::new(Vec::new()) };
        static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    }

    /// The frame an operation was planned in: its stock, `safe_z` and its 3D part's bounding box
    /// there.
    #[derive(Debug, Clone)]
    pub(crate) struct Frame {
        pub(crate) op_id: String,
        pub(crate) stock: pathcraft_geom::Aabb3,
        pub(crate) safe_z: f64,
        pub(crate) solid: Option<pathcraft_geom::Aabb3>,
    }

    pub(crate) fn record(op_id: &str, c: &Context) {
        SEEN.with(|s| s.borrow_mut().push((op_id.to_owned(), c.material.clone())));
        FRAMES.with(|s| {
            s.borrow_mut().push(Frame {
                op_id: op_id.to_owned(),
                stock: c.stock,
                safe_z: c.safe_z,
                solid: c.solid.as_ref().map(|m| m.bbox()),
            })
        });
    }

    /// The frames recorded on this thread since the last call.
    pub(crate) fn take_frames() -> Vec<Frame> {
        FRAMES.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    /// What was recorded on this thread since the last call.
    pub(crate) fn take() -> Vec<(String, Option<Arc<InProcess>>)> {
        SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }
}
