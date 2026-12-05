//! `toolpath.generate`: strategy and linking into a validated IR program (the first stage of
//! `job.run`).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use crate::code;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::pipeline::OpSummary;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

pub struct Generate;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateParams {
    /// Path of the job file. Give this or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session, with its unsaved edits. Give this, `path` or `job`.
    #[serde(default)]
    pub session: bool,
    /// The job itself. Give this or `path`.
    #[serde(default)]
    pub job: Option<serde_json::Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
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
                   needs the post and the verifier, which `job.run` adds. Call it to check that \
                   every operation plans, and how long its moves are, before a full run; \
                   `view.scene` then draws the program. Returns, per operation, its chains, \
                   rapid and feed moves and their lengths (mm), and the setup's safe Z.\n\n\
                   Errors: `io` when a part file cannot be read (missing, or outside the MCP \
                   server's workspace roots); `part_changed` when a part file's SHA-256 is not \
                   the job's (set `/parts/<i>/source/sha256` to the hash the message gives, with \
                   `job.edit`, if the new file is meant); `invalid_job`; an operation that \
                   cannot be planned fails with its strategy's error code \
                   (`unsupported`, for example), located at the operation: change its geometry, tool or \
                   parameters."
                    .into(),
            read_only: true,
            examples: vec![Example {
                before: vec![],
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
                session: p.session,
            },
        )?;
        let g = pipeline::generate(ctx, &loaded, p.setup.as_deref())?;
        let value = GenerateSummary {
            setup: g.setup_id.clone(),
            safe_z: g.start.p.z,
            operations: g.summaries,
        };
        ctx.session.programs.insert(loaded.label(), g.program);
        // This program is not posted: no G-code lines belong to it.
        ctx.session.program_lines.remove(&loaded.label());
        Ok(Output {
            value,
            diagnostics: g.diagnostics,
        })
    }
}

/// `toolpath.plans` (M2g.3): which operations' plans the session holds.
pub struct Plans;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlansParams {
    /// Path of the job file. Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session, with its unsaved edits.
    #[serde(default)]
    pub session: bool,
    /// The job itself.
    #[serde(default)]
    pub job: Option<serde_json::Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OpPlan {
    /// The operation's id.
    pub id: String,
    /// `held`: the session holds its plan, and the next calculation takes it; `to_plan`: the
    /// next calculation plans it; `disabled`: switched off, not planned.
    pub state: pipeline::PlanState,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlansSummary {
    pub setup: String,
    /// Every operation of the setup, in run order.
    pub operations: Vec<OpPlan>,
}

impl Command for Plans {
    const ID: &'static str = "toolpath.plans";
    type Params = PlansParams;
    type Output = PlansSummary;

    fn docs() -> CommandDocs {
        let job = || {
            crate::commands::job::example_job_with(|v| {
                // Faced 1 mm down without a part: nothing to load.
                v["parts"] = serde_json::json!([]);
                v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "bottom": -1 });
            })
        };
        CommandDocs {
            summary: "Which operations of one setup the next calculation plans again.".into(),
            body: "For the job as it stands, says per operation of the setup whether the \
                   session holds its strategy plan (`held`), which the next `job.run` or \
                   `toolpath.generate` takes instead of planning, or plans it (`to_plan`: \
                   never planned, or something its strategy reads changed since: its \
                   parameters, its tool, the stock, the part, or for an operation that reads \
                   the material left by those before it, any of those). Switched-off \
                   operations are `disabled`. An operation's feeds, the machine, linking and \
                   the post are not part of its plan: a change of those leaves it `held`, \
                   though the program still needs posting and verifying again. Plans nothing \
                   and writes nothing; imports the parts as a calculation does. Call it after \
                   an edit to see which operations it made out of date.\n\n\
                   Errors: those of `toolpath.generate` before planning: `io`, \
                   `part_changed`, `invalid_job`, `unknown_reference` for a setup the job \
                   does not have."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    before: vec![],
                    title: "Nothing calculated yet: every operation is to plan".into(),
                    params: serde_json::json!({ "job": job() }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "setup": "top",
                        "operations": [{ "id": "op-1", "state": "to_plan" }]
                    }))),
                },
                Example {
                    before: vec![crate::Call {
                        command: "toolpath.generate".into(),
                        params: serde_json::json!({ "job": job() }),
                    }],
                    title: "After a calculation, the same job's plans are held".into(),
                    params: serde_json::json!({ "job": job() }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "setup": "top",
                        "operations": [{ "id": "op-1", "state": "held" }]
                    }))),
                },
                Example {
                    before: vec![],
                    title: "A job whose part file is missing".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job() }),
                    expect: Expect::Error(code::IO.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: PlansParams) -> Result<Output<PlansSummary>, CommandError> {
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        let (setup, states) = pipeline::plan_states(ctx, &loaded, p.setup.as_deref())?;
        Ok(Output {
            value: PlansSummary {
                setup,
                operations: states
                    .into_iter()
                    .map(|(id, state)| OpPlan { id, state })
                    .collect(),
            },
            diagnostics: Vec::new(),
        })
    }
}
