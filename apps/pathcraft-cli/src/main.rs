//! PathCraft command-line interface, including `pathcraft-cli mcp`.
//!
//! Every subcommand is one registry command (architecture §9): the CLI parses arguments into
//! JSON params, calls `Registry::invoke` and prints the result as JSON. Exit codes: 0 success,
//! 1 the command failed (the JSON says why), 2 bad usage.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]
// The engine's CommandError carries every diagnostic; errors are the cold path.
#![allow(clippy::result_large_err)]

mod host;

use pathcraft_engine::Ctx;
use pathcraft_engine::Registry;
use pathcraft_mcp::invoke_guarded;
use pathcraft_mcp::library::WithBuiltins;
use serde_json::Value;
use serde_json::json;
use std::process::ExitCode;

const USAGE: &str = "\
usage: pathcraft-cli [--machines <dir>] <command> [args]
       pathcraft-cli --version

commands (each is one registry command):
  list                                  command.list
  describe <id>                         command.describe
  validate <job.json>                   job.validate
  import <part> [--inch]                part.import: an STL, STEP (.step, .stp), 3MF, DXF or
                                        SVG file
  generate <job.json> [--setup <id>]    toolpath.generate
  run <job.json> [--setup <id>] [-o <out.nc>]
                                        job.run: generate, post, verify; writes only a passing
                                        program (one file per tool: out.T1.nc, ...; in
                                        running order when a tool comes back: out.1.T1.nc,
                                        out.2.T2.nc, out.3.T1.nc)
  verify <file.nc>... --job <job.json> [--setup <id>] [--tool <n>]...
                                        gcode.verify (exit code 1 when it does not pass)
  render <job.json> -o <out.png> [--setup <id>] [--gcode <file.nc>]... [--tool <n>]...
         [--size <px>]                  sim.render_png: hillshade of the oracle's final stock
                                        (of the setup's program, or of the --gcode files)
  new <machine-id> -o <job.json> [--name <name>]
                                        job.new, then job.save: a new job for the machine,
                                        without parts, tools or setups, written to <job.json>
                                        (`call job.new <params> -o <job.json>` does the same
                                        with every parameter job.new takes)
  nest <job.json> -o <nested.json> [--setup <id>] [--copies <part>=<n>]... [--gap <mm>]
       [--rotations <part>=<deg>,<deg>...]... [--separation <mm>] [--seed <n>] [--budget <n>]
                                        job.nest: pack the setup's part instances onto its
                                        stock and write the job with their placements (-o may
                                        be the job file itself). --copies: instances of a
                                        part (0: it stays where it lies); --rotations: the
                                        turns (degrees) a part given --copies may take, stored
                                        as its nest_rotations; --gap: the room kept on top of the tool
                                        diameter; --separation: the distance between parts
                                        instead of tool diameter plus gap; --seed and
                                        --budget (attempts, default 16): the search, the
                                        same seed giving the same layout
  call <id> [<params-json> | @<file>]   any registry command by id
  call <id> [<params>] --job <job.json> -o <out.json>
                                        the same on a job file: job.open, the command (such
                                        as part.transform, op.update or job.edit), job.save
                                        to <out.json> (which may be the job file itself);
                                        nothing is written when a step fails
  mcp [--root <dir>]...                 MCP server on stdin/stdout (every command is a tool)

A machine id is looked up in --machines <dir>, else $PATHCRAFT_MACHINES; then in machines/ of the
configuration directory ($PATHCRAFT_CONFIG_DIR, else pathcraft under $XDG_CONFIG_HOME or
~/.config, ~/Library/Application Support or %APPDATA%); then in the built-in library, so the CLI
runs from any directory. `call machine.list` names each machine's source. The tool libraries are
the files of tool-libraries/ in the configuration directory (`call tools.list`); `call tools.sync`
refreshes a job's linked tools from them. The built-in examples
are read-only jobs at builtin:examples/<name>/job.json (listed below).
mcp reads and writes files only inside the --root directories; without one, file commands are
refused. Engraved text reads its single-line font (<stem>.svg or <stem>.jhf) from
$PATHCRAFT_FONTS_DIR; under mcp that directory must lie inside a --root. An internal error is reported as internal_panic and writes a crash report (no part
data, paths reduced to file names) to $PATHCRAFT_CRASH_DIR, else pathcraft-crash in the
temporary directory. Output is JSON on stdout. Exit codes: 0 success, 1 the command failed or a verification did not
pass, 2 bad usage.";

/// Every friendly subcommand and the registry id it calls (a test checks they all exist).
pub const SUBCOMMANDS: &[(&str, &str)] = &[
    ("list", "command.list"),
    ("describe", "command.describe"),
    ("validate", "job.validate"),
    ("import", "part.import"),
    ("generate", "toolpath.generate"),
    ("run", "job.run"),
    ("verify", "gcode.verify"),
    ("render", "sim.render_png"),
    ("nest", "job.nest"),
    ("new", "job.new"),
];

#[derive(Debug, PartialEq)]
struct Call {
    machines: Option<String>,
    id: String,
    params: Value,
    /// `call --job <job> -o <out>`: the job the command edits, opened before it and saved
    /// after it (M2m.12). `new` and `call job.new -o <out>`: the job the command makes, saved
    /// after it (M2n.9).
    session: Option<SessionFiles>,
}

/// The job file a `call` opens and the file it saves the job to.
#[derive(Debug, PartialEq)]
struct SessionFiles {
    /// The job file opened first; `None` when the command makes the job (`job.new`).
    job: Option<String>,
    output: String,
}

fn take_value(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    match args.iter().position(|a| a == flag) {
        None => Ok(None),
        Some(i) => {
            if i + 1 >= args.len() {
                return Err(format!("{flag} needs a value"));
            }
            let v = args.remove(i + 1);
            args.remove(i);
            Ok(Some(v))
        }
    }
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

/// Parses the arguments (without the program name). `read` loads `@file` params.
fn parse(
    mut args: Vec<String>,
    read: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Call, String> {
    let machines = take_value(&mut args, "--machines")?;
    let setup = take_value(&mut args, "--setup")?;
    let inch = take_flag(&mut args, "--inch");
    let output = match take_value(&mut args, "-o")? {
        Some(o) => Some(o),
        None => take_value(&mut args, "--output")?,
    };
    let job = take_value(&mut args, "--job")?;
    let mut tools = Vec::new();
    while let Some(t) = take_value(&mut args, "--tool")? {
        tools.push(
            t.parse::<u32>()
                .map_err(|_| format!("--tool {t}: not a tool number"))?,
        );
    }
    let mut gcode = Vec::new();
    while let Some(g) = take_value(&mut args, "--gcode")? {
        gcode.push(g);
    }
    let size = take_value(&mut args, "--size")?
        .map(|v| {
            v.parse::<u32>()
                .map_err(|_| format!("--size {v}: not a pixel count"))
        })
        .transpose()?;
    let mut copies = Vec::new();
    while let Some(c) = take_value(&mut args, "--copies")? {
        let entry = c
            .rsplit_once('=')
            .filter(|(part, _)| !part.is_empty())
            .and_then(|(part, n)| Some(json!({ "part": part, "copies": n.parse::<u64>().ok()? })))
            .ok_or_else(|| format!("--copies {c}: give <part>=<n>, n a count"))?;
        copies.push(entry);
    }
    // The turns of a part given `--copies` (`job.nest`'s `parts[].rotations`, M2n.9).
    let mut rotations = false;
    while let Some(r) = take_value(&mut args, "--rotations")? {
        rotations = true;
        let bad = || format!("--rotations {r}: give <part>=<deg>,<deg>..., finite degrees");
        let (part, list) = r
            .rsplit_once('=')
            .filter(|(part, list)| !part.is_empty() && !list.is_empty())
            .ok_or_else(bad)?;
        let turns = list
            .split(',')
            .map(|t| t.parse::<f64>().ok().filter(|x| x.is_finite()))
            .collect::<Option<Vec<f64>>>()
            .ok_or_else(bad)?;
        let entry = copies
            .iter_mut()
            .find(|e| e["part"] == part)
            .ok_or_else(|| format!("--rotations {part}: give its --copies {part}=<n> too"))?;
        if !entry["rotations"].is_null() {
            return Err(format!("--rotations {part}: given twice"));
        }
        entry["rotations"] = json!(turns);
    }
    let name = take_value(&mut args, "--name")?;
    let mm = |args: &mut Vec<String>, flag: &str| -> Result<Option<f64>, String> {
        take_value(args, flag)?
            .map(|v| match v.parse::<f64>() {
                Ok(x) if x.is_finite() => Ok(x),
                _ => Err(format!("{flag} {v}: not a number of millimetres")),
            })
            .transpose()
    };
    let gap = mm(&mut args, "--gap")?;
    let separation = mm(&mut args, "--separation")?;
    let seed = take_value(&mut args, "--seed")?
        .map(|v| {
            v.parse::<u64>()
                .map_err(|_| format!("--seed {v}: not a whole number from 0 to 2^64 - 1"))
        })
        .transpose()?;
    let budget = take_value(&mut args, "--budget")?
        .map(|v| {
            v.parse::<u32>()
                .map_err(|_| format!("--budget {v}: not a number of attempts"))
        })
        .transpose()?;
    if let Some(unknown) = args.iter().find(|a| a.starts_with("--")) {
        return Err(format!("unknown option {unknown}"));
    }
    let mut it = args.into_iter();
    let sub = it.next().ok_or("no command given")?;
    let rest: Vec<String> = it.collect();
    let one = |what: &str| match rest.as_slice() {
        [x] => Ok(x.clone()),
        _ => Err(format!("{sub} takes one argument: {what}")),
    };
    let id_of = |s: &str| {
        SUBCOMMANDS
            .iter()
            .find(|(name, _)| *name == s)
            .map(|(_, id)| (*id).to_owned())
    };
    let (id, params) = match sub.as_str() {
        "list" if rest.is_empty() => ("command.list".to_owned(), json!({})),
        "describe" => (
            "command.describe".to_owned(),
            json!({ "id": one("a command id")? }),
        ),
        "validate" => (
            "job.validate".to_owned(),
            json!({ "path": one("a job file")? }),
        ),
        "import" => {
            // Without `--inch` the file's own units hold: a DXF, SVG, STEP or 3MF file states
            // them, and an STL is read as mm (`part.import`).
            let mut p = json!({ "path": one("a part file")? });
            if inch {
                p["units_in_file"] = json!("inch");
            }
            ("part.import".to_owned(), p)
        }
        "generate" => {
            let mut p = json!({ "path": one("a job file")? });
            if let Some(s) = setup.clone() {
                p["setup"] = json!(s);
            }
            ("toolpath.generate".to_owned(), p)
        }
        "run" => {
            let mut p = json!({ "path": one("a job file")? });
            if let Some(s) = setup.clone() {
                p["setup"] = json!(s);
            }
            if let Some(o) = output.clone() {
                p["output"] = json!(o);
            }
            ("job.run".to_owned(), p)
        }
        "verify" => {
            if rest.is_empty() {
                return Err("verify takes one or more G-code files".to_owned());
            }
            let job = job.clone().ok_or("verify needs --job <job.json>")?;
            let mut p = json!({ "gcode": rest, "path": job });
            if let Some(s) = setup.clone() {
                p["setup"] = json!(s);
            }
            if !tools.is_empty() {
                p["tools"] = json!(tools);
            }
            ("gcode.verify".to_owned(), p)
        }
        "render" => {
            let out = output.clone().ok_or("render needs -o <out.png>")?;
            let mut p = json!({ "path": one("a job file")?, "output": out });
            if let Some(s) = setup.clone() {
                p["setup"] = json!(s);
            }
            if !gcode.is_empty() {
                p["gcode"] = json!(gcode);
            }
            if !tools.is_empty() {
                p["tools"] = json!(tools);
            }
            if let Some(n) = size {
                p["size"] = json!(n);
            }
            ("sim.render_png".to_owned(), p)
        }
        "new" => {
            if output.is_none() {
                return Err("new needs -o <job.json> to write the job to".to_owned());
            }
            let mut p = json!({ "machine": one("a machine id")? });
            if let Some(n) = name.clone() {
                p["name"] = json!(n);
            }
            ("job.new".to_owned(), p)
        }
        "nest" => {
            let out = output.clone().ok_or("nest needs -o <nested.json>")?;
            let mut p = json!({ "path": one("a job file")?, "output": out });
            if let Some(s) = setup.clone() {
                p["setup"] = json!(s);
            }
            if !copies.is_empty() {
                p["parts"] = json!(copies);
            }
            for (key, value) in [("gap", gap), ("separation", separation)] {
                if let Some(x) = value {
                    p[key] = json!(x);
                }
            }
            if let Some(n) = seed {
                p["seed"] = json!(n);
            }
            if let Some(n) = budget {
                p["budget"] = json!(n);
            }
            ("job.nest".to_owned(), p)
        }
        "call" => {
            let (id, raw) = match rest.as_slice() {
                [id] => (id.clone(), "{}".to_owned()),
                [id, p] => (
                    id.clone(),
                    match p.strip_prefix('@') {
                        Some(file) => read(file)?,
                        None => p.clone(),
                    },
                ),
                _ => return Err("call takes a command id and optional params".to_owned()),
            };
            let params =
                serde_json::from_str(&raw).map_err(|e| format!("params are not JSON: {e}"))?;
            (id, params)
        }
        other => {
            return Err(match id_of(other) {
                Some(_) => format!("{other}: wrong arguments"),
                None => format!("unknown command {other}"),
            });
        }
    };
    let setup_ok = matches!(
        sub.as_str(),
        "generate" | "run" | "verify" | "render" | "nest"
    );
    let nest_options = !copies.is_empty()
        || rotations
        || gap.is_some()
        || separation.is_some()
        || seed.is_some()
        || budget.is_some();
    if (setup.is_some() && !setup_ok)
        || (inch && sub != "import")
        || (output.is_some() && !matches!(sub.as_str(), "run" | "render" | "nest" | "call" | "new"))
        || (name.is_some() && sub != "new")
        || (nest_options && sub != "nest")
        || (job.is_some() && !matches!(sub.as_str(), "verify" | "call"))
        || (!tools.is_empty() && !matches!(sub.as_str(), "verify" | "render"))
        || ((!gcode.is_empty() || size.is_some()) && sub != "render")
    {
        return Err(format!("an option does not apply to {sub}"));
    }
    let session = match (sub.as_str(), job, output) {
        // A new job has no file to open: the command makes it, and it is saved (M2n.9).
        ("call", Some(_), _) if id == "job.new" => {
            return Err("call job.new makes the job; it takes no --job".to_owned());
        }
        ("call" | "new", None, Some(output)) if id == "job.new" => {
            Some(SessionFiles { job: None, output })
        }
        ("call", Some(job), Some(output)) => Some(SessionFiles {
            job: Some(job),
            output,
        }),
        ("call", Some(_), None) => {
            return Err("call --job needs -o <file> to save the job to".to_owned());
        }
        ("call", None, Some(_)) => return Err("call -o needs --job <job.json>".to_owned()),
        _ => None,
    };
    Ok(Call {
        machines,
        id,
        params,
        session,
    })
}

/// Runs `call`: its command, or with `session` the job opened (or made by the command, M2n.9),
/// the command run on it and the job saved (M2m.12). The JSON printed, and whether it failed (exit code 1): an error, or a
/// verification that does not pass. A failed step writes nothing.
fn run_call(registry: &Registry, ctx: &mut Ctx, call: Call) -> (Value, bool) {
    let failure = |e| (json!({ "ok": false, "error": e }), true);
    if let Some(job) = call.session.as_ref().and_then(|s| s.job.as_ref())
        && let Err(e) = invoke_guarded(registry, ctx, "job.open", json!({ "path": job }))
    {
        return failure(e);
    }
    let v = match invoke_guarded(registry, ctx, &call.id, call.params) {
        Ok(v) => v,
        Err(e) => return failure(e),
    };
    // A verification that does not pass is a result, but scripts need to see it.
    let failed = v["value"]["pass"] == json!(false);
    let mut out = json!({ "ok": true, "value": v["value"], "diagnostics": v["diagnostics"] });
    if let Some(s) = &call.session {
        match invoke_guarded(registry, ctx, "job.save", json!({ "path": s.output })) {
            Ok(saved) => {
                out["saved"] = saved["value"].clone();
                // The command's diagnostics, then the save's (`part_paths_relative`).
                let mut all = out["diagnostics"].as_array().cloned().unwrap_or_default();
                all.extend(saved["diagnostics"].as_array().cloned().unwrap_or_default());
                out["diagnostics"] = Value::Array(all);
            }
            Err(e) => return failure(e),
        }
    }
    (out, failed)
}

/// `pathcraft-cli [--machines <dir>] mcp [--root <dir>]...`; `None` when the command is not `mcp`.
#[derive(Debug, PartialEq)]
struct McpCall {
    machines: Option<String>,
    roots: Vec<String>,
}

fn parse_mcp(args: &[String]) -> Result<Option<McpCall>, String> {
    let mut args = args.to_vec();
    let machines = take_value(&mut args, "--machines")?;
    let mut roots = Vec::new();
    while let Some(r) = take_value(&mut args, "--root")? {
        roots.push(r);
    }
    if args.first().map(String::as_str) != Some("mcp") {
        return if roots.is_empty() {
            Ok(None)
        } else {
            Err("--root applies to mcp only".to_owned())
        };
    }
    match args.get(1) {
        None => Ok(Some(McpCall { machines, roots })),
        Some(extra) => Err(format!("mcp takes only --root and --machines, not {extra}")),
    }
}

/// The context of one command or of the MCP server: the machine library in its lookup order
/// (architecture §9, "Where the data comes from"), its problems on stderr, and `host` with the
/// built-in files in front of it.
fn context<H: pathcraft_engine::Host + 'static>(given: Option<String>, host: H) -> Ctx {
    let lib = pathcraft_mcp::library::load_library(given, &pathcraft_mcp::library::process_env);
    for p in &lib.problems {
        eprintln!("pathcraft-cli: warning: {p}");
    }
    let mut ctx = Ctx::new(Box::new(WithBuiltins(host)), lib.machines);
    ctx.machine_sources = lib.sources;
    let tools = pathcraft_mcp::library::load_tool_libraries(&pathcraft_mcp::library::process_env);
    for n in &tools.notices {
        eprintln!("pathcraft-cli: warning: {n}");
    }
    ctx.tool_libraries = tools.libraries;
    ctx.fonts_dir = fonts_dir();
    ctx
}

/// The directory of single-line fonts engraved text names (`PATHCRAFT_FONTS_DIR`, D78).
fn fonts_dir() -> Option<String> {
    std::env::var_os("PATHCRAFT_FONTS_DIR").map(|d| d.to_string_lossy().into_owned())
}

/// The usage text with the built-in examples.
fn help() -> String {
    let names: Vec<String> = pathcraft_mcp::library::builtin_examples()
        .into_iter()
        .map(|e| e.name)
        .collect();
    format!("{USAGE}\n\nbuilt-in examples: {}", names.join(", "))
}

/// Runs the MCP server until stdin closes. Nothing but protocol messages goes to stdout.
fn run_mcp(call: McpCall) -> ExitCode {
    let host = match pathcraft_mcp::host::RootedHost::new(&call.roots) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("pathcraft-cli: {e}");
            return ExitCode::from(2);
        }
    };
    let roots: Vec<String> = host
        .roots()
        .iter()
        .map(|r| r.display().to_string())
        .collect();
    let instructions = if roots.is_empty() {
        "PathCraft CAM commands, one tool per registry command; start with command_list. No \
         workspace root was given, so every file read and write is refused."
            .to_owned()
    } else {
        format!(
            "PathCraft CAM commands, one tool per registry command; start with command_list. \
             Files are read and written only inside the workspace roots: {}. Relative paths \
             resolve against the first root.",
            roots.join(", ")
        )
    };
    let examples: Vec<String> = pathcraft_mcp::library::builtin_examples()
        .into_iter()
        .map(|e| e.name)
        .collect();
    let instructions = format!(
        "{instructions} The built-in example jobs are readable, never writable, outside the \
         roots: builtin:examples/<name>/job.json for {}.",
        examples.join(", ")
    );
    let ctx = context(call.machines, host);
    let mut server = match pathcraft_mcp::Server::new(Registry::new(), ctx, instructions) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("pathcraft-cli: {e}");
            return ExitCode::from(1);
        }
    };
    match pathcraft_mcp::serve(
        &mut server,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pathcraft-cli: mcp: {e}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    // The last-resort guard's crash reports (architecture §13), for one-shot commands and mcp.
    pathcraft_mcp::crash::install(pathcraft_mcp::crash::default_dir());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(), [a] if a == "-V" || a == "--version") {
        println!("pathcraft-cli {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!("{}", help());
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    match parse_mcp(&args) {
        Ok(Some(m)) => return run_mcp(m),
        Ok(None) => {}
        Err(e) => {
            eprintln!("pathcraft-cli: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    let call = match parse(args, &|f| {
        std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))
    }) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pathcraft-cli: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let registry = Registry::new();
    let mut ctx = context(call.machines.clone(), host::FsHost);
    let (out, failed) = run_call(&registry, &mut ctx, call);
    let code = if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string())
    );
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_engine::CommandError;
    use pathcraft_job::Machine;
    use std::collections::BTreeMap;

    fn p(args: &[&str]) -> Result<Call, String> {
        parse(
            args.iter().map(|s| (*s).to_owned()).collect(),
            &|f| match f {
                "params.json" => Ok("{\"id\": \"job.validate\"}".to_owned()),
                _ => Err("missing".to_owned()),
            },
        )
    }

    #[test]
    fn every_subcommand_maps_to_a_registry_id() {
        let r = Registry::new();
        for (name, id) in SUBCOMMANDS {
            assert!(
                r.get(id).is_some(),
                "{name} -> {id} is not a registry command"
            );
        }
    }

    #[test]
    fn mcp_is_a_front_end_not_a_registry_command() {
        // `mcp` serves every registry id as a tool (pathcraft-mcp tests that); `call` reaches
        // any id. Neither is a friendly name for one id, so neither is in SUBCOMMANDS.
        let r = Registry::new();
        for front_end in ["mcp", "call"] {
            assert!(SUBCOMMANDS.iter().all(|(name, _)| *name != front_end));
            assert!(r.get(front_end).is_none());
            assert!(USAGE.contains(&format!("  {front_end} ")));
        }
        for (name, id) in SUBCOMMANDS {
            assert!(USAGE.contains(&format!("  {name}")) && USAGE.contains(id));
        }
    }

    #[test]
    fn parses_mcp() {
        let a = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parse_mcp(&a(&["mcp"])).unwrap(),
            Some(McpCall {
                machines: None,
                roots: vec![]
            })
        );
        assert_eq!(
            parse_mcp(&a(&[
                "--machines",
                "m",
                "mcp",
                "--root",
                "a",
                "--root",
                "b"
            ]))
            .unwrap(),
            Some(McpCall {
                machines: Some("m".into()),
                roots: vec!["a".into(), "b".into()]
            })
        );
        assert_eq!(parse_mcp(&a(&["validate", "mcp"])).unwrap(), None);
        assert!(parse_mcp(&a(&["mcp", "extra"])).is_err());
        assert!(parse_mcp(&a(&["mcp", "--root"])).is_err());
        assert!(parse_mcp(&a(&["validate", "j", "--root", "a"])).is_err());
    }

    #[test]
    fn parses_subcommands() {
        assert_eq!(
            p(&["run", "j.json", "-o", "out.nc", "--setup", "top"])
                .unwrap()
                .params,
            json!({ "path": "j.json", "setup": "top", "output": "out.nc" })
        );
        let c = p(&[
            "verify", "a.nc", "b.nc", "--job", "j.json", "--tool", "1", "--tool", "2",
        ])
        .unwrap();
        assert_eq!(c.id, "gcode.verify");
        assert_eq!(
            c.params,
            json!({ "gcode": ["a.nc", "b.nc"], "path": "j.json", "tools": [1, 2] })
        );
        assert_eq!(
            p(&["validate", "a/job.json"]).unwrap().params,
            json!({ "path": "a/job.json" })
        );
        assert_eq!(
            p(&["import", "p.stl", "--inch"]).unwrap().params,
            json!({ "path": "p.stl", "units_in_file": "inch" })
        );
        // Without `--inch` the CLI names no units, so a STEP, 3MF, DXF or SVG file is read in
        // the units it states.
        assert_eq!(
            p(&["import", "p.step"]).unwrap().params,
            json!({ "path": "p.step" })
        );
        let c = p(&["--machines", "m", "generate", "j.json", "--setup", "top"]).unwrap();
        assert_eq!(
            (c.machines.as_deref(), c.id.as_str()),
            (Some("m"), "toolpath.generate")
        );
        assert_eq!(c.params, json!({ "path": "j.json", "setup": "top" }));
        let c = p(&[
            "render", "j.json", "-o", "s.png", "--gcode", "a.nc", "--gcode", "b.nc", "--tool", "1",
            "--tool", "2", "--size", "512",
        ])
        .unwrap();
        assert_eq!(c.id, "sim.render_png");
        assert_eq!(
            c.params,
            json!({ "path": "j.json", "output": "s.png", "gcode": ["a.nc", "b.nc"], "tools": [1, 2], "size": 512 })
        );
        assert_eq!(
            p(&["render", "j.json", "-o", "s.png"]).unwrap().params,
            json!({ "path": "j.json", "output": "s.png" })
        );
        let c = p(&[
            "nest",
            "j.json",
            "-o",
            "nested.json",
            "--setup",
            "top",
            "--copies",
            "tag=6",
            "--copies",
            "a=b=2",
            "--gap",
            "1.5",
            "--seed",
            "18446744073709551615",
            "--budget",
            "32",
            "--separation",
            "8",
        ])
        .unwrap();
        assert_eq!(c.id, "job.nest");
        assert_eq!(
            c.params,
            json!({
                "path": "j.json", "output": "nested.json", "setup": "top",
                "parts": [{ "part": "tag", "copies": 6 }, { "part": "a=b", "copies": 2 }],
                "gap": 1.5, "separation": 8.0, "seed": u64::MAX, "budget": 32
            })
        );
        // No copy of a part is a count too: the part stays where it lies.
        assert_eq!(
            p(&["nest", "j.json", "-o", "n.json", "--copies", "lid=0"])
                .unwrap()
                .params,
            json!({ "path": "j.json", "output": "n.json", "parts": [{ "part": "lid", "copies": 0 }] })
        );
        assert_eq!(
            p(&["nest", "j.json", "--output", "j.json"]).unwrap().params,
            json!({ "path": "j.json", "output": "j.json" })
        );
        let c = p(&["call", "command.describe", "@params.json"]).unwrap();
        assert_eq!(c.params, json!({ "id": "job.validate" }));
        assert_eq!(
            p(&["call", "x.y", "{\"a\": 1}"]).unwrap().params,
            json!({ "a": 1 })
        );
    }

    #[test]
    fn bad_usage_is_an_error() {
        for args in [
            &[][..],
            &["verify", "a.nc"],
            &["verify", "--job", "j.json"],
            &["verify", "a.nc", "--job", "j", "--tool", "x"],
            &["run", "j.json", "--job", "k"],
            &["validate", "j.json", "-o", "out.nc"],
            &["frobnicate"],
            &["validate"],
            &["validate", "a", "b"],
            &["validate", "j", "--inch"],
            &["import", "p", "--setup", "x"],
            &["call"],
            &["call", "x", "not json"],
            &["call", "x", "@missing"],
            &["--machines"],
            &["--colour", "list"],
            &["list", "extra"],
            &["render", "j.json"],
            &["render", "j.json", "-o", "s.png", "--size", "big"],
            &["run", "j.json", "--gcode", "a.nc"],
            &["verify", "a.nc", "--job", "j", "--size", "9"],
            &["nest", "j.json"],
            &["nest", "-o", "n.json"],
            &["nest", "a.json", "b.json", "-o", "n.json"],
            &["nest", "j.json", "-o", "n.json", "--copies", "tag"],
            &["nest", "j.json", "-o", "n.json", "--copies", "=3"],
            &["nest", "j.json", "-o", "n.json", "--copies", "tag=many"],
            &["nest", "j.json", "-o", "n.json", "--copies", "tag=-1"],
            &["nest", "j.json", "-o", "n.json", "--gap", "wide"],
            &["nest", "j.json", "-o", "n.json", "--gap", "nan"],
            &["nest", "j.json", "-o", "n.json", "--separation", "inf"],
            &["nest", "j.json", "-o", "n.json", "--seed", "-1"],
            &["nest", "j.json", "-o", "n.json", "--seed", "1.5"],
            &["nest", "j.json", "-o", "n.json", "--budget", "lots"],
            &["nest", "j.json", "-o", "n.json", "--budget"],
            &["nest", "j.json", "-o", "n.json", "--tool", "1"],
            &["run", "j.json", "--copies", "tag=2"],
            &["run", "j.json", "--seed", "1"],
            &["validate", "j.json", "--gap", "1"],
            &["render", "j.json", "-o", "s.png", "--budget", "4"],
            &["generate", "j.json", "--separation", "4"],
            // A call on a job file names both files (M2m.12).
            &["call", "job.get", "--job", "j.json"],
            &["call", "job.get", "-o", "o.json"],
        ] {
            assert!(p(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn the_panic_guard_turns_a_panic_into_an_error() {
        struct Boom;
        impl pathcraft_engine::Command for Boom {
            const ID: &'static str = "test.boom";
            type Params = serde_json::Map<String, Value>;
            type Output = ();
            fn docs() -> pathcraft_engine::CommandDocs {
                pathcraft_engine::CommandDocs {
                    summary: String::new(),
                    body: String::new(),
                    read_only: true,
                    examples: vec![],
                }
            }
            fn run(
                _: &mut Ctx,
                _: Self::Params,
            ) -> Result<pathcraft_engine::Output<()>, CommandError> {
                panic!("boom")
            }
        }
        pathcraft_mcp::crash::install(crash_dir());
        let mut r = Registry::new();
        r.add::<Boom>();
        let mut ctx = Ctx::new(Box::new(host::FsHost), BTreeMap::new());
        let e = invoke_guarded(&r, &mut ctx, "test.boom", json!({})).unwrap_err();
        assert_eq!(e.code, "internal_panic");
        assert!(e.message.contains("boom"));
        assert!(
            e.message.contains("crash report was written"),
            "{}",
            e.message
        );
    }

    /// One crash directory for this test process (the hook is installed once per process).
    fn crash_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pathcraft-cli-crash-{}", std::process::id()))
    }

    /// The real host, except that writing panics: an injected panic at the last step of
    /// `job.run`, after verification.
    struct PanicOnWrite;
    impl pathcraft_engine::Host for PanicOnWrite {
        fn read(&self, path: &str) -> Result<Vec<u8>, String> {
            pathcraft_engine::Host::read(&host::FsHost, path)
        }
        fn write(&mut self, path: &str, _: &[u8]) -> Result<(), String> {
            panic!("injected panic writing {path}")
        }
    }

    #[test]
    fn a_panic_in_job_run_writes_no_gcode_and_a_crash_report() {
        use pathcraft_geom::Vec3;
        pathcraft_mcp::crash::install(crash_dir());
        let dir = std::env::temp_dir().join(format!("pathcraft-cli-panic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (lo, hi) = (Vec3::ZERO, Vec3::new(100.0, 60.0, 20.0));
        let c = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            )
        };
        let tris = vec![
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        let mesh = pathcraft_mesh::Mesh::new((0..8).map(c).collect(), tris).unwrap();
        let stl = pathcraft_mesh::stl::write_binary(&mesh);
        let job = pathcraft_engine::commands::job::example_job_with(|v| {
            v["parts"][0]["source"]["sha256"] = json!(pathcraft_engine::sha256::hex(&stl))
        });
        std::fs::write(dir.join("part.stl"), &stl).unwrap();
        std::fs::write(dir.join("job.json"), serde_json::to_vec(&job).unwrap()).unwrap();
        let m = Machine::from_json(include_str!("../../../machines/generic-grbl-300x300.json"))
            .unwrap();
        let mut ctx = Ctx::new(Box::new(PanicOnWrite), BTreeMap::from([(m.id.clone(), m)]));
        let out = dir.join("out.nc");
        let e = invoke_guarded(
            &Registry::new(),
            &mut ctx,
            "job.run",
            json!({ "path": dir.join("job.json"), "output": out }),
        )
        .unwrap_err();
        assert_eq!(e.code, "internal_panic", "{e:?}");
        assert!(!out.exists(), "no G-code after a caught panic");
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            2,
            "only the inputs"
        );
        // The report names the command and the error, with paths reduced to file names.
        let report = std::fs::read_dir(crash_dir())
            .unwrap()
            .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap())
            .find(|t| t.contains("command: job.run"))
            .unwrap();
        assert!(
            report.contains("error: injected panic writing out.nc"),
            "{report}"
        );
        assert!(!report.contains(dir.to_str().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_call_on_a_job_file_names_the_job_and_the_output() {
        let c = p(&[
            "call",
            "part.transform",
            "{\"steps\": []}",
            "--job",
            "j.json",
            "-o",
            "out.json",
        ])
        .unwrap();
        assert_eq!(c.id, "part.transform");
        assert_eq!(
            c.session,
            Some(SessionFiles {
                job: Some("j.json".to_owned()),
                output: "out.json".to_owned(),
            })
        );
        assert_eq!(p(&["call", "job.get"]).unwrap().session, None);
    }

    /// `call --job -o` (M2m.12): the session commands on a job file, saved after them; a
    /// failed step writes nothing.
    #[test]
    fn a_call_on_a_job_file_edits_it_and_saves_it() {
        let dir = std::env::temp_dir().join(format!("pathcraft-cli-call-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let job = pathcraft_engine::commands::job::example_job_with(|_| {});
        let at = |f: &str| dir.join(f).to_string_lossy().into_owned();
        std::fs::write(at("job.json"), serde_json::to_vec(&job).unwrap()).unwrap();
        let session = |output: &str| {
            Some(SessionFiles {
                job: Some(at("job.json")),
                output: at(output),
            })
        };
        let m = Machine::from_json(include_str!("../../../machines/generic-grbl-300x300.json"))
            .unwrap();
        let machines = || BTreeMap::from([(m.id.clone(), m.clone())]);
        let run = |id: &str, params: Value, output: &str| {
            let mut ctx = Ctx::new(Box::new(host::FsHost), machines());
            run_call(
                &Registry::new(),
                &mut ctx,
                Call {
                    machines: None,
                    id: id.to_owned(),
                    params,
                    session: session(output),
                },
            )
        };
        let read = |f: &str| -> Value {
            serde_json::from_slice(&std::fs::read(dir.join(f)).unwrap()).unwrap()
        };
        // An edit: the job saved to the output with it, the input as it was.
        let patch = json!({ "patch": [
            { "op": "replace", "path": "/meta/name", "value": "renamed" }
        ] });
        let (out, failed) = run("job.edit", patch, "edited.json");
        assert!(!failed, "{out}");
        assert_eq!(out["saved"]["path"], json!(at("edited.json")), "{out}");
        assert_eq!(read("edited.json")["meta"]["name"], json!("renamed"));
        assert_eq!(read("job.json")["meta"]["name"], json!("block"));
        // A part moved by part.transform, saved over the job file itself.
        let steps = json!({ "steps": [{ "move": { "by": [10, 0, 0] } }] });
        let (out, failed) = run("part.transform", steps, "job.json");
        assert!(!failed, "{out}");
        let t = &read("job.json")["parts"][0]["transform"];
        assert_eq!(t[0][3].as_f64(), Some(10.0), "{t}");
        // A failing command writes nothing.
        let bad = json!({ "patch": [{ "op": "remove", "path": "/nothing/here" }] });
        let (out, failed) = run("job.edit", bad, "never.json");
        assert!(failed && out["ok"] == json!(false), "{out}");
        assert!(!dir.join("never.json").exists());
        // So does a job that does not open.
        std::fs::write(at("broken.json"), b"{").unwrap();
        let mut ctx = Ctx::new(Box::new(host::FsHost), machines());
        let (out, failed) = run_call(
            &Registry::new(),
            &mut ctx,
            Call {
                machines: None,
                id: "job.get".to_owned(),
                params: json!({}),
                session: Some(SessionFiles {
                    job: Some(at("broken.json")),
                    output: at("never.json"),
                }),
            },
        );
        assert!(failed, "{out}");
        assert!(!dir.join("never.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
