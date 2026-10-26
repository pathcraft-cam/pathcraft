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
use crate::load::load_part;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Axis;
use pathcraft_job::Machine;
use pathcraft_linking::LinkParams;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::Context;
use pathcraft_strategy::StrategyError;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;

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
    /// The first operation's context: stock, WCS origin and safe_z of the setup.
    pub context: Context,
    /// Parts in the job frame, by id.
    pub parts: BTreeMap<String, PartGeom>,
    pub summaries: Vec<OpSummary>,
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) fn strategy_error(loaded: &Loaded, e: StrategyError) -> CommandError {
    CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer))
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
    let mut parts = BTreeMap::new();
    for (i, part) in loaded.job.parts.iter().enumerate() {
        let (mesh, d) = load_part(ctx, loaded, i, part, true)?;
        diagnostics.extend(d);
        parts.insert(part.id.clone(), mesh);
    }
    Ok(parts)
}

/// The context of a setup's first operation (stock, WCS origin and safe_z are per setup).
pub(crate) fn setup_context(
    loaded: &Loaded,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<Context, CommandError> {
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
    Context::from_job(&loaded.job, setup, 0, &bbox).map_err(|e| strategy_error(loaded, e))
}

pub(crate) fn generate(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
) -> Result<Generated, CommandError> {
    let job = &loaded.job;
    let mut diagnostics = Vec::new();
    let setup_index = setup_index(loaded, setup)?;
    let setup = job
        .setups
        .get(setup_index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let parts = load_parts(ctx, loaded, &mut diagnostics)?;
    let first = setup_context(loaded, setup_index, &parts)?;
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    let spinup = job
        .resolve_machine(&ctx.machines)
        .map_or(0.0, |m| m.spindle.spinup_s);

    // The program starts on the clearance surface above the WCS origin (architecture §4).
    let start = Pose::new(Vec3::new(0.0, 0.0, first.safe_z), UnitVec3::Z);
    let mut at = start;
    let mut blocks = Vec::new();
    let mut summaries = Vec::new();
    let mut current_tool: Option<String> = None;
    for (j, op) in setup.operations.iter().enumerate() {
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
        let fail = |e: StrategyError| strategy_error(loaded, e);
        let mut c = Context::from_job(job, setup_index, j, &bbox).map_err(fail)?;
        if let Some(p) = op_part(job, op).and_then(|id| parts.get(id)) {
            c.planar = planar_in_workpiece(p, c.wcs_origin).map_err(|e| {
                CommandError::new(
                    code::INVALID_JOB,
                    format!("the drawing in the workpiece frame: {e}"),
                )
                .at(loaded.locate(&format!("{}/geometry/part", c.op_pointer)))
            })?;
        }
        let plan = pathcraft_strategy::plan(&op.kind, &c).map_err(fail)?;
        for d in &plan.diagnostics {
            let severity = match d.severity {
                pathcraft_strategy::Severity::Warning => Severity::Warning,
                pathcraft_strategy::Severity::Info => Severity::Info,
            };
            diagnostics.push(Diagnostic::new(
                severity,
                d.code,
                d.message.clone(),
                Some(loaded.locate(&d.pointer)),
            ));
        }
        let params = LinkParams {
            op_pointer: c.op_pointer.clone(),
            setup_pointer: c.setup_pointer.clone(),
            safe_z: c.safe_z,
            feeds: op.feeds,
            linking: op.linking.clone(),
            ramp_limit: c.tool.ramp_limit(),
            tool_radius: c.tool.effective_diameter() / 2.0,
        };
        let linked = pathcraft_linking::link(&plan.toolpath, &params, at).map_err(fail)?;
        let mut items = Vec::new();
        if current_tool.as_deref() != Some(op.tool.as_str()) {
            items.push(Item::ToolChange {
                tool: op.tool.clone(),
                number: c.tool.number,
            });
            current_tool = Some(op.tool.clone());
        }
        items.push(Item::Spindle {
            rpm: op.feeds.rpm,
            dir: SpindleDir::Cw,
        });
        if spinup > 0.0 {
            items.push(Item::Dwell { seconds: spinup });
        }
        summaries.push(summarize(
            &op.id,
            plan.toolpath.chains.len(),
            at,
            &linked.items,
        ));
        items.extend(linked.items);
        at = linked.end;
        blocks.push(Block {
            source: OpRef {
                op_id: op.id.clone(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items,
        });
    }
    if let Some(last) = blocks.last_mut() {
        last.items.push(Item::Spindle {
            rpm: 0.0,
            dir: SpindleDir::Off,
        });
    }
    let program = Program {
        setup: setup.id.clone(),
        blocks,
    };
    pathcraft_ir::validate(&program, start).map_err(|errs| {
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
    })?;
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

fn summarize(op: &str, chains: usize, from: Pose, items: &[Item]) -> OpSummary {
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
            let len = (m.to.p - at).length();
            match m.kind {
                MoveKind::Rapid => {
                    s.rapids += 1;
                    s.rapid_length += len;
                }
                MoveKind::Feed { .. } => {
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

/// The posted files of a setup, with the dialect they were written for.
pub(crate) fn post(
    loaded: &Loaded,
    machine: &Machine,
    g: &Generated,
) -> Result<(Vec<pathcraft_post::PostedFile>, pathcraft_post::Dialect), CommandError> {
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
    let files = pathcraft_post::post(&pathcraft_post::PostInput {
        program: &g.program,
        start: g.start,
        safe_z: g.context.safe_z,
        machine,
        dialect: &dialect,
        wcs: setup.wcs.register,
        job_name: &loaded.job.meta.name,
        tool_names: &tool_names,
    })
    .map_err(|e| {
        let mut err = CommandError::new(e.code, e.to_string());
        if let Some(op) = e.op_id {
            err = err.at(Location::Op { op_id: op });
        }
        err
    })?;
    Ok((files, dialect))
}

/// The id of an operation's part: its own, or the job's only part (as `Context::from_job`).
fn op_part<'a>(job: &'a pathcraft_job::Job, op: &'a pathcraft_job::Operation) -> Option<&'a str> {
    match (&op.geometry.part, job.parts.as_slice()) {
        (Some(id), _) => Some(id.as_str()),
        (None, [only]) => Some(only.id.as_str()),
        _ => None,
    }
}

/// A drawing's curves moved into the workpiece frame (XY by minus the WCS origin); `None` for a
/// solid.
fn planar_in_workpiece(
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

/// The oracle's plain inputs for one setup (oracle.md §1: the oracle never sees the job).
pub(crate) fn verify_input(
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    context: &Context,
    parts: &BTreeMap<String, PartGeom>,
    start: Pose,
) -> Result<pathcraft_oracle::VerifyInput, CommandError> {
    let job = &loaded.job;
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    // The oracle judges one finished shape per setup: `verify_part` (D30), else the operations'
    // one part.
    let part_id = match &s.verify_part {
        Some(id) => id.clone(),
        None => {
            let mut ids: Vec<&String> = s
                .operations
                .iter()
                .filter_map(|o| o.geometry.part.as_ref())
                .collect();
            ids.sort();
            ids.dedup();
            match (ids.as_slice(), job.parts.as_slice()) {
                ([one], _) => (*one).clone(),
                ([], [only]) => only.id.clone(),
                _ => {
                    return Err(CommandError::new(
                        code::UNSUPPORTED,
                        "verification needs exactly one part per setup in this build; name the finished shape with `verify_part`",
                    )
                    .at(loaded.locate(&format!("/setups/{setup}"))));
                }
            }
        }
    };
    let mesh = match parts.get(&part_id) {
        Some(PartGeom::Solid(m)) => m,
        Some(PartGeom::Drawing { .. }) => {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "part `{part_id}` is a 2D drawing; the oracle checks against a 3D part. Set the setup's `verify_part` to an STL of the finished shape (deriving one from the drawing comes with roadmap M1.16)"
                ),
            )
            .at(loaded.locate(&format!("/setups/{setup}/verify_part"))));
        }
        None => {
            return Err(CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!("no geometry for part `{part_id}`"),
            ));
        }
    };
    let o = context.wcs_origin;
    let part = Mesh::new(
        mesh.vertices().iter().map(|&v| v - o).collect(),
        mesh.triangles().to_vec(),
    )
    .map_err(|e| CommandError::new(code::IMPORT_FAILED, format!("part in the WCS: {e}")))?;

    let profile = match machine.controller.dialect.as_str() {
        "grbl-1.1" => pathcraft_gcode::Profile::grbl_1_1(),
        other => {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!("no reader profile for controller dialect `{other}`"),
            ));
        }
    };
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
    let allowance = |f: fn(&pathcraft_job::Heights) -> Option<f64>| {
        s.operations
            .iter()
            .filter_map(|o| f(&o.heights))
            .fold(0.0, f64::max)
    };
    let tolerances = pathcraft_oracle::Tolerances::owner().map_err(|e| {
        CommandError::new(code::INVALID_TOOLPATH, format!("oracle tolerances: {e}"))
    })?;
    Ok(pathcraft_oracle::VerifyInput {
        part,
        stock: pathcraft_oracle::StockShape::Box {
            min: context.stock.min,
            max: context.stock.max,
        },
        dialect: profile,
        tools: job
            .tools
            .iter()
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
            scallop_max: tolerances.scallop_max_default_mm,
            clearance: pathcraft_oracle::Clearance::Plane { z: context.safe_z },
            rapid_policy: pathcraft_oracle::RapidPolicy::Retract,
            ignore_regions: vec![],
        },
        resolution: pathcraft_oracle::Resolution::owner(&tolerances),
        start: start.p,
        tessellation_tol: None,
    })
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

/// The report as JSON for command output.
pub(crate) fn report_value(report: &pathcraft_oracle::Report) -> serde_json::Value {
    serde_json::from_str(&report.to_json()).unwrap_or(serde_json::Value::Null)
}

/// A setup generated, posted and judged by the oracle; nothing is written yet.
pub(crate) struct Checked {
    pub generated: Generated,
    pub dialect: String,
    /// The file names the report uses (`T1`, `T2`, …), one per posted file.
    pub names: Vec<String>,
    /// The posted programs by T number.
    pub files: Vec<(u32, String)>,
    pub input: pathcraft_oracle::VerifyInput,
    pub report: pathcraft_oracle::Report,
    /// The oracle's final stock model; `None` when it could not model the stock.
    pub stock: Option<pathcraft_oracle::heightmap::Heightmap>,
}

/// Generate, post and verify one setup (`job.run`, `sim.render_png`).
pub(crate) fn check_setup(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
) -> Result<Checked, CommandError> {
    let g = generate(ctx, loaded, setup)?;
    let machine = machine(ctx, loaded)?;
    let (posted, dialect) = post(loaded, machine, &g)?;
    let input = verify_input(
        loaded,
        machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )?;
    let names: Vec<String> = posted.iter().map(|f| format!("T{}", f.tool)).collect();
    let program_files: Vec<pathcraft_oracle::ProgramFile> = posted
        .iter()
        .zip(&names)
        .map(|(f, n)| pathcraft_oracle::ProgramFile {
            name: n.clone(),
            text: f.text.clone().into_bytes(),
            tool: Some(f.tool),
        })
        .collect();
    let (report, stock) = pathcraft_oracle::verify_sequence_with_stock(&program_files, &input);
    Ok(Checked {
        generated: g,
        dialect: dialect.id.to_owned(),
        names,
        files: posted.into_iter().map(|f| (f.tool, f.text)).collect(),
        input,
        report,
        stock,
    })
}

/// G-code files judged by the oracle against a setup (`gcode.verify`, `sim.render_png`).
pub(crate) struct CheckedFiles {
    pub input: pathcraft_oracle::VerifyInput,
    pub report: pathcraft_oracle::Report,
    pub stock: Option<pathcraft_oracle::heightmap::Heightmap>,
    /// Import diagnostics of the parts, then the report as diagnostics.
    pub diagnostics: Vec<Diagnostic>,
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
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let setup = setup_index(loaded, setup)?;
    let parts = load_parts(ctx, loaded, &mut diagnostics)?;
    let context = setup_context(loaded, setup, &parts)?;
    let machine = machine(ctx, loaded)?;
    let start = Pose::new(Vec3::new(0.0, 0.0, context.safe_z), UnitVec3::Z);
    let input = verify_input(loaded, machine, setup, &context, &parts, start)?;
    let mut files = Vec::new();
    for (i, path) in gcode.iter().enumerate() {
        files.push(pathcraft_oracle::ProgramFile {
            name: path.clone(),
            text: ctx.read(path)?,
            tool: tools.get(i).copied(),
        });
    }
    let (report, stock) = pathcraft_oracle::verify_sequence_with_stock(&files, &input);
    diagnostics.extend(report_diagnostics(&report, gcode));
    Ok(CheckedFiles {
        input,
        report,
        stock,
        diagnostics,
    })
}
