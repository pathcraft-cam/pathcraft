//! `job.run` (generate, post, verify, write) and `gcode.verify` (verify a G-code file against a
//! job). A program with a `block` finding is never written (golden rule 1, architecture §13).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::code;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use crate::verified::Judged;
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
    /// True: the job open in the session, with its unsaved edits. Give this, `path` or `job`.
    #[serde(default)]
    pub session: bool,
    /// The job itself. Give this or `path`.
    #[serde(default)]
    pub job: Option<Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// Where to write the program. With one file per tool, `out.nc` becomes `out.T1.nc`,
    /// `out.T2.nc`, …; when a tool comes back later in the setup, every file says where it is in
    /// the order to run them: `out.1.T1.nc`, `out.2.T2.nc`, `out.3.T1.nc`. Without it nothing
    /// is written and the text is returned.
    #[serde(default)]
    pub output: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RunFile {
    /// The file's name, the one rule for naming a program's files: `T1`, `T2`, … when every
    /// tool has one file; `1.T1`, `2.T2`, `3.T1` when a tool comes back. The oracle's report
    /// (`report.files[].name`) and the written path (`out.<name>.nc`, when there are several
    /// files) use it too.
    pub name: String,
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
    /// The lines each operation wrote in `files`, in program order: a finding's `file` and
    /// `line` name its operation. `sim.render_png` returns the same for a failing program.
    pub ops: Vec<pipeline::OpLines>,
    /// How long the program runs on the job's machine, in total, per kind of motion and per
    /// operation (`engine::cycle_time`): beside the oracle's report, never part of it. Absent,
    /// with a warning that says why, when the program cannot be estimated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cycle_time: Option<crate::cycle_time::CycleTime>,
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
    /// True: the job open in the session, with its unsaved edits. Give this, `path` or `job`.
    #[serde(default)]
    pub session: bool,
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
    /// The oracle's report (oracle.md §2), with the radial engagement per operation when the
    /// files are the job's own program (`ops`), else for the whole program.
    pub report: Value,
    /// The lines each operation wrote in the files, as for `job.run`, when they are the program
    /// the job posts for the setup byte for byte; empty, with the info `lines_not_attributed`,
    /// otherwise.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<pipeline::OpLines>,
    /// How long the files run on the job's machine (`engine::cycle_time`), whether or not they
    /// pass: beside the oracle's report, never part of it. Absent, with a warning that says
    /// why, when they cannot be estimated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cycle_time: Option<crate::cycle_time::CycleTime>,
}

/// `out.nc` -> `out.T2.nc`: the path of the file named `name` (`verified::file_labels`) of a
/// program of several files; a program of one file is written to `output` itself.
fn file_name(output: &str, name: Option<&str>) -> String {
    let Some(name) = name else {
        return output.to_owned();
    };
    let sep = output.rfind(['/', '\\']).map_or(0, |i| i + 1);
    match output.get(sep..).and_then(|file| file.rfind('.')) {
        Some(dot) if dot > 0 => {
            let at = sep + dot;
            format!(
                "{}.{name}{}",
                output.get(..at).unwrap_or(output),
                output.get(at..).unwrap_or("")
            )
        }
        _ => format!("{output}.{name}"),
    }
}

/// The path of each file of a program written to `output`, in the files' order. No two files
/// share a path: a second write to one path would replace a verified file with another, and the
/// disk would hold fewer files than the oracle passed.
fn file_paths(output: &str, names: &[String]) -> Result<Vec<String>, CommandError> {
    let many = names.len() > 1;
    let paths: Vec<String> = names
        .iter()
        .map(|n| file_name(output, many.then_some(n.as_str())))
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    match paths.iter().find(|p| !seen.insert(p.as_str())) {
        None => Ok(paths),
        Some(twice) => Err(CommandError::new(
            code::IO,
            format!("two files of the program would be written to {twice}; no file was written"),
        )
        .at(Location::File {
            path: twice.clone(),
            pointer: None,
            line: None,
            column: None,
        })),
    }
}

/// How many blocking findings `report` has, listed or not: the counts of every kind whose
/// listed findings block (the report lists only the worst of each kind), at least the listed.
pub(crate) fn blocking_count(report: &pathcraft_oracle::Report) -> u64 {
    let block = pathcraft_oracle::Severity::Block;
    let listed = report.blocking().count() as u64;
    let counted = report
        .counts
        .iter()
        .filter(|(code, _)| {
            report
                .findings
                .iter()
                .any(|f| f.code == **code && f.severity == block)
        })
        .fold(0u64, |n, (_, c)| n.saturating_add(*c));
    counted.max(listed)
}

/// Writes the files (or returns their text) only when the oracle passed them; otherwise the
/// command fails with every finding and nothing is written.
pub(crate) fn write_if_verified(
    ctx: &mut Ctx,
    judged: &Judged,
    output: Option<&str>,
) -> Result<Vec<RunFile>, CommandError> {
    let (report, names) = (judged.report(), judged.names());
    let Some(verified) = judged.verified() else {
        let blocks = blocking_count(report);
        let mut e = CommandError::new(
            VERIFICATION_FAILED,
            format!("the oracle found {blocks} blocking problem(s); no file was written"),
        );
        e.diagnostics = pipeline::report_diagnostics(report, names);
        e.location = e.diagnostics.iter().find_map(|d| d.location.clone());
        return Err(e);
    };
    let files = verified.files();
    if files.len() != verified.names().len() {
        return Err(CommandError::new(
            code::IO,
            "the program's files and their names differ in number; no file was written",
        ));
    }
    // Every path is known, and distinct, before the first write.
    let paths: Vec<Option<String>> = match output {
        Some(o) => file_paths(o, verified.names())?
            .into_iter()
            .map(Some)
            .collect(),
        None => vec![None; files.len()],
    };
    let mut out = Vec::new();
    // Every file is verified before any is written; a failed write leaves earlier files, which
    // are each complete and verified.
    for (((tool, text), path), name) in files.iter().zip(paths).zip(verified.names()) {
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
            name: name.clone(),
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
                   warnings with the written program. The report's `engagement` gives each \
                   operation's largest radial engagement and where it is, on the lines `ops` \
                   names; an operation whose kind declares an engagement target gets the \
                   warning `engagement_over_target` above it. `cycle_time` is the program's estimated \
                   run time on the machine (per-axis feed and acceleration limits, trapezoidal \
                   profiles, corner speeds), in total, per kind of motion and per operation; it \
                   is beside the oracle's report, not part of it. A setup that turns the part \
                   on a rotary axis (`workholding: rotary`) is posted with its rotary words for a \
                   controller whose post writes them (LinuxCNC), the index rotations as `G0` \
                   with the rotary word alone, and judged on the oracle's tri-dexel stock with \
                   its own kinematics, the clearance cylinder and the fixtures of both frames; \
                   its report gives the coverage per face of the part and no `engagement` (an \
                   operation that declares a target gets the warning \
                   `engagement_not_measured`), and its cycle time counts the index \
                   rotations as rapids of the rotary axis. The session keeps the last \
                   judged run per job source and setup: a run whose job, machine and part files \
                   are the same as that one's is not run again, and returns and writes the same \
                   bytes (`engine::reuse`).\n\n\
                   Call it once the job validates. Give the job as `path`, `session: true` (the \
                   open job with its unsaved edits) or inline `job`; with `output` the program \
                   is written there (a file per tool when the machine has no tool changer), \
                   without it nothing is written and each file's `text` comes back. Returns the \
                   files, the oracle's report (`report.pass` is true; `report.counts` counts the \
                   findings by code), the lines of each operation (`ops`) and the cycle time.\n\n\
                   Errors: `verification_failed`: the oracle blocked the program and no file was \
                   written; each diagnostic is a finding with its code, message and file and \
                   line (`sim.render_png` gives the failing run's `ops`, which name the operation \
                   of a line). Change the job where the finding points (the operation's heights, \
                   feeds or geometry, the stock, the fixtures) and run again; never edit the \
                   G-code instead. `invalid_job`: fix the fields the diagnostics point at; an \
                   instance of the setup's `nesting` that reaches beyond the stock is one, \
                   located at its `placement`. `io`: \
                   a part file cannot be read, or the output cannot be written (missing, or \
                   outside the MCP server's workspace roots). `part_changed`: a part file is not \
                   the one the job was made with (its SHA-256 differs from \
                   `/parts/<i>/source/sha256`); if the new file is meant, set that field to the \
                   hash the message gives with `job.edit`. `unsupported`: the job asks for \
                   something this build does not do; a rotary setup needs its `verify_part` or \
                   a 3D part to be verified against, and a controller whose post writes rotary \
                   words."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    before: vec![],
                    title: "A job whose part file is missing".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job(), "output": "out.nc" }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example {
                    before: vec![],
                    title: "A rotary setup on the 4-axis LinuxCNC mill is planned and posted, and needs a 3D part to be verified against".into(),
                    params: serde_json::json!({ "job": rotary_example_job(), "output": "bar.ngc" }),
                    expect: Expect::Error(code::UNSUPPORTED.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: RunParams) -> Result<Output<RunResult>, CommandError> {
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        // The session's judged run when nothing it depends on changed (M2e.11), else a fresh one.
        let c = crate::reuse::checked(ctx, &loaded, p.setup.as_deref())?;
        let g = &c.generated;
        let ops = pipeline::op_lines(&g.program, &c.lines);
        let mut estimate_notes = Vec::new();
        let machine = pipeline::machine(ctx, &loaded)?;
        let limits = crate::cycle_time::Limits::of_machine(machine);
        // Kept for playback (`sim.stock`) whether or not the oracle passed it, so a failing
        // program can be watched; it is never written or returned from there.
        let simulation = c.simulation(limits);
        let cycle_time = if simulation.pass {
            pipeline::cycle_time(
                machine,
                &simulation.files,
                &c.input,
                &ops,
                &mut estimate_notes,
            )
        } else {
            None
        };
        ctx.session
            .simulations
            .insert((loaded.label(), g.setup_id.clone()), simulation);
        let written = write_if_verified(ctx, &c.judged, p.output.as_deref())?;
        let report = c.judged.report();
        let mut diagnostics = g.diagnostics.clone();
        diagnostics.extend(
            pipeline::report_diagnostics(report, c.judged.names())
                .into_iter()
                .filter(|d| d.severity != crate::Severity::Error),
        );
        diagnostics.extend(estimate_notes);
        ctx.session
            .programs
            .insert(loaded.label(), g.program.clone());
        ctx.session.program_lines.insert(
            loaded.label(),
            crate::PostedLines {
                lines: c.lines.clone(),
                names: c.judged.names().to_vec(),
            },
        );
        Ok(Output {
            value: RunResult {
                setup: g.setup_id.clone(),
                dialect: c.dialect.clone(),
                files: written,
                report: pipeline::report_value(report),
                ops,
                cycle_time,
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
                   PathCraft output, hand edits and files from other programs. The report \
                   gives the radial engagement of the cutting moves per operation when the files \
                   are the program the job posts for the setup, byte for byte (the command \
                   generates and posts the job to compare, taking the session's plans where it \
                   has them; `ops` names each operation's lines); for other files it gives the \
                   whole program's, and the info `lines_not_attributed` says why. `cycle_time` \
                   is the files' estimated run time on the job's machine, beside the report. \
                   Call it to check a G-code file before it goes to a machine: a program \
                   PathCraft wrote, after a hand edit, or one from another program. Returns \
                   `pass` and the report; a finding's file and line point into `gcode`.\n\n\
                   Errors: `invalid_params` when `gcode` names no file, or without exactly one \
                   of `path`, `session: true` and `job`; `io` when a G-code or part file cannot \
                   be read (missing, or outside the MCP server's workspace roots); \
                   `invalid_job`: fix the fields the diagnostics point at."
                .into(),
            read_only: true,
            examples: vec![Example {
                before: vec![],
                title: "No files".into(),
                params: serde_json::json!({ "gcode": [], "job": crate::commands::job::example_job() }),
                expect: Expect::Error(code::INVALID_PARAMS.into()),
            }],
        }
    }

    fn run(ctx: &mut Ctx, p: VerifyParams) -> Result<Output<VerifyResult>, CommandError> {
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        let mut c = pipeline::check_files(ctx, &loaded, p.setup.as_deref(), &p.gcode, &p.tools)?;
        let machine = pipeline::machine(ctx, &loaded)?;
        let cycle_time =
            pipeline::cycle_time(machine, &c.files, &c.input, &c.ops, &mut c.diagnostics);
        Ok(Output {
            value: VerifyResult {
                pass: c.report.pass,
                report: pipeline::report_value(&c.report),
                ops: c.ops,
                cycle_time,
            },
            diagnostics: c.diagnostics,
        })
    }
}

/// The library's 4-axis LinuxCNC mill inline, with a 30 mm square bar on its A axis faced at
/// A = 90° and no part (`job.run`'s example).
fn rotary_example_job() -> serde_json::Value {
    let mut machine: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../machines/generic-linuxcnc-4axis-400x300.json"
    ))
    .unwrap_or_default();
    if let Some(m) = machine.as_object_mut() {
        m.remove("$schema");
    }
    crate::commands::job::example_job_with(|v| {
        v["machine"] = serde_json::json!({ "inline": machine });
        v["parts"] = serde_json::json!([]);
        let s = &mut v["setups"][0];
        s["stock"]["shape"] =
            serde_json::json!({ "box": { "min": [0, -15, -15], "max": [40, 15, 15] } });
        s["wcs"] = serde_json::json!({ "register": "G54", "origin": { "explicit": [0, 0, 0] } });
        s["workholding"] = serde_json::json!({ "rotary": { "joint": "A" } });
        s["clearance"] = serde_json::json!({ "cylinder": {} });
        s["operations"][0]["tool_axis"] =
            serde_json::json!({ "indexed": { "joints": { "A": 90 } } });
        s["operations"][0]["heights"] = serde_json::json!({ "bottom": 13 });
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_file_names() {
        assert_eq!(file_name("out.nc", None), "out.nc");
        assert_eq!(file_name("out.nc", Some("T2")), "out.T2.nc");
        assert_eq!(file_name("out.nc", Some("3.T1")), "out.3.T1.nc");
        assert_eq!(file_name("dir.v2/out", Some("T3")), "dir.v2/out.T3");
        assert_eq!(file_name(".hidden", Some("T1")), ".hidden.T1");
    }

    #[test]
    fn the_paths_of_a_program_are_distinct_or_nothing_is_written() {
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(file_paths("out.nc", &names(&["T1"])).unwrap(), ["out.nc"]);
        assert_eq!(
            file_paths("out.nc", &names(&["1.T1", "2.T2", "3.T1"])).unwrap(),
            ["out.1.T1.nc", "out.2.T2.nc", "out.3.T1.nc"]
        );
        // Names that repeat (what a T number alone gives a tool that comes back) are refused.
        let e = file_paths("out.nc", &names(&["T1", "T2", "T1"])).unwrap_err();
        assert_eq!(e.code, code::IO);
        assert!(e.message.contains("out.T1.nc"), "{}", e.message);
    }
}
