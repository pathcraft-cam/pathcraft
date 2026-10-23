//! `job.run` (generate, post, verify, write) and `gcode.verify` (verify a G-code file against a
//! job). A program with a `block` finding is never written (golden rule 1, architecture §13).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::code;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

pub const VERIFICATION_FAILED: &str = "verification_failed";

pub struct Run;
pub struct Verify;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunParams {
    /// Path of the job file. Give this or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// The job itself. Give this or `path`.
    #[serde(default)]
    pub job: Option<Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// Where to write the program. With one file per tool, `out.nc` becomes `out.T1.nc`,
    /// `out.T2.nc`, …. Without it nothing is written and the text is returned.
    #[serde(default)]
    pub output: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RunFile {
    pub tool: u32,
    /// Where it was written, when `output` was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub sha256: String,
    pub lines: usize,
    /// The program, when nothing was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RunResult {
    pub setup: String,
    pub dialect: String,
    pub files: Vec<RunFile>,
    /// The oracle's report (oracle.md §2); `pass` is true here, or the command fails.
    pub report: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyParams {
    /// The G-code files of the setup, in order (one per tool for split files).
    pub gcode: Vec<String>,
    /// The T number loaded for each file, in the same order; default: the job's only tool, or
    /// the file's own M6.
    #[serde(default)]
    pub tools: Vec<u32>,
    /// Path of the job file the program belongs to. Give this or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// The job itself. Give this or `path`.
    #[serde(default)]
    pub job: Option<Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct VerifyResult {
    pub pass: bool,
    pub report: Value,
}

/// `out.nc` -> `out.T2.nc` (one file per tool).
fn file_name(output: &str, tool: u32, many: bool) -> String {
    if !many {
        return output.to_owned();
    }
    let sep = output.rfind(['/', '\\']).map_or(0, |i| i + 1);
    match output.get(sep..).and_then(|name| name.rfind('.')) {
        Some(dot) if dot > 0 => {
            let at = sep + dot;
            format!(
                "{}.T{tool}{}",
                output.get(..at).unwrap_or(output),
                output.get(at..).unwrap_or("")
            )
        }
        _ => format!("{output}.T{tool}"),
    }
}

/// Writes the files only when the report has no `block` finding; otherwise the command fails
/// with every finding and nothing is written.
pub(crate) fn write_if_verified(
    ctx: &mut Ctx,
    report: &pathcraft_oracle::Report,
    names: &[String],
    files: &[(u32, String)],
    output: Option<&str>,
) -> Result<Vec<RunFile>, CommandError> {
    if !report.pass {
        let blocks = report
            .findings
            .iter()
            .filter(|f| f.severity == pathcraft_oracle::Severity::Block)
            .count();
        let mut e = CommandError::new(
            VERIFICATION_FAILED,
            format!("the oracle found {blocks} blocking problem(s); no file was written"),
        );
        e.diagnostics = pipeline::report_diagnostics(report, names);
        e.location = e.diagnostics.iter().find_map(|d| d.location.clone());
        return Err(e);
    }
    let many = files.len() > 1;
    let mut out = Vec::new();
    // Every file is verified before any is written; a failed write leaves earlier files, which
    // are each complete and verified.
    for (tool, text) in files {
        let path = output.map(|o| file_name(o, *tool, many));
        if let Some(p) = &path {
            ctx.host.write(p, text.as_bytes()).map_err(|e| {
                CommandError::new(code::IO, e).at(Location::File {
                    path: p.clone(),
                    pointer: None,
                    line: None,
                    column: None,
                })
            })?;
        }
        out.push(RunFile {
            tool: *tool,
            sha256: sha256::hex(text.as_bytes()),
            lines: text.lines().count(),
            text: path.is_none().then(|| text.clone()),
            path,
        });
    }
    Ok(out)
}

impl Command for Run {
    const ID: &'static str = "job.run";
    type Params = RunParams;
    type Output = RunResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary:
                "Generate, post and verify a setup; write the G-code only if the oracle passes it."
                    .into(),
            body: "The pipeline: strategy and linking (as `toolpath.generate`), the post for the \
                   machine's controller, then the oracle on the posted text, all files of a split \
                   job as one sequence on one stock. A `block` finding fails the command with \
                   `verification_failed` and every finding as a diagnostic, and nothing is \
                   written; there is no way to skip verification. `warn` findings come back as \
                   warnings with the written program."
                .into(),
            read_only: false,
            examples: vec![Example {
                title: "A job whose part file is missing".into(),
                params: serde_json::json!({ "job": crate::commands::job::example_job(), "output": "out.nc" }),
                expect: Expect::Error(code::IO.into()),
            }],
        }
    }

    fn run(ctx: &mut Ctx, p: RunParams) -> Result<Output<RunResult>, CommandError> {
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
            },
        )?;
        let g = pipeline::generate(ctx, &loaded, p.setup.as_deref())?;
        let machine = pipeline::machine(ctx, &loaded)?;
        let (posted, dialect) = pipeline::post(&loaded, machine, &g)?;
        let input = pipeline::verify_input(
            &loaded,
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
        let report = pathcraft_oracle::verify_sequence(&program_files, &input);
        let files: Vec<(u32, String)> = posted.iter().map(|f| (f.tool, f.text.clone())).collect();
        let written = write_if_verified(ctx, &report, &names, &files, p.output.as_deref())?;
        let mut diagnostics = g.diagnostics;
        diagnostics.extend(
            pipeline::report_diagnostics(&report, &names)
                .into_iter()
                .filter(|d| d.severity != crate::Severity::Error),
        );
        ctx.session.programs.insert(loaded.label(), g.program);
        Ok(Output {
            value: RunResult {
                setup: g.setup_id,
                dialect: dialect.id.to_owned(),
                files: written,
                report: pipeline::report_value(&report),
            },
            diagnostics,
        })
    }
}

impl Command for Verify {
    const ID: &'static str = "gcode.verify";
    type Params = VerifyParams;
    type Output = VerifyResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Verify G-code files against a job's part, stock, tools and machine.".into(),
            body: "Reads the files strictly with the machine's controller profile and runs the \
                   oracle (oracle.md) on them as one sequence. A failed verification is a result \
                   (`pass: false`, every finding a diagnostic), not a command error. Works for \
                   PathCraft output, hand edits and files from other programs."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "No files".into(),
                params: serde_json::json!({ "gcode": [], "job": crate::commands::job::example_job() }),
                expect: Expect::Error(code::INVALID_PARAMS.into()),
            }],
        }
    }

    fn run(ctx: &mut Ctx, p: VerifyParams) -> Result<Output<VerifyResult>, CommandError> {
        if p.gcode.is_empty() {
            return Err(
                CommandError::new(code::INVALID_PARAMS, "give at least one G-code file").at(
                    Location::Param {
                        pointer: "/gcode".into(),
                    },
                ),
            );
        }
        if !p.tools.is_empty() && p.tools.len() != p.gcode.len() {
            return Err(
                CommandError::new(code::INVALID_PARAMS, "give one tool per file, or none").at(
                    Location::Param {
                        pointer: "/tools".into(),
                    },
                ),
            );
        }
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
            },
        )?;
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        let setup = pipeline::setup_index(&loaded, p.setup.as_deref())?;
        let parts = pipeline::load_parts(ctx, &loaded, &mut diagnostics)?;
        let context = pipeline::setup_context(&loaded, setup, &parts)?;
        let machine = pipeline::machine(ctx, &loaded)?;
        let start = pathcraft_geom::Pose::new(
            pathcraft_geom::Vec3::new(0.0, 0.0, context.safe_z),
            pathcraft_geom::UnitVec3::Z,
        );
        let input = pipeline::verify_input(&loaded, machine, setup, &context, &parts, start)?;
        let mut files = Vec::new();
        for (i, path) in p.gcode.iter().enumerate() {
            files.push(pathcraft_oracle::ProgramFile {
                name: path.clone(),
                text: ctx.read(path)?,
                tool: p.tools.get(i).copied(),
            });
        }
        let report = pathcraft_oracle::verify_sequence(&files, &input);
        diagnostics.extend(pipeline::report_diagnostics(&report, &p.gcode));
        Ok(Output {
            value: VerifyResult {
                pass: report.pass,
                report: pipeline::report_value(&report),
            },
            diagnostics,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_file_names() {
        assert_eq!(file_name("out.nc", 1, false), "out.nc");
        assert_eq!(file_name("out.nc", 2, true), "out.T2.nc");
        assert_eq!(file_name("dir.v2/out", 3, true), "dir.v2/out.T3");
        assert_eq!(file_name(".hidden", 1, true), ".hidden.T1");
    }
}
