//! Repository tasks: `cargo xtask <command>` (AGENTS.md, "Before you finish").
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod assets;
mod layers;

use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  ci [--no-deny]   run every gate below plus fmt, clippy, test and cargo deny
  layers           crate layer rules, licence fields and lint headers (architecture §2)
  wasm-check       build the L0–L5 and oracle crates for wasm32-unknown-unknown (§11)
  assets           every asset attributed, no font files (golden rule 8)

not yet implemented (they land with their work packages): golden, verify-corpus, floors";

/// The gates `ci` cannot run yet; it names them so a green run is not mistaken for a full one.
const PENDING_GATES: &[&str] = &["golden (M0.11)", "verify-corpus (M0.11)", "floors (M0.11)"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("ci") => ci(args.iter().any(|a| a == "--no-deny")),
        Some("layers") => workspace_root().and_then(|root| layers(&root)),
        Some("wasm-check") => workspace_root().and_then(|root| wasm_check(&root)),
        Some("assets") => workspace_root().and_then(|root| assets(&root)),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
        None => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> Result<PathBuf, String> {
    let dir = env!("CARGO_MANIFEST_DIR");
    Path::new(dir)
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("no workspace root above {dir}"))
}

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Runs a command in the workspace root, inheriting stdio.
fn run(root: &Path, mut cmd: Command) -> Result<(), String> {
    let shown = format!("{cmd:?}");
    let status = cmd
        .current_dir(root)
        .status()
        .map_err(|e| format!("cannot run {shown}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{shown} failed ({status})"))
    }
}

fn output(root: &Path, mut cmd: Command) -> Result<String, String> {
    let shown = format!("{cmd:?}");
    let out = cmd
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run {shown}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{shown} failed ({}):\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("{shown}: output is not UTF-8: {e}"))
}

fn metadata(root: &Path) -> Result<Value, String> {
    let mut cmd = cargo();
    cmd.args(["metadata", "--format-version", "1", "--locked"]);
    let text = output(root, cmd)?;
    serde_json::from_str(&text).map_err(|e| format!("cargo metadata: invalid JSON: {e}"))
}

fn layers(root: &Path) -> Result<(), String> {
    // cargo metadata reports canonical paths; compare against the canonical root.
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    layers::run(&metadata(&root)?, &root)
}

fn wasm_check(root: &Path) -> Result<(), String> {
    let crates = layers::workspace_crates(&metadata(root)?)?;
    let mut cmd = cargo();
    cmd.args(["build", "--locked", "--target", "wasm32-unknown-unknown"]);
    let mut names = Vec::new();
    for c in crates.iter().filter(|c| c.is_portable()) {
        cmd.args(["--package", &c.name]);
        names.push(c.name.as_str());
    }
    if names.is_empty() {
        return Err("wasm-check: no L0–L5 crates found".to_owned());
    }
    run(root, cmd)?;
    println!(
        "wasm-check: {} crates build for wasm32-unknown-unknown",
        names.len()
    );
    Ok(())
}

fn assets(root: &Path) -> Result<(), String> {
    // Tracked files plus new, not ignored ones, so a missing row shows before the commit.
    let mut cmd = Command::new("git");
    cmd.args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]);
    let listed = output(root, cmd)?;
    let files: Vec<String> = listed
        .split('\0')
        .filter(|f| !f.is_empty() && root.join(f).is_file())
        .map(str::to_owned)
        .collect();
    let attribution = std::fs::read_to_string(root.join("ATTRIBUTION.md"))
        .map_err(|e| format!("cannot read ATTRIBUTION.md: {e}"))?;
    let errs = assets::check(&files, &attribution);
    if errs.is_empty() {
        let n = files.iter().filter(|f| assets::is_asset(f)).count();
        println!(
            "assets: {} files, {n} assets, all attributed, no fonts",
            files.len()
        );
        Ok(())
    } else {
        Err(format!(
            "assets: {} violation(s)\n  {}",
            errs.len(),
            errs.join("\n  ")
        ))
    }
}

/// Every gate in order; runs them all and reports each failure, so one run shows everything.
fn ci(no_deny: bool) -> Result<(), String> {
    let root = workspace_root()?;
    let cargo_step = |args: &[&str]| {
        let mut cmd = cargo();
        cmd.args(args);
        run(&root, cmd)
    };
    type Step<'a> = (&'a str, Box<dyn Fn() -> Result<(), String> + 'a>);
    let mut steps: Vec<Step> = vec![
        ("fmt", Box::new(|| cargo_step(&["fmt", "--all", "--check"]))),
        (
            "clippy",
            Box::new(|| {
                cargo_step(&[
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--locked",
                    "--",
                    "-D",
                    "warnings",
                ])
            }),
        ),
        (
            "test",
            Box::new(|| cargo_step(&["test", "--workspace", "--locked"])),
        ),
        ("layers", Box::new(|| layers(&root))),
        ("wasm-check", Box::new(|| wasm_check(&root))),
        ("assets", Box::new(|| assets(&root))),
    ];
    if !no_deny {
        steps.push((
            "deny",
            Box::new(|| cargo_step(&["deny", "--locked", "check"])),
        ));
    }

    let mut failed = Vec::new();
    for (name, step) in &steps {
        println!("== xtask ci: {name}");
        if let Err(e) = step() {
            eprintln!("xtask ci: {name}: {e}");
            failed.push(*name);
        }
    }
    let mut skipped: Vec<&str> = PENDING_GATES.to_vec();
    if no_deny {
        skipped.push("deny (--no-deny)");
    }
    println!("== xtask ci: not run: {}", skipped.join(", "));
    if failed.is_empty() {
        println!("== xtask ci: {} gates passed", steps.len());
        Ok(())
    } else {
        Err(format!("ci: failed: {}", failed.join(", ")))
    }
}
