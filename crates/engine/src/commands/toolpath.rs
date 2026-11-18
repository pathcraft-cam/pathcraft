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
