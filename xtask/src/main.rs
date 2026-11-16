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
mod corpus;
mod dist;
mod docs;
mod layers;
mod roadmap;
// PathCraft's own SHA-256 (FIPS 180-4), shared with the engine without a dependency on it.
#[path = "../../crates/engine/src/sha256.rs"]
mod sha256;
mod step_corpus;

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  ci [--no-deny] [--quick]
                   run every gate below plus fmt, clippy, test and cargo deny; --quick
                   leaves out `cargo test` (the gates below still run their own tests):
                   CI's pull request check, while `main` runs the full set
  layers           crate layer rules, licence fields and lint headers (architecture §2)
  wasm-check       build the L0–L5 and L4½ crates for wasm32-unknown-unknown (§11)
  assets           every asset attributed, no font files (golden rule 8)
  docs             status lines, open owner questions and milestone states agree (golden rule 6)
  roadmap          per milestone, the packages done (a ✓ in docs/roadmap.md or a merged pull
                   request), the open ones and their hours; the hours left to v1.0 and the 4th
                   axis
  golden [--bless | --wasi]
                   compare the corpus goldens in tests/golden byte for byte, with 1 and 8
                   threads (architecture §10); --bless rewrites them (and the generated
                   corpus parts) for review; --wasi runs the comparison built for
                   wasm32-wasip1 under wasmtime
  dist             the portable zip of this platform: both executables built in release mode
                   with LICENSE-MIT, LICENSE-APACHE, NOTICE, ATTRIBUTION.md and the licences of
                   egui's fonts, the packed CLI checked from an empty directory, written to
                   <target>/dist/pathcraft-<version>-<host>.zip
  verify-corpus    run every corpus job through pathcraft-cli: no error, every metric meets
                   its floor, no floor lowered (oracle.md §5); writes target/corpus/report.json
  floors [--check | --raise]
                   show each floor next to its measured value; --check only checks that no
                   floor is weaker than on main or HEAD; --raise writes the measured values
                   that are stricter (a floor is never lowered)
  step-corpus      the STEP corpus (p3rd1x/pathcraft-corpus in local/corpus, cloned when
                   missing) at its pinned commit: every file checked against its SHA256SUMS,
                   then every STEP file imported with pathcraft-cli: at least the floor
                   imported, every failure an import error (docs/workflow.md, \"Corpus files\");
                   `ci` names it as not run when the corpus is missing and cannot be cloned";

/// The gates `ci` cannot run yet; it names them so a green run is not mistaken for a full one.
const PENDING_GATES: &[&str] = &[];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("ci") => ci(has(&args, "--no-deny"), has(&args, "--quick")),
        Some("layers") => workspace_root().and_then(|root| layers(&root)),
        Some("wasm-check") => workspace_root().and_then(|root| wasm_check(&root)),
        Some("assets") => workspace_root().and_then(|root| assets(&root)),
        Some("docs") => workspace_root().and_then(|root| docs(&root)),
        Some("roadmap") => workspace_root().and_then(|root| roadmap(&root)),
        Some("golden") => workspace_root().and_then(|root| {
            if has(&args, "--wasi") {
                golden_wasi(&root)
            } else {
                golden(&root, has(&args, "--bless"))
            }
        }),
        Some("dist") => workspace_root().and_then(|root| dist::run(&root, &metadata(&root)?)),
        Some("verify-corpus") => workspace_root().and_then(|root| verify_corpus(&root)),
        Some("step-corpus") => workspace_root().and_then(|root| match step_corpus_gate(&root)? {
            step_corpus::Gate::Passed => Ok(()),
            step_corpus::Gate::Skipped(why) => Err(format!("step-corpus: not run: {why}")),
        }),
        Some("floors") => workspace_root()
            .and_then(|root| floors(&root, has(&args, "--check"), has(&args, "--raise"))),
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

fn has(args: &[String], flag: &str) -> bool {
    args.iter().skip(1).any(|a| a == flag)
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

fn read(root: &Path, path: &str) -> Result<(String, String), String> {
    std::fs::read_to_string(root.join(path))
        .map(|text| (path.to_owned(), text))
        .map_err(|e| format!("cannot read {path}: {e}"))
}

fn docs(root: &Path) -> Result<(), String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join("docs"))
        .map_err(|e| format!("cannot read docs/: {e}"))?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md"))
        .map(|n| format!("docs/{n}"))
        .collect();
    names.sort();
    names.insert(0, "ROADMAP.md".to_owned());
    let status_docs = names
        .iter()
        .map(|n| read(root, n))
        .collect::<Result<Vec<_>, _>>()?;
    let mut marked_docs = status_docs.clone();
    for n in ["AGENTS.md", "README.md", "CONTRIBUTING.md"] {
        marked_docs.push(read(root, n)?);
    }

    // Answered questions are the `Dn:` commits (AGENTS.md, "Owner questions").
    let mut cmd = Command::new("git");
    cmd.args(["rev-parse", "--is-shallow-repository"]);
    if output(root, cmd)?.trim() == "true" {
        println!(
            "docs: shallow clone; answered questions are checked against the fetched history only"
        );
    }
    let mut cmd = Command::new("git");
    cmd.args(["log", "--format=%s"]);
    let answered = output(root, cmd)?
        .lines()
        .filter_map(|s| s.split_once(':'))
        .filter(|(id, _)| id.starts_with('D'))
        .filter_map(|(id, _)| id.get(1..)?.parse().ok())
        .collect();

    let summary = &status_docs.first().map(|d| d.1.clone()).unwrap_or_default();
    let detail = &read(root, "docs/roadmap.md")?.1;
    let errs = docs::check(&docs::Inputs {
        status_docs: &status_docs,
        marked_docs: &marked_docs,
        summary,
        detail,
        answered: &answered,
        merged: &merged_packages(root)?,
    });
    if errs.is_empty() {
        println!(
            "docs: {} docs, status lines, open questions and milestone states agree",
            status_docs.len()
        );
        Ok(())
    } else {
        Err(format!(
            "docs: {} problem(s)\n  {}",
            errs.len(),
            errs.join("\n  ")
        ))
    }
}

/// Package ID → the pull requests merged for it on this branch's first-parent history.
fn merged_packages(root: &Path) -> Result<BTreeMap<String, Vec<u32>>, String> {
    let mut cmd = Command::new("git");
    cmd.args(["log", "--first-parent", "--format=%s%x1f%b%x1e"]);
    Ok(roadmap::merged(&output(root, cmd)?))
}

fn roadmap(root: &Path) -> Result<(), String> {
    let detail = read(root, "docs/roadmap.md")?.1;
    let milestones = roadmap::parse(&detail)?;
    println!("{}", roadmap::report(&milestones, &merged_packages(root)?)?);
    Ok(())
}

/// Every gate in order; runs them all and reports each failure, so one run shows everything.
/// `quick` leaves out the full `cargo test` and names it as not run.
fn ci(no_deny: bool, quick: bool) -> Result<(), String> {
    let root = workspace_root()?;
    let cargo_step = |args: &[&str]| {
        let mut cmd = cargo();
        cmd.args(args);
        run(&root, cmd)
    };
    type Step<'a> = (&'a str, Box<dyn Fn() -> Result<(), String> + 'a>);
    // The skip reasons of gates that found they cannot run (the STEP corpus without access).
    let not_run = std::cell::RefCell::new(Vec::new());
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
    ];
    if !quick {
        steps.push((
            "test",
            Box::new(|| {
                let args = full_test_args();
                cargo_step(&args.iter().map(String::as_str).collect::<Vec<_>>())
            }),
        ));
    }
    steps.extend::<Vec<Step>>(vec![
        ("layers", Box::new(|| layers(&root))),
        ("wasm-check", Box::new(|| wasm_check(&root))),
        ("assets", Box::new(|| assets(&root))),
        ("docs", Box::new(|| docs(&root))),
        ("golden", Box::new(|| golden(&root, false))),
        ("floors --check", Box::new(|| floors(&root, true, false))),
        ("verify-corpus", Box::new(|| verify_corpus(&root))),
        (
            "step-corpus",
            Box::new(|| {
                if let step_corpus::Gate::Skipped(why) = step_corpus_gate(&root)? {
                    println!("step-corpus: not run: {why}");
                    not_run.borrow_mut().push(format!("step-corpus ({why})"));
                }
                Ok(())
            }),
        ),
    ]);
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
    let not_run = not_run.borrow().clone();
    let mut skipped: Vec<String> = PENDING_GATES.iter().map(|g| (*g).to_owned()).collect();
    if quick {
        skipped.push("test (--quick)".to_owned());
    }
    if no_deny {
        skipped.push("deny (--no-deny)".to_owned());
    }
    skipped.extend(not_run.iter().cloned());
    if !skipped.is_empty() {
        println!("== xtask ci: not run: {}", skipped.join(", "));
    }
    if failed.is_empty() {
        println!(
            "== xtask ci: {} gates passed",
            steps.len().saturating_sub(not_run.len())
        );
        Ok(())
    } else {
        Err(format!("ci: failed: {}", failed.join(", ")))
    }
}

/// The golden tests of the engine (`crates/engine/src/corpus_tests.rs`): the generated corpus
/// parts and the posted G-code and verify report of every corpus job.
const GOLDEN_TESTS: &[&str] = &[
    "corpus_tests::corpus_parts_are_generated_by_code",
    "corpus_tests::goldens_match",
];

/// The `cargo test` arguments of the `test` gate: the whole workspace but the golden tests,
/// which the `golden` gate of the same run runs with 1 and with 8 threads.
fn full_test_args() -> Vec<String> {
    let mut args: Vec<String> = ["test", "--workspace", "--locked", "--"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    for t in GOLDEN_TESTS {
        args.push("--skip".to_owned());
        args.push((*t).to_owned());
    }
    args
}

fn golden(root: &Path, bless: bool) -> Result<(), String> {
    let test = |threads: &str, bless: bool| {
        let mut cmd = cargo();
        cmd.args([
            "test",
            "--locked",
            "--package",
            "pathcraft-engine",
            "--lib",
            "--",
        ]);
        cmd.args(GOLDEN_TESTS);
        cmd.arg("--exact");
        // Output must not depend on the thread count (architecture §10).
        cmd.env("RAYON_NUM_THREADS", threads);
        if bless {
            cmd.env("PATHCRAFT_BLESS", "1");
        } else {
            cmd.env_remove("PATHCRAFT_BLESS");
        }
        run(root, cmd)
    };
    if bless {
        test("1", true)?;
        let mut cmd = Command::new("git");
        cmd.args(["status", "--short", "--", "tests/golden", "corpus"]);
        let changed = output(root, cmd)?;
        if changed.is_empty() {
            println!("golden: blessed, no changes");
        } else {
            println!("golden: blessed; review these changes before committing:\n{changed}");
        }
    }
    for threads in ["1", "8"] {
        test(threads, false)?;
    }
    println!("golden: every corpus golden matches with 1 and 8 threads");
    Ok(())
}

/// The golden comparison built for wasm32-wasip1 and run under `wasmtime`, which must be on
/// the PATH; the test reads the repository through a preopened directory.
fn golden_wasi(root: &Path) -> Result<(), String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let dir = root
        .to_str()
        .filter(|d| !d.contains(char::is_whitespace))
        .ok_or("golden --wasi: the workspace path must be UTF-8 without spaces")?;
    let mut cmd = cargo();
    cmd.args([
        "test",
        "--locked",
        "--package",
        "pathcraft-engine",
        "--lib",
        "--target",
        "wasm32-wasip1",
        "--",
    ]);
    cmd.args(GOLDEN_TESTS);
    cmd.arg("--exact");
    cmd.env(
        "CARGO_TARGET_WASM32_WASIP1_RUNNER",
        format!("wasmtime run --dir={dir}"),
    );
    cmd.env_remove("PATHCRAFT_BLESS");
    run(&root, cmd)?;
    println!("golden: every corpus golden matches on wasm32-wasip1");
    Ok(())
}

/// One corpus part's run.
struct CorpusRun {
    name: String,
    expect_path: PathBuf,
    expect: Value,
    result: Value,
    exit_ok: bool,
    runtime_ms: f64,
}

fn corpus_dirs(root: &Path) -> Result<Vec<String>, String> {
    let dir = root.join("corpus");
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        if entry.path().join("expect.json").is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    if names.is_empty() {
        return Err("no corpus/<part>/expect.json found".to_owned());
    }
    Ok(names)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Builds `pathcraft-cli` (debug) and returns the binary's path.
fn build_cli(root: &Path) -> Result<PathBuf, String> {
    let mut build = cargo();
    build.args(["build", "--locked", "--package", "pathcraft-cli"]);
    run(root, build)?;
    let target = metadata(root)?["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or("cargo metadata: no target_directory")?;
    Ok(target
        .join("debug")
        .join(format!("pathcraft-cli{}", std::env::consts::EXE_SUFFIX)))
}

/// The STEP corpus gate (`step_corpus`), with the CLI built only once the corpus checks pass.
fn step_corpus_gate(root: &Path) -> Result<step_corpus::Gate, String> {
    step_corpus::run(root, &|| build_cli(root))
}

/// Builds the CLI and runs `pathcraft-cli run` on every corpus job (nothing is written).
fn run_corpus(root: &Path) -> Result<Vec<CorpusRun>, String> {
    let bin = build_cli(root)?;
    let mut runs = Vec::new();
    for name in corpus_dirs(root)? {
        let expect_path = root.join("corpus").join(&name).join("expect.json");
        let expect = read_json(&expect_path)?;
        let job = expect["job"]
            .as_str()
            .ok_or_else(|| format!("corpus/{name}/expect.json: no `job`"))?;
        let job = format!("corpus/{name}/{job}");
        // Dev tool, not an output path: the runtime goes into target/corpus/report.json only.
        #[allow(clippy::disallowed_methods)]
        let t0 = std::time::Instant::now();
        let out = Command::new(&bin)
            .args(["--machines", "machines", "run", &job])
            .current_dir(root)
            .output()
            .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
        let runtime_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let result: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
            format!(
                "{job}: the CLI printed no JSON ({e}): {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })?;
        runs.push(CorpusRun {
            name,
            expect_path,
            expect,
            result,
            exit_ok: out.status.success(),
            runtime_ms,
        });
    }
    Ok(runs)
}

/// The floors of `corpus/<name>/expect.json` at a git revision, if the file exists there.
fn floors_at(root: &Path, rev: &str, name: &str) -> Option<BTreeMap<String, f64>> {
    let mut cmd = Command::new("git");
    cmd.args(["show", &format!("{rev}:corpus/{name}/expect.json")]);
    let text = output(root, cmd).ok()?;
    corpus::floors(&serde_json::from_str(&text).ok()?).ok()
}

/// Floors weaker than on `main` or `HEAD`, for every corpus part.
fn check_floors_not_lowered(root: &Path) -> Result<Vec<String>, String> {
    let mut errs = Vec::new();
    for name in corpus_dirs(root)? {
        let now = corpus::floors(&read_json(
            &root.join("corpus").join(&name).join("expect.json"),
        )?)
        .map_err(|e| format!("corpus/{name}/expect.json: {e}"))?;
        for rev in ["main", "HEAD"] {
            if let Some(before) = floors_at(root, rev, &name) {
                errs.extend(
                    corpus::check_not_lowered(&now, &before, rev)
                        .into_iter()
                        .map(|e| format!("corpus/{name}: {e}")),
                );
            }
        }
    }
    Ok(errs)
}

fn verify_corpus(root: &Path) -> Result<(), String> {
    let mut errs = check_floors_not_lowered(root)?;
    let runs = run_corpus(root)?;
    let mut parts = serde_json::Map::new();
    for r in &runs {
        let mut part_errs = Vec::new();
        let report = &r.result["value"]["report"];
        if !r.exit_ok || r.result["ok"] != Value::Bool(true) {
            part_errs.push(format!(
                "the run failed: {}",
                r.result["error"]["message"]
                    .as_str()
                    .unwrap_or("(no message)")
            ));
        } else if report["pass"] != Value::Bool(true) {
            part_errs.push("the oracle report does not pass".to_owned());
        }
        let errors = r.result["diagnostics"]
            .as_array()
            .map_or(0, |d| d.iter().filter(|d| d["severity"] == "error").count());
        if errors > 0 {
            part_errs.push(format!("{errors} error diagnostic(s)"));
        }
        let floors = corpus::floors(&r.expect)?;
        let measured = corpus::measure(&r.result).unwrap_or_default();
        part_errs.extend(corpus::check_metrics(&floors, &measured));
        println!(
            "verify-corpus: {:<16} {:>8.0} ms  {}",
            r.name,
            r.runtime_ms,
            measured
                .iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        errs.extend(part_errs.iter().map(|e| format!("corpus/{}: {e}", r.name)));
        parts.insert(
            r.name.clone(),
            serde_json::json!({
                "pass": part_errs.is_empty(),
                "measured": measured,
                "floors": floors,
                "runtime_ms": r.runtime_ms,
                "errors": part_errs,
            }),
        );
    }
    let dir = root.join("target").join("corpus");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let report = serde_json::to_string_pretty(&serde_json::json!({ "parts": parts }))
        .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("report.json"), report)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if errs.is_empty() {
        println!(
            "verify-corpus: {} parts pass, every floor met (target/corpus/report.json)",
            runs.len()
        );
        Ok(())
    } else {
        Err(format!(
            "verify-corpus: {} problem(s)\n  {}",
            errs.len(),
            errs.join("\n  ")
        ))
    }
}

fn floors(root: &Path, check_only: bool, raise: bool) -> Result<(), String> {
    let lowered = check_floors_not_lowered(root)?;
    if !lowered.is_empty() {
        return Err(format!(
            "floors: {} floor(s) lowered; floors only rise (owner approval needed)\n  {}",
            lowered.len(),
            lowered.join("\n  ")
        ));
    }
    if check_only {
        println!("floors: no floor is weaker than on main or HEAD");
        return Ok(());
    }
    for mut r in run_corpus(root)? {
        let measured = corpus::measure(&r.result).map_err(|e| format!("corpus/{}: {e}", r.name))?;
        for (k, floor) in corpus::floors(&r.expect)? {
            let (_, metric) = corpus::parse_floor(&k)?;
            let m = measured.get(metric).copied();
            println!(
                "floors: {:<16} {k:<18} floor {floor:<10} measured {}",
                r.name,
                m.map_or("-".to_owned(), |m| m.to_string())
            );
        }
        if raise {
            let changed = corpus::raise(&mut r.expect, &measured)?;
            if !changed.is_empty() {
                let mut text =
                    serde_json::to_string_pretty(&r.expect).map_err(|e| e.to_string())?;
                text.push('\n');
                std::fs::write(&r.expect_path, text)
                    .map_err(|e| format!("{}: {e}", r.expect_path.display()))?;
                println!("floors: raised corpus/{}: {}", r.name, changed.join(", "));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `test` gate leaves out exactly the golden tests, which the `golden` gate runs.
    #[test]
    fn the_full_test_skips_exactly_the_golden_tests() {
        let args = full_test_args();
        assert_eq!(args[..4], ["test", "--workspace", "--locked", "--"]);
        let skipped: Vec<&str> = args[4..]
            .chunks(2)
            .map(|c| {
                assert_eq!(c[0], "--skip");
                c[1].as_str()
            })
            .collect();
        assert_eq!(skipped, GOLDEN_TESTS);
    }
}
