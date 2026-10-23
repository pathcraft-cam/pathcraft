//! `toolpath.generate`: strategy and linking into a validated IR program (the first half of the
//! `job.run` pipeline; post and verification follow with M0.5 and M0.7).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::Severity;
use crate::code;
use crate::load::JobSource;
use crate::load::Loaded;
use crate::load::load_job;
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
use pathcraft_linking::LinkParams;
use pathcraft_strategy::Context;
use pathcraft_strategy::StrategyError;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;

pub struct Generate;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateParams {
    /// Path of the job file. Give this or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// The job itself. Give this or `path`.
    #[serde(default)]
    pub job: Option<serde_json::Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
}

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

#[derive(Debug, Serialize, JsonSchema)]
pub struct GenerateSummary {
    pub setup: String,
    /// `safe_z` of the setup in the workpiece frame, mm.
    pub safe_z: f64,
    pub operations: Vec<OpSummary>,
}

impl Command for Generate {
    const ID: &'static str = "toolpath.generate";
    type Params = GenerateParams;
    type Output = GenerateSummary;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary:
                "Generate the toolpath of one setup: every enabled operation, linked and checked."
                    .into(),
            body:
                "Imports the parts (a part whose sha256 differs from the job is an error), plans \
                   each enabled operation, links it with the strict rapid policy and checks the \
                   result with `ir::validate`. The program stays in the session; writing G-code \
                   needs the post and the verifier, which `job.run` adds."
                    .into(),
            read_only: true,
            examples: vec![Example {
                title: "A job whose part file is missing".into(),
                params: serde_json::json!({ "job": crate::commands::job::example_job() }),
                expect: Expect::Error(code::IO.into()),
            }],
        }
    }

    fn run(ctx: &mut Ctx, p: GenerateParams) -> Result<Output<GenerateSummary>, CommandError> {
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
            },
        )?;
        let job = &loaded.job;
        let mut diagnostics = Vec::new();

        let setup_index = match &p.setup {
            Some(id) => job.setups.iter().position(|s| &s.id == id).ok_or_else(|| {
                CommandError::new(code::UNKNOWN_REFERENCE, format!("no setup `{id}`")).at(
                    Location::Param {
                        pointer: "/setup".into(),
                    },
                )
            })?,
            None if job.setups.len() == 1 => 0,
            None => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    format!(
                        "the job has {} setups; name one with `setup`",
                        job.setups.len()
                    ),
                )
                .at(Location::Param {
                    pointer: "/setup".into(),
                }));
            }
        };
        let setup = job
            .setups
            .get(setup_index)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;

        let mut boxes = BTreeMap::new();
        for (i, part) in job.parts.iter().enumerate() {
            let (mesh, d) = load_part(ctx, &loaded, i, part, true)?;
            diagnostics.extend(d);
            boxes.insert(part.id.clone(), mesh.bbox());
        }
        let bbox = |id: &str| -> Option<Aabb3> { boxes.get(id).copied() };
        let machine = job.resolve_machine(&ctx.machines);
        let spinup = machine.map_or(0.0, |m| m.spindle.spinup_s);

        let mut blocks = Vec::new();
        let mut summaries = Vec::new();
        let mut start: Option<Pose> = None;
        let mut at: Option<Pose> = None;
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
            let fail = |e: StrategyError| strategy_error(&loaded, e);
            let c = Context::from_job(job, setup_index, j, &bbox).map_err(fail)?;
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
            // The program starts on the clearance surface above the WCS origin (architecture §4).
            let from = *at.get_or_insert(Pose::new(Vec3::new(0.0, 0.0, c.safe_z), UnitVec3::Z));
            start.get_or_insert(from);
            let params = LinkParams {
                op_pointer: c.op_pointer.clone(),
                setup_pointer: c.setup_pointer.clone(),
                safe_z: c.safe_z,
                feeds: op.feeds,
                linking: op.linking.clone(),
            };
            let linked = pathcraft_linking::link(&plan.toolpath, &params, from).map_err(fail)?;

            let mut items = Vec::new();
            if current_tool.as_deref() != Some(op.tool.as_str()) {
                let number = c.tool.number;
                items.push(Item::ToolChange {
                    tool: op.tool.clone(),
                    number,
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
                from,
                &linked.items,
            ));
            items.extend(linked.items);
            at = Some(linked.end);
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
        let start = start.unwrap_or(Pose::new(Vec3::ZERO, UnitVec3::Z));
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
        ctx.session.programs.insert(loaded.label(), program);
        Ok(Output {
            value: GenerateSummary {
                setup: setup.id.clone(),
                safe_z: start.p.z,
                operations: summaries,
            },
            diagnostics,
        })
    }
}

fn strategy_error(loaded: &Loaded, e: StrategyError) -> CommandError {
    CommandError::new(e.code, e.message).at(loaded.locate(&e.pointer))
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
