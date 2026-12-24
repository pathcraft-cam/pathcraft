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

mod acceptance;
mod affected;
mod assets;
mod attribution;
mod corpus;
mod dist;
mod docs;
mod fuzz;
mod layers;
mod package;
mod queue;
mod roadmap;
mod site;
// The app's icon drawn in code, rendered at every size for the packages (M5.29).
// The window icon's `SIZE` and `pixels` serve the app only.
#[allow(dead_code)]
#[path = "../../apps/pathcraft/src/icon.rs"]
mod app_icon;
// PathCraft's own SHA-256 (FIPS 180-4), shared with the engine without a dependency on it.
#[path = "../../crates/engine/src/sha256.rs"]
mod sha256;
mod step_corpus;
// The engraved-text corpus part's font, generated in code (golden rule 8: never committed).
#[path = "../../crates/engine/src/test_font.rs"]
#[allow(dead_code)]
mod test_font;

use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  ci [--no-deny] [--quick] [--part checks|test|golden|corpus|test-a|test-b|test-c]
     [--packages <p>[,<p>...]] [--base <sha>] [--as-merged <Mn.k>]
                   run every gate below plus fmt, clippy, test and cargo deny; --quick
                   runs only the job crate's integration tests of `cargo test` and runs
                   golden with 8 threads only (D111): CI's pull request check, while the
                   merge queue runs the full set; --part runs
                   one of four parts that together are every gate but cargo deny, for
                   parallel CI jobs (D96): checks (fmt, clippy, consistency, layers,
                   wasm-check, assets, attribution, docs, site --check), test, golden,
                   corpus (floors --check, verify-corpus, step-corpus); test-a, test-b and
                   test-c are `test` again in three parts by test binary, each binary in
                   exactly one: test-a and test-b run the integration tests they name,
                   test-c everything else; --packages limits a test part to those packages'
                   tests (the queue passes the selection of `affected`); --base skips the
                   golden gate when nothing between <sha> and HEAD shapes output (the quick
                   check); --as-merged goes to the docs gate
  affected --base <sha> [--head <sha>]
                   what a change can affect (D111.7), as JSON: the changed workspace packages
                   and their dependents, whether output-shaping code or data changed, and the
                   merge queue's gate jobs that are needed; the change is <sha>..<head> (the
                   queue: its base and the merged tree) or <sha>...HEAD (a pull request).
                   Anything it cannot map selects everything
  consistency      the tests that check one crate's tables against another's (report codes,
                   commands, subcommands, the user guide's labels and command lines, the job
                   format's enums), by name; a renamed test fails the gate instead of
                   dropping out
  layers           crate layer rules, licence fields and lint headers (architecture §2)
  wasm-check       build the L0–L5 and L4½ crates for wasm32-unknown-unknown (§11), with
                   the optional features the gates check (`nest`)
  assets           every asset attributed, no font files (golden rule 8)
  attribution      every third-party crate that `cargo metadata` resolves for a release target
                   (the workspace with the gated features, and fuzz/) has a row in
                   ATTRIBUTION.md with the locked version (golden rule 5)
  docs [--as-merged <Mn.k>]
                   status lines, open owner questions and milestone states agree (golden
                   rule 6); a milestone `not started` may have no package done, counting the
                   pull request's own package as done: --as-merged names it, and on a
                   GitHub pull request run it is read from the title in $GITHUB_EVENT_PATH
  site [--check]   the docs site from the repository (commands, formats, machines, dialects,
                   docs) written to target/site/; --check builds it in memory only: every
                   internal link and anchor resolves, every command, format, machine, dialect
                   and doc has its page, no page is empty (external links are not fetched)
  roadmap          per milestone, the packages done (a ✓ in docs/roadmap.md or a merged pull
                   request), the open ones and their hours; the hours left to v1.0 and the 4th
                   axis
  golden [--bless | --wasi]
                   compare the corpus goldens in tests/golden byte for byte, with 1 and 8
                   threads (architecture §10); --bless rewrites them (and the generated
                   corpus parts) for review; --wasi runs the comparison built for
                   wasm32-wasip1 under wasmtime
  dist             the portable zip of this platform: both executables built in release mode
                   with the licence texts under licences/ (LICENSE-MIT, LICENSE-APACHE, NOTICE,
                   ATTRIBUTION.md, egui's font licences, jagua-rs's MPL-2.0 text and the note on
                   its source), the packed CLI checked from an empty directory, written to
                   <target>/dist/pathcraft-<version>-<host>.zip
  package [--format <f>[,<f>...]] [--binaries <dir>]
                   the installers with cargo-packager 0.11.8 (ATTRIBUTION.md, \"Build tools\"):
                   deb, appimage (Linux), nsis (the per-user Windows setup; on another host
                   from Windows executables in --binaries), zip (as `dist`); by default what
                   this host builds. Icons rendered from the one drawn in code, the licence
                   texts in every package; each package read back and checked, its CLI and
                   app run, its files listed; written to <target>/package/out. macOS (app,
                   dmg) waits for the owner's licence review
  verify-corpus    check every corpus part's committed verify report (tests/golden), on its
                   machine's dialect and on every other dialect of the build (or its listed
                   skip): present, passing, every metric meets its floor, no floor lowered
                   (oracle.md §5, D115); runs no job, so it means something after `golden`,
                   which proves the reports current; writes target/corpus/report.json
  acceptance       the controller acceptance sets (docs/gcode.md §9): per dialect, its corpus
                   parts posted and verified with pathcraft-cli, checked against their
                   goldens, written to target/acceptance/<dialect>/ with a manifest for the
                   owner's checklist
  floors [--check | --raise]
                   show each floor (per dialect) next to its measured value; --check only
                   checks that no floor is weaker than on main or HEAD; --raise writes the
                   measured values that are stricter, and missing ones (a floor is never
                   lowered)
  step-corpus      the STEP corpus (pathcraft-cam/pathcraft-corpus in local/corpus, cloned when
                   missing) at its pinned commit: every file checked against its SHA256SUMS,
                   then every STEP file imported with pathcraft-cli: at least the floor
                   imported, every failure an import error (docs/workflow.md, \"Corpus files\");
                   `ci` names it as not run when the corpus is missing and cannot be cloned
  fuzz [--minutes <m> | --hours <h>] [--jobs <n>] [target...]
                   run the `cargo fuzz` targets of fuzz/ (the G-code reader, the STL, DXF, SVG,
                   3MF and STEP imports, the job, machine and tool library loaders; all of them
                   unless named) on their seeds in fuzz/seeds/, each for the given time (15
                   minutes unless given), --jobs of them at once (one per core unless given);
                   lists every crash, out-of-memory input and timeout and fails on one. Needs
                   a nightly toolchain with cargo-fuzz; not part of `ci` (docs/workflow.md,
                   \"Fuzzing\")
  queue select | gated --head <sha> | plan --batch <f> --merge <f>
        (--result <r> | --gates <f>) --run-id <id> --run-url <url> | requeue --batch <f> --merge <f>
        (--main-moved <sha> | --tree <sha> | --push-refused <text>) --run-id <id>
        --run-url <url>
        [--repo <owner/name>]
                   the merge queue's decisions (D80, D83; docs/workflow.md, \"Merge queue\"),
                   read through `gh api` and printed as JSON: `select` the next batch of
                   labelled pull requests, `plan` the landing, statuses, comments and labels
                   after its gate, `requeue` the comments after a landing that did not
                   happen, `gated` whether a push to main was already gated by one batch";

/// The gates `ci` cannot run yet; it names them so a green run is not mistaken for a full one.
const PENDING_GATES: &[&str] = &[];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("ci") => ci_args(&args),
        Some("affected") => workspace_root().and_then(|root| affected_cmd(&root, &args)),
        Some("consistency") => workspace_root().and_then(|root| consistency(&root)),
        Some("layers") => workspace_root().and_then(|root| layers(&root)),
        Some("wasm-check") => workspace_root().and_then(|root| wasm_check(&root)),
        Some("assets") => workspace_root().and_then(|root| assets(&root)),
        Some("attribution") => workspace_root().and_then(|root| attribution(&root)),
        Some("docs") => {
            workspace_root().and_then(|root| docs(&root, own_package(&args)?.as_deref()))
        }
        Some("roadmap") => workspace_root().and_then(|root| roadmap(&root)),
        Some("site") => workspace_root().and_then(|root| site(&root, has(&args, "--check"))),
        Some("golden") => workspace_root().and_then(|root| {
            if has(&args, "--wasi") {
                golden_wasi(&root)
            } else {
                golden(&root, has(&args, "--bless"), GOLDEN_THREADS)
            }
        }),
        Some("dist") => workspace_root().and_then(|root| dist::run(&root, &metadata(&root)?)),
        Some("package") => workspace_root().and_then(|root| {
            let opts = package::parse_args(&args[1..], std::env::consts::OS)?;
            package::run(&root, &metadata(&root)?, &opts)
        }),
        Some("acceptance") => workspace_root().and_then(|root| {
            let bin = build_cli(&root)?;
            acceptance::run(&root, &bin, &|d| machines_on(&root, d))
        }),
        Some("verify-corpus") => workspace_root().and_then(|root| verify_corpus(&root)),
        Some("step-corpus") => workspace_root().and_then(|root| match step_corpus_gate(&root)? {
            step_corpus::Gate::Passed => Ok(()),
            step_corpus::Gate::Skipped(why) => Err(format!("step-corpus: not run: {why}")),
        }),
        Some("fuzz") => {
            workspace_root().and_then(|root| fuzz::run(&root, args.get(1..).unwrap_or_default()))
        }
        Some("queue") => queue::run(args.get(1..).unwrap_or_default()),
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

/// The value after `flag`, if the flag is given; a flag without a value is an error.
fn flag_value<'a>(args: &'a [String], flag: &str) -> Result<Option<&'a str>, String> {
    let mut rest = args.iter().skip(1);
    while let Some(a) = rest.next() {
        if a == flag {
            return match rest.next() {
                Some(v) if !v.starts_with("--") => Ok(Some(v.as_str())),
                _ => Err(format!("{flag} needs a value")),
            };
        }
    }
    Ok(None)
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
    // With the gated features on, so that the walk sees their dependencies and the allowances
    // that cover them (layers::FEATURE_ALLOWANCES).
    let mut cmd = cargo();
    cmd.args(["metadata", "--format-version", "1", "--locked"]);
    cmd.args(["--features", GATED_FEATURES]);
    let text = output(&root, cmd)?;
    let meta =
        serde_json::from_str(&text).map_err(|e| format!("cargo metadata: invalid JSON: {e}"))?;
    layers::run(&meta, &root)
}

/// Features that are off by default but pass the same gates as the default build: clippy, the
/// full test and wasm-check turn them on, and `deny.toml` lists them for cargo deny. `nest`
/// brings sparrow and jagua-rs (M5.16; ATTRIBUTION.md, "Nesting").
const GATED_FEATURES: &str = "pathcraft-nest/nest";

fn wasm_check(root: &Path) -> Result<(), String> {
    let crates = layers::workspace_crates(&metadata(root)?)?;
    let mut cmd = cargo();
    cmd.args(["build", "--locked", "--target", "wasm32-unknown-unknown"]);
    cmd.args(["--features", GATED_FEATURES]);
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

/// The repository's files: tracked ones plus new, not ignored ones, so a new file counts before
/// its commit.
fn repo_files(root: &Path) -> Result<Vec<String>, String> {
    let mut cmd = Command::new("git");
    cmd.args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]);
    let listed = output(root, cmd)?;
    Ok(listed
        .split('\0')
        .filter(|f| !f.is_empty() && root.join(f).is_file())
        .map(str::to_owned)
        .collect())
}

fn assets(root: &Path) -> Result<(), String> {
    let files = repo_files(root)?;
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

/// The third-party crates `cargo metadata` resolves for each release target, for one manifest.
fn release_graph(
    root: &Path,
    manifest: &str,
    features: Option<&str>,
    graph: &mut BTreeMap<attribution::Crate, std::collections::BTreeSet<String>>,
) -> Result<Vec<usize>, String> {
    let mut counts = Vec::new();
    for target in attribution::RELEASE_TARGETS {
        let mut cmd = cargo();
        cmd.args(["metadata", "--format-version", "1", "--locked"]);
        cmd.args(["--manifest-path", manifest, "--filter-platform", target]);
        if let Some(features) = features {
            cmd.args(["--features", features]);
        }
        let meta = serde_json::from_str(&output(root, cmd)?)
            .map_err(|e| format!("cargo metadata: invalid JSON: {e}"))?;
        let crates = attribution::graph_crates(&meta)?;
        counts.push(crates.len());
        for c in crates {
            graph.entry(c).or_default().insert((*target).to_owned());
        }
    }
    Ok(counts)
}

fn attribution(root: &Path) -> Result<(), String> {
    let mut graph = BTreeMap::new();
    let workspace = release_graph(root, "Cargo.toml", Some(GATED_FEATURES), &mut graph)?;
    let in_workspace = graph.len();
    // The fuzz crate is no workspace member and has its own lock file (ATTRIBUTION.md, "Fuzzing").
    release_graph(root, "fuzz/Cargo.toml", None, &mut graph)?;
    let mut locked = attribution::locked_crates(&read(root, "Cargo.lock")?.1);
    locked.extend(attribution::locked_crates(
        &read(root, "fuzz/Cargo.lock")?.1,
    ));
    let rows = attribution::rows(&read(root, "ATTRIBUTION.md")?.1);
    let report = attribution::check(&graph, &locked, &rows);
    for note in &report.notes {
        println!("attribution: note: {note}");
    }
    if !report.errors.is_empty() {
        return Err(format!(
            "attribution: {} violation(s)\n  {}",
            report.errors.len(),
            report.errors.join("\n  ")
        ));
    }
    let per_target: Vec<String> = attribution::RELEASE_TARGETS
        .iter()
        .zip(&workspace)
        .map(|(t, n)| format!("{t} {n}"))
        .collect();
    println!(
        "attribution: {} third-party crates ({in_workspace} in the workspace graph: {}; {} more \
         under fuzz/), {} rows, {} of them for locked crates outside the release targets; every \
         crate has its row at the locked version",
        graph.len(),
        per_target.join(", "),
        graph.len() - in_workspace,
        rows.len(),
        report.notes.len()
    );
    Ok(())
}

fn read(root: &Path, path: &str) -> Result<(String, String), String> {
    std::fs::read_to_string(root.join(path))
        .map(|text| (path.to_owned(), text))
        .map_err(|e| format!("cannot read {path}: {e}"))
}

/// The package of the pull request under check, for the docs gate: `--as-merged <Mn.k>`, or on
/// a GitHub `pull_request` run the package its title names (`Mn.k: …`, a shared change's too).
/// `None` for a `chore:` or `Dn:` title, on `main` and in the nightly run (`push`, `schedule`),
/// and in the merge queue: queue.yml runs on `pull_request_target`, `workflow_run` and
/// `workflow_dispatch`, ci.yml on `merge_group` (D129), and the batch or merge group already
/// holds the pull requests' merges, which `merged_packages` counts.
fn own_package(args: &[String]) -> Result<Option<String>, String> {
    if let Some(id) = flag_value(args, "--as-merged")? {
        return match roadmap::package_id(id) {
            Some((_, parsed, "")) if parsed == id => Ok(Some(parsed)),
            _ => Err(format!("--as-merged {id:?} is no package ID (Mn.k)")),
        };
    }
    if std::env::var("GITHUB_EVENT_NAME").ok().as_deref() != Some("pull_request") {
        return Ok(None);
    }
    let path = std::env::var("GITHUB_EVENT_PATH")
        .map_err(|_| "a pull_request run without $GITHUB_EVENT_PATH".to_owned())?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok(event_package(&text))
}

/// The package a `pull_request` event's title names.
fn event_package(event: &str) -> Option<String> {
    let event: serde_json::Value = serde_json::from_str(event).ok()?;
    roadmap::title_package(event.get("pull_request")?.get("title")?.as_str()?)
}

fn docs(root: &Path, own: Option<&str>) -> Result<(), String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join("docs"))
        .map_err(|e| format!("cannot read docs/: {e}"))?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md"))
        .map(|n| format!("docs/{n}"))
        .collect();
    // The user guide's pages are docs too.
    names.extend(
        std::fs::read_dir(root.join("docs/guide"))
            .map_err(|e| format!("cannot read docs/guide/: {e}"))?
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .map(|n| format!("docs/guide/{n}")),
    );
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
        merged: &merged_packages(root, detail)?,
        own,
    });
    if let Some(id) = own {
        println!("docs: this pull request's {id} counts as done for the milestone states");
    }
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

/// Builds the docs site and checks it; without `check_only` it is also written to
/// `target/site/` (even with problems, so they can be looked at).
fn site(root: &Path, check_only: bool) -> Result<(), String> {
    // Dev tool: the runtime is printed, it is not part of the site.
    #[allow(clippy::disallowed_methods)]
    let t0 = std::time::Instant::now();
    let inputs = site::Inputs::read(root, repo_files(root)?.into_iter().collect())?;
    let built = site::build(&inputs);
    let errs = site::problems(&built, &inputs);
    let dir = root.join("target").join("site");
    if !check_only {
        site::write(&built, &dir)?;
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let at = if check_only {
        String::new()
    } else {
        format!(", written to {}", dir.display())
    };
    if errs.is_empty() {
        println!(
            "site: {}; every link resolves, every page is there ({ms:.0} ms{at})",
            site::summary(&built)
        );
        Ok(())
    } else {
        Err(format!(
            "site: {} problem(s){at}\n  {}",
            errs.len(),
            errs.join("\n  ")
        ))
    }
}

/// The last commit of `main` that HEAD contains (`git merge-base HEAD origin/main`), or `None`
/// without an `origin/main` (a clone that fetched only the commit under test).
fn main_base(root: &Path) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(["rev-parse", "--verify", "--quiet", "origin/main^{commit}"]);
    output(root, cmd).ok()?;
    let mut cmd = Command::new("git");
    cmd.args(["merge-base", "HEAD", "origin/main"]);
    let base = output(root, cmd).ok()?.trim().to_owned();
    is_commit(&base).then_some(base)
}

/// Package ID → the pull requests merged for it in HEAD's history, a shared change's only for
/// a package that is one in the plan `detail` (`roadmap::Merged::counted`). The history read is
/// HEAD's first parents together with those of the last `main` commit HEAD contains
/// ([`main_base`]): a feature branch that merged `main` with a merge commit holds main's pull
/// request merges only on a second parent, yet they are in its tree. Nothing past that commit
/// counts, so a branch behind `main` is judged by what it holds; on `main` itself the two are
/// the same history. A merge-queue merge is read from its pull request's own commits; one whose
/// commits a shallow clone lacks is named on stderr, as `docs` names its shallow history.
fn merged_packages(root: &Path, detail: &str) -> Result<BTreeMap<String, Vec<u32>>, String> {
    let mut cmd = Command::new("git");
    cmd.args([
        "log",
        "--first-parent",
        "--format=%H%x1f%s%x1f%b%x1e",
        "HEAD",
    ]);
    if let Some(base) = main_base(root) {
        cmd.arg(base);
    }
    let log = output(root, cmd)?;
    let pr_side = |hash: &str| -> Option<String> {
        if !is_commit(hash) {
            return None;
        }
        let mut cmd = Command::new("git");
        cmd.args([
            "log",
            "--reverse",
            "--no-merges",
            "--format=%s%x1f%b%x1e",
            &format!("{hash}^1..{hash}^2"),
        ]);
        output(root, cmd).ok()
    };
    let merged = roadmap::merged(&log, &pr_side);
    if !merged.unread.is_empty() {
        let prs: Vec<String> = merged.unread.iter().map(|n| format!("#{n}")).collect();
        eprintln!(
            "roadmap: shallow clone; the merge-queue merges of {} are not counted",
            prs.join(", ")
        );
    }
    // A plan that does not parse is the `docs` and `roadmap` errors' to report; here it only
    // means no row is known as a shared change.
    let milestones = roadmap::parse(detail).unwrap_or_default();
    Ok(merged.counted(&milestones))
}

fn roadmap(root: &Path) -> Result<(), String> {
    let detail = read(root, "docs/roadmap.md")?.1;
    let milestones = roadmap::parse(&detail)?;
    println!(
        "{}",
        roadmap::report(&milestones, &merged_packages(root, &detail)?)?
    );
    Ok(())
}

/// Every gate of `ci`, in the order it runs them.
const CI_GATES: &[&str] = &[
    "fmt",
    "clippy",
    "consistency",
    "test",
    "layers",
    "wasm-check",
    "assets",
    "attribution",
    "docs",
    "site --check",
    "golden",
    "floors --check",
    "verify-corpus",
    "step-corpus",
    "deny",
];

/// The parts of `ci --part` (D96): CI runs them as parallel jobs on the same tree. Together they
/// are every gate but `deny`, which CI runs with cargo-deny's own action; each gate is in exactly
/// one part (a test checks both).
const CI_PARTS: &[(&str, &[&str])] = &[
    (
        "checks",
        &[
            "fmt",
            "clippy",
            "consistency",
            "layers",
            "wasm-check",
            "assets",
            "attribution",
            "docs",
            "site --check",
        ],
    ),
    ("test", &["test"]),
    ("golden", &["golden"]),
    (
        "corpus",
        &["floors --check", "verify-corpus", "step-corpus"],
    ),
];

/// The `test` gate in three parts by test binary (`ci --part test-a|test-b|test-c`), which CI
/// runs as parallel jobs because `cargo test` runs the binaries one after another. A part runs
/// the same binaries with the same arguments as the whole gate, so the results are the same.
/// `test-a` and `test-b` name the long integration tests, grouped to about equal run times, and
/// run the shares of [`TEST_LIB_SHARES`]; `test-c` runs every other integration test, every
/// other unit test of a library, binary or example that has tests, and every doctest, and builds
/// the examples as the whole gate does. A test binary or test nobody names here is therefore run
/// by `test-c`.
const TEST_PARTS: &[(&str, &[&str])] = &[
    (
        "test-a",
        &[
            "cancel",
            "engagement",
            "playback",
            "reference_equal",
            "snapshots",
            "thread_sweep",
            "threads",
            "vcarve_corpus",
        ],
    ),
    ("test-b", &["mutation", "thread_mill", "tridexel_corpus"]),
    ("test-c", &[]),
];
/// The part of [`TEST_PARTS`] that runs whatever the others do not name.
const TEST_REST: &str = "test-c";

/// The unit tests of a library that run outside [`TEST_REST`], by name: `(part, package,
/// filters)`. The part runs the library's unit tests with the filters, the same arguments as the
/// whole gate otherwise; [`TEST_REST`] runs them with a `--skip` for each filter. libtest matches
/// both by substring, so a test runs in exactly one part as long as no test name outside what a
/// filter means contains it, which a test checks: a filter is a top-level module of the library,
/// `<module>::`, whose name no other module of the workspace ends with, or one test,
/// `<module>::<fn>`, of a top-level module file, where no other function of the workspace has a
/// name that starts with `<fn>` (for modules whose names another crate also uses). A test no
/// filter names runs in [`TEST_REST`].
/// The engine's unit tests are one test binary of about 45 minutes on the CI runner, more than
/// the rest of [`TEST_REST`]; the shares are grouped by the time each test took in a run of the
/// whole binary with `--report-time`, so that the three parts take about equally long.
const TEST_LIB_SHARES: &[(&str, &str, &[&str])] = &[
    (
        "test-a",
        "pathcraft-engine",
        &[
            "adaptive_level_tests::",
            "cancel_tests::a_cancel_in_the_verification_of_a_split_job_stops_it",
            "cancel_tests::a_cancel_in_the_verification_stops_gcode_verify_and_render",
            "cancel_tests::a_cancel_in_the_verification_stops_job_run_and_keeps_nothing",
            "chamfer_tests::",
            "corpus_m4_tests::",
            "corpus_tests::",
            "cycle_time::",
            "dropcutter_body_tests::",
            "dropcutter_oracle_tests::",
            "dropcutter_tests::",
            "engagement_tests::",
            "engrave_tests::",
            "hemisphere_offset_tests::",
            "machine_library_tests::",
            "nesting_tests::",
            "part_transform_tests::",
            "rotary_tests::a_square_bar_faced_from_four_sides_is_posted_and_verified",
            "sim_region_tests::",
            "steep_shallow_tests::",
            "step_tests::",
            "tests::the_verifier_judges_a_flat_program_run_with_a_ball_or_bull_nose_end_mill",
            "thread_tests::a_hole_drawn_above_the_minor_diameter_ends_the_crest_there",
            "thread_tests::a_stud_drawn_below_the_major_diameter_ends_the_crest_there",
            "vcarve_tests::",
            "zlevel_tests::",
        ],
    ),
    (
        "test-b",
        "pathcraft-engine",
        &[
            "adaptive_tests::",
            "cancel_tests::a_token_set_at_any_checkpoint_stops_job_run_and_changes_nothing",
            "cancel_tests::the_material_subtraction_and_the_contours_check_the_token",
            "cleared_tests::",
            "commands::",
            "corpus_3d_tests::",
            "corpus_nest_tests::",
            "cutter_kinds_tests::",
            "edit_tests::",
            "feed_tests::",
            "indexed_tests::",
            "laser_tests::",
            "minimum_tests::",
            "plan_cache::",
            "pose_tests::",
            "projected_tests::the_engraved_barrel_runs_and_passes",
            "rest3d_tests::",
            "rotary_tests::gcode_verify_judges_a_rotary_program_and_estimates_it",
            "text_tests::",
            "thread_tests::a_partial_profile_mill_cuts_within_the_deepest_root",
            "thread_tests::an_m6_internal_thread_generates_posts_and_verifies",
            "threemf_tests::",
            "waterline_tests::",
            "zlevel_morph_tests::",
        ],
    ),
];

/// The `cargo test` arguments that run `filters` of the unit tests of `package`'s library: the
/// whole gate's arguments with `-p package --lib` for `--workspace`, and the filters after the
/// gate's own test arguments.
fn lib_share_args(package: &str, filters: &[&str]) -> Vec<String> {
    let mut args = full_test_args();
    if let Some(ws) = args.iter().position(|a| a == "--workspace") {
        args.splice(ws..=ws, ["-p".to_owned(), package.to_owned()]);
    }
    let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args.insert(at, "--lib".to_owned());
    args.extend(filters.iter().map(|f| (*f).to_owned()));
    args
}

/// The `--skip` arguments that leave out of [`TEST_REST`] what the shares of `packages`' unit
/// tests run elsewhere (every share without `packages`).
fn lib_share_skips(packages: Option<&BTreeSet<String>>) -> Vec<String> {
    TEST_LIB_SHARES
        .iter()
        .filter(|(_, pkg, _)| packages.is_none_or(|sel| sel.contains(*pkg)))
        .flat_map(|(_, _, filters)| filters.iter())
        .flat_map(|f| ["--skip".to_owned(), (*f).to_owned()])
        .collect()
}

/// The `cargo test` argument lists of the `test` gate: all of it (`part` is `None` or `test`), or
/// one of [`TEST_PARTS`]. `tests` are the names of the workspace's integration test targets and
/// `examples` those of its examples that are tested (`test = true`). A name in a part that is no
/// such target is an error, so a renamed test cannot drop out of its part unseen.
fn test_commands(
    part: Option<&str>,
    tests: &[String],
    examples: &[String],
) -> Result<Vec<Vec<String>>, String> {
    let command = |targets: &[String]| {
        let mut args = full_test_args();
        // Before the `--` that starts the test binaries' own arguments.
        let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.splice(at..at, targets.iter().cloned());
        args
    };
    let named = |names: &[&str]| -> Vec<String> {
        names
            .iter()
            .flat_map(|n| ["--test".to_owned(), (*n).to_owned()])
            .collect()
    };
    let Some(part) = part.filter(|p| *p != "test") else {
        return Ok(vec![command(&[])]);
    };
    let Some((_, own)) = TEST_PARTS.iter().find(|(name, _)| *name == part) else {
        return Err(format!("ci: {part:?} is no part of the test gate"));
    };
    for (name, members) in TEST_PARTS {
        if let Some(missing) = members.iter().find(|m| !tests.iter().any(|t| t == *m)) {
            return Err(format!(
                "ci: --part {name} names the integration test {missing:?}, which the workspace does not have"
            ));
        }
    }
    if part != TEST_REST {
        let mut commands = vec![command(&named(own))];
        commands.extend(
            TEST_LIB_SHARES
                .iter()
                .filter(|(p, _, filters)| *p == part && !filters.is_empty())
                .map(|(_, pkg, filters)| lib_share_args(pkg, filters)),
        );
        return Ok(commands);
    }
    let elsewhere: Vec<&str> = TEST_PARTS
        .iter()
        .flat_map(|(_, members)| members.iter().copied())
        .collect();
    let mut rest: Vec<&str> = tests
        .iter()
        .map(String::as_str)
        .filter(|t| !elsewhere.contains(t))
        .collect();
    rest.sort_unstable();
    rest.dedup();
    let mut targets: Vec<String> = vec!["--lib".to_owned(), "--bins".to_owned()];
    for e in examples {
        targets.extend(["--example".to_owned(), e.clone()]);
    }
    targets.extend(named(&rest));
    // Doctests run only without another target selection, so they get a run of their own. The
    // whole gate also builds the examples it does not test; so does this part.
    let build_examples: Vec<String> = [
        "build",
        "--workspace",
        "--locked",
        "--features",
        GATED_FEATURES,
        "--examples",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    // The unit tests that the other parts run are skipped here; doctests are none of them.
    let mut units = command(&targets);
    units.extend(lib_share_skips(None));
    Ok(vec![units, command(&["--doc".to_owned()]), build_examples])
}

/// The workspace's packages, from `cargo metadata --no-deps`.
fn workspace_packages(root: &Path) -> Result<Vec<affected::Package>, String> {
    let mut cmd = cargo();
    cmd.args(["metadata", "--no-deps", "--format-version", "1", "--locked"]);
    let meta: Value = serde_json::from_str(&output(root, cmd)?)
        .map_err(|e| format!("cargo metadata: invalid JSON: {e}"))?;
    affected::packages(&meta, root)
}

/// The names of the workspace's integration test targets and of its tested examples.
fn target_names(ws: &[affected::Package]) -> (Vec<String>, Vec<String>) {
    let mut tests: Vec<String> = ws.iter().flat_map(|p| p.tests.iter().cloned()).collect();
    let mut examples: Vec<String> = ws
        .iter()
        .flat_map(|p| p.tested_examples.iter().cloned())
        .collect();
    for list in [&mut tests, &mut examples] {
        list.sort_unstable();
        list.dedup();
    }
    (tests, examples)
}

#[cfg(test)]
fn test_targets(root: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    Ok(target_names(&workspace_packages(root)?))
}

/// A part of the test gate limited to the packages of a selection (`ci --part … --packages`,
/// D111.7): the same `cargo test` arguments as [`test_commands`], with `-p` for the selected
/// packages instead of `--workspace`, and only the targets those packages own. The gated
/// feature is named only when a selected package depends on its crate (cargo refuses it
/// otherwise). An empty list means that nothing in the part is affected.
fn restricted_test_commands(
    part: &str,
    ws: &[affected::Package],
    sel: &BTreeSet<String>,
) -> Result<Vec<Vec<String>>, String> {
    let Some((_, own)) = TEST_PARTS.iter().find(|(name, _)| *name == part) else {
        return Err(format!("ci: {part:?} is no part of the test gate"));
    };
    if let Some(unknown) = sel.iter().find(|n| !ws.iter().any(|p| &p.name == *n)) {
        return Err(format!(
            "ci: --packages names {unknown:?}, which is no workspace package"
        ));
    }
    let selected: Vec<&affected::Package> = ws.iter().filter(|p| sel.contains(&p.name)).collect();
    let strs = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
    let with = |cmd: &str, pkgs: &BTreeSet<String>, targets: Vec<String>, own_args: bool| {
        let mut a = strs(&[cmd, "--locked"]);
        for p in pkgs {
            a.extend(["-p".to_owned(), p.clone()]);
        }
        // Each command names the gated feature only when cargo takes it for its packages: a
        // selection that reaches the gated crate through the engine builds it with the engine's
        // default features anyway, as the whole gate does.
        if affected::names_feature_of(ws, pkgs, "pathcraft-nest") {
            a.extend(strs(&["--features", GATED_FEATURES]));
        }
        a.extend(targets);
        if own_args {
            a.push("--".to_owned());
            for t in GOLDEN_TESTS {
                a.extend(["--skip".to_owned(), (*t).to_owned()]);
            }
        }
        a
    };
    let named = |names: &[&str]| -> Vec<String> {
        names
            .iter()
            .flat_map(|n| ["--test".to_owned(), (*n).to_owned()])
            .collect()
    };
    if part != TEST_REST {
        let mut owners = BTreeSet::new();
        let mut tests = Vec::new();
        for t in *own {
            let mine: Vec<&String> = selected
                .iter()
                .filter(|p| p.tests.iter().any(|x| x == t))
                .map(|p| &p.name)
                .collect();
            if !mine.is_empty() {
                tests.push(*t);
                owners.extend(mine.into_iter().cloned());
            }
        }
        let mut commands = Vec::new();
        if !tests.is_empty() {
            commands.push(with("test", &owners, named(&tests), true));
        }
        // Without filters a share would run every unit test of the library.
        let shares = TEST_LIB_SHARES
            .iter()
            .filter(|(p, _, filters)| *p == part && !filters.is_empty());
        for (_, pkg, filters) in shares {
            if selected.iter().any(|p| p.name == *pkg && p.has_lib) {
                let one = BTreeSet::from([(*pkg).to_owned()]);
                let mut c = with("test", &one, vec!["--lib".to_owned()], true);
                c.extend(filters.iter().map(|f| (*f).to_owned()));
                commands.push(c);
            }
        }
        return Ok(commands);
    }
    if selected.is_empty() {
        return Ok(Vec::new());
    }
    let elsewhere: Vec<&str> = TEST_PARTS
        .iter()
        .flat_map(|(_, members)| members.iter().copied())
        .collect();
    let mut targets = Vec::new();
    if selected.iter().any(|p| p.has_lib) {
        targets.push("--lib".to_owned());
    }
    if selected.iter().any(|p| p.has_bins) {
        targets.push("--bins".to_owned());
    }
    let mut rest: Vec<&str> = selected
        .iter()
        .flat_map(|p| p.tests.iter().map(String::as_str))
        .filter(|t| !elsewhere.contains(t))
        .collect();
    rest.sort_unstable();
    rest.dedup();
    let mut examples: Vec<&str> = selected
        .iter()
        .flat_map(|p| p.tested_examples.iter().map(String::as_str))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    for e in examples {
        targets.extend(["--example".to_owned(), e.to_owned()]);
    }
    targets.extend(named(&rest));
    let mut commands = Vec::new();
    if !targets.is_empty() {
        let mut units = with("test", sel, targets, true);
        units.extend(lib_share_skips(Some(sel)));
        commands.push(units);
    }
    // Doctests run only without another target selection, and only for libraries.
    let libs: BTreeSet<String> = selected
        .iter()
        .filter(|p| p.has_lib)
        .map(|p| p.name.clone())
        .collect();
    if !libs.is_empty() {
        commands.push(with("test", &libs, vec!["--doc".to_owned()], true));
    }
    // The whole gate builds every example; so does this part for the selected packages.
    let with_examples: BTreeSet<String> = selected
        .iter()
        .filter(|p| !p.examples.is_empty())
        .map(|p| p.name.clone())
        .collect();
    if !with_examples.is_empty() {
        commands.push(with(
            "build",
            &with_examples,
            vec!["--examples".to_owned()],
            false,
        ));
    }
    Ok(commands)
}

/// Whether `s` names a commit by its hash (7 to 40 hex digits), so that it cannot reach git as
/// an option.
fn is_commit(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// The changed files, both names of a rename: from `base` to `head` (`git diff base head`, the
/// trees themselves, as the merge queue compares its base with the merged tree), or without
/// `head` from where HEAD left `base` (`git diff base...HEAD`, a pull request's own changes).
fn changed_files(root: &Path, base: &str, head: Option<&str>) -> Result<Vec<String>, String> {
    if !is_commit(base) || head.is_some_and(|h| !is_commit(h)) {
        return Err(format!("{base:?} or {head:?} is no commit"));
    }
    let mut cmd = Command::new("git");
    cmd.args(["diff", "--name-only", "--no-renames", "-z"]);
    match head {
        Some(h) => cmd.args([base, h]),
        None => cmd.arg(format!("{base}...HEAD")),
    };
    Ok(output(root, cmd)?
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect())
}

/// For each file of a data directory, the packages whose Rust sources name it
/// ([`affected::path_refs`]), data or another package's. xtask is left out: what it reads of the repository is what the
/// gates of the `checks` job read (docs, site, assets, attribution), which every change runs,
/// and a change of xtask itself selects everything.
fn data_readers(
    root: &Path,
    ws: &[affected::Package],
) -> Result<impl Fn(&str) -> BTreeSet<String>, String> {
    let mut refs: Vec<(String, String)> = Vec::new();
    for p in ws.iter().filter(|p| p.name != "xtask") {
        let mut stack = vec![root.join(&p.dir)];
        let mut seen = 0usize;
        while let Some(dir) = stack.pop() {
            seen = seen.saturating_add(1);
            if seen > 100_000 {
                return Err(format!("{}: too many directories", p.dir));
            }
            let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for entry in entries {
                let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if path.is_dir() {
                    if name != "target" && !name.starts_with('.') {
                        stack.push(path);
                    }
                } else if name.ends_with(".rs") {
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    for r in affected::path_refs(&text) {
                        refs.push((p.name.clone(), r));
                    }
                    let file_dir = path
                        .parent()
                        .and_then(|d| d.strip_prefix(root).ok())
                        .and_then(|d| d.to_str())
                        .unwrap_or("")
                        .replace('\\', "/");
                    for r in affected::relative_refs(&text, &[&file_dir, &p.dir]) {
                        refs.push((p.name.clone(), r));
                    }
                }
            }
        }
    }
    refs.sort();
    refs.dedup();
    Ok(move |f: &str| {
        refs.iter()
            .filter(|(_, r)| affected::covers(r, f))
            .map(|(p, _)| p.clone())
            .collect()
    })
}

/// `cargo xtask affected --base <sha> [--head <sha>]`: the selection, as JSON.
fn affected_cmd(root: &Path, args: &[String]) -> Result<(), String> {
    let ws = workspace_packages(root)?;
    let readers = data_readers(root, &ws)?;
    let base =
        flag_value(args, "--base")?.ok_or_else(|| "affected: --base <sha> is needed".to_owned())?;
    let files = changed_files(root, base, flag_value(args, "--head")?)?;
    let sel = affected::select(&ws, &readers, &files);
    println!(
        "{}",
        affected::to_json(
            &sel,
            &affected::jobs(&sel, &ws, TEST_PARTS, TEST_LIB_SHARES)
        )
    );
    Ok(())
}

/// The gates a `ci` run takes, in order, and the ones its flags leave out (with the flag).
fn ci_gates(
    no_deny: bool,
    quick: bool,
    part: Option<&str>,
) -> Result<(Vec<&'static str>, Vec<String>), String> {
    const TEST_ONLY: &[&str] = &["test"];
    let members = match part {
        None => None,
        // A part of the test gate is that gate alone.
        Some(p) if TEST_PARTS.iter().any(|(name, _)| *name == p) => Some(TEST_ONLY),
        Some(p) => Some(
            CI_PARTS
                .iter()
                .find(|(name, _)| *name == p)
                .map(|(_, gates)| *gates)
                .ok_or_else(|| {
                    let names: Vec<&str> =
                        CI_PARTS.iter().chain(TEST_PARTS).map(|(n, _)| *n).collect();
                    format!("ci: --part {p:?} is none of {}", names.join(", "))
                })?,
        ),
    };
    let mut run = Vec::new();
    let mut skipped = Vec::new();
    for gate in CI_GATES {
        let in_part = members.is_none_or(|m| m.contains(gate));
        if *gate == "test" && quick {
            // The quick check's test gate is the job crate's integration tests alone
            // ([`QUICK_TEST_ARGS`]); a part of the full test gate has nothing left.
            if part.is_none_or(|p| p == "test") {
                run.push(*gate);
                skipped.push("test beyond pathcraft-job's integration tests (--quick)".to_owned());
            } else if in_part {
                skipped.push("test (--quick)".to_owned());
            }
        } else if *gate == "deny" && (no_deny || part.is_some()) {
            if no_deny {
                skipped.push("deny (--no-deny)".to_owned());
            }
        } else if in_part {
            run.push(*gate);
            if *gate == "golden" && quick {
                skipped.push("golden with 1 thread (--quick)".to_owned());
            }
        }
    }
    if let Some(p) = part {
        skipped.push(format!("every gate outside --part {p}"));
    }
    if run.is_empty() {
        return Err("ci: these flags leave no gate to run".to_owned());
    }
    Ok((run, skipped))
}

/// The gates of [`ci_gates`] in order; runs them all and reports each failure, so one run shows
/// everything. `quick` runs only the job crate's integration tests of `cargo test` and names
/// the rest as not run; `part` runs one
/// of [`CI_PARTS`].
/// `cargo xtask ci` with its flags.
fn ci_args(args: &[String]) -> Result<(), String> {
    let part = flag_value(args, "--part")?;
    let packages: Option<BTreeSet<String>> = flag_value(args, "--packages")?.map(|p| {
        p.split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    });
    if packages.is_some() && !part.is_some_and(|p| TEST_PARTS.iter().any(|(n, _)| *n == p)) {
        return Err("ci: --packages goes with --part test-a, test-b or test-c".to_owned());
    }
    let base = flag_value(args, "--base")?;
    if let Some(b) = base
        && !is_commit(b)
    {
        return Err(format!("ci: --base {b:?} is no commit"));
    }
    ci(
        has(args, "--no-deny"),
        has(args, "--quick"),
        part,
        packages.as_ref(),
        base,
        own_package(args)?.as_deref(),
    )
}

fn ci(
    no_deny: bool,
    quick: bool,
    part: Option<&str>,
    packages: Option<&BTreeSet<String>>,
    base: Option<&str>,
    own: Option<&str>,
) -> Result<(), String> {
    let (mut gates, mut skipped) = ci_gates(no_deny, quick, part)?;
    let root = workspace_root()?;
    // The golden gate only when the change since `base` can alter output (D111.7).
    if let Some(base) = base
        && gates.contains(&"golden")
    {
        let ws = workspace_packages(&root)?;
        let sel = affected::select(
            &ws,
            &data_readers(&root, &ws)?,
            &changed_files(&root, base, None)?,
        );
        if sel.all.is_none() && !sel.output {
            gates.retain(|g| *g != "golden");
            skipped.push(format!("golden (nothing since {base} shapes output)"));
        }
    }
    let cargo_step = |args: &[&str]| {
        let mut cmd = cargo();
        cmd.args(args);
        run(&root, cmd)
    };
    // The skip reasons of gates that found they cannot run (the STEP corpus without access).
    let mut not_run = Vec::new();
    let mut failed = Vec::new();
    for name in &gates {
        println!("== xtask ci: {name}");
        let result = match *name {
            "fmt" => cargo_step(&["fmt", "--all", "--check"]),
            "clippy" => cargo_step(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--features",
                GATED_FEATURES,
                "--",
                "-D",
                "warnings",
            ]),
            // Only a part of the gate needs the list of test targets.
            "test" => (if quick {
                Ok(vec![
                    QUICK_TEST_ARGS.iter().map(|a| (*a).to_owned()).collect(),
                ])
            } else if part.is_none_or(|p| p == "test") {
                test_commands(part, &[], &[])
            } else {
                workspace_packages(&root).and_then(|ws| match (part, packages) {
                    (Some(p), Some(sel)) => restricted_test_commands(p, &ws, sel),
                    _ => {
                        let (tests, examples) = target_names(&ws);
                        test_commands(part, &tests, &examples)
                    }
                })
            })
            .and_then(|commands| {
                if commands.is_empty() {
                    println!("test: nothing in this part is affected");
                }
                // Every command runs, so that one failure does not hide another.
                let mut failed = 0usize;
                for args in &commands {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    if let Err(e) = cargo_step(&args) {
                        eprintln!("xtask ci: test: {e}");
                        failed = failed.saturating_add(1);
                    }
                }
                if failed == 0 {
                    Ok(())
                } else {
                    Err(format!(
                        "{failed} of {} cargo test runs failed",
                        commands.len()
                    ))
                }
            }),
            "consistency" => consistency(&root),
            "layers" => layers(&root),
            "wasm-check" => wasm_check(&root),
            "assets" => assets(&root),
            "attribution" => attribution(&root),
            "docs" => docs(&root, own),
            "site --check" => site(&root, true),
            "golden" => golden(&root, false, golden_threads(quick)),
            "floors --check" => floors(&root, true, false),
            "verify-corpus" => verify_corpus(&root),
            "step-corpus" => step_corpus_gate(&root).map(|gate| {
                if let step_corpus::Gate::Skipped(why) = gate {
                    println!("step-corpus: not run: {why}");
                    not_run.push(format!("step-corpus ({why})"));
                }
            }),
            "deny" => cargo_step(&["deny", "--locked", "check"]),
            other => Err(format!("no such gate {other:?}")),
        };
        if let Err(e) = result {
            eprintln!("xtask ci: {name}: {e}");
            failed.push(*name);
        }
    }
    let mut all_skipped: Vec<String> = PENDING_GATES.iter().map(|g| (*g).to_owned()).collect();
    all_skipped.append(&mut skipped);
    all_skipped.extend(not_run.iter().cloned());
    if !all_skipped.is_empty() {
        println!("== xtask ci: not run: {}", all_skipped.join(", "));
    }
    if failed.is_empty() {
        println!(
            "== xtask ci: {} gates passed",
            gates.len().saturating_sub(not_run.len())
        );
        Ok(())
    } else {
        Err(format!("ci: failed: {}", failed.join(", ")))
    }
}

/// The `consistency` gate: the tests that check tables in one crate against those of another
/// (every report code has an explanation and a sentence in the app, every command is documented
/// and its examples run, every subcommand and guide label names a real one, every enum the job
/// format has has words in the app, every command line of the user guide runs and answers as
/// the guide says). All but the guide's command lines finish in seconds, and those take about
/// 25 s; the quick check of a pull request runs them, so a batch of the merge queue does not fail
/// on them alone. The full `test` gate runs them again. Each entry is a package, its test target and the tests, by exact name.
/// The engine's entry is built as the `golden` gate builds it, so the two share one build.
const CONSISTENCY_TESTS: &[(&str, &str, &[&str])] = &[
    (
        "pathcraft-engine",
        "--lib",
        &[
            "corpus_tests::every_part_names_every_other_dialect",
            "explain_tests::every_code_has_an_explanation",
            "explain_tests::explanations_are_unique_and_complete",
            "explain_tests::messages_read_in_plain_words",
            "tests::documented_examples_run",
            "tests::every_command_is_fully_documented",
            "tests::every_command_survives_empty_and_garbage_params",
        ],
    ),
    (
        "pathcraft-ui-egui",
        "--lib",
        &[
            "context_menu_tests::every_entry_is_an_action_with_a_home",
            "findings::tests::every_oracle_finding_has_a_sentence_for_the_part",
            "labels::tests::every_coordinate_origin_has_words",
            "labels::tests::every_cut_direction_and_profile_side_has_words",
            "labels::tests::every_cutter_has_words",
            "labels::tests::every_drill_cycle_has_words",
            "labels::tests::every_entry_lead_and_retract_has_words",
            "labels::tests::every_geometry_selection_has_words",
            "labels::tests::every_material_has_words",
            "labels::tests::every_operation_kind_has_words",
            "labels::tests::every_pattern_has_words",
            "labels::tests::every_stock_shape_workholding_and_clearance_has_words",
            "labels::tests::every_tool_axis_kind_has_words",
            "labels::tests::every_unit_and_part_format_has_words",
            "labels::tests::every_work_offset_has_words",
            "messages::tests::the_shells_codes_are_explained",
            "ribbon_tests::every_ribbon_button_says_what_it_does_and_which_commands_it_runs",
        ],
    ),
    (
        "pathcraft-mcp",
        "--lib",
        &["tests::tool_names_round_trip_for_every_registry_id"],
    ),
    (
        "pathcraft-cli",
        "--bins",
        &[
            "tests::every_subcommand_maps_to_a_registry_id",
            "tests::mcp_is_a_front_end_not_a_registry_command",
        ],
    ),
    (
        "pathcraft-cli",
        "--test=user_guide",
        &[
            "every_app_label_of_the_guide_is_in_the_app",
            "every_command_line_of_the_guide_runs",
            "the_guide_has_its_pages",
        ],
    ),
];

/// The names of `want` that a test binary's `--list` output does not list as a test: a test of
/// [`CONSISTENCY_TESTS`] that was renamed or removed, which `--exact` would skip unseen.
fn unlisted<'a>(listed: &str, want: &[&'a str]) -> Vec<&'a str> {
    let tests: std::collections::BTreeSet<&str> = listed
        .lines()
        .filter_map(|l| l.strip_suffix(": test"))
        .collect();
    want.iter()
        .copied()
        .filter(|w| !tests.contains(w))
        .collect()
}

/// Runs [`CONSISTENCY_TESTS`]: per entry, lists the binary's tests and fails if one named is not
/// there, then runs the named ones. Every entry runs, so one failure does not hide another.
fn consistency(root: &Path) -> Result<(), String> {
    let mut failed = Vec::new();
    for (package, target, tests) in CONSISTENCY_TESTS {
        let base = || {
            let mut cmd = cargo();
            cmd.args(["test", "--locked", "--package", package, target, "--"]);
            cmd
        };
        let mut list = base();
        list.args(["--list", "--format", "terse"]);
        let missing = match output(root, list) {
            Ok(listed) => unlisted(&listed, tests),
            Err(e) => {
                failed.push(format!("{package} {target}: {e}"));
                continue;
            }
        };
        if !missing.is_empty() {
            failed.push(format!(
                "{package} {target} has no test {} (renamed? update CONSISTENCY_TESTS)",
                missing.join(", ")
            ));
            continue;
        }
        let mut cmd = base();
        cmd.args(*tests);
        cmd.arg("--exact");
        if let Err(e) = run(root, cmd) {
            failed.push(format!("{package} {target}: {e}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

/// The golden tests of the engine (`crates/engine/src/corpus_tests.rs`): the generated corpus
/// parts and the posted G-code and verify report of every corpus job.
const GOLDEN_TESTS: &[&str] = &[
    "corpus_tests::corpus_parts_are_generated_by_code",
    "corpus_tests::goldens_match",
];

/// The `cargo test` arguments of the `test` gate: the whole workspace with the gated features but
/// the golden tests, which the `golden` gate of the same run runs with 1 and with 8 threads.
/// `--no-fail-fast` runs every test binary even when one fails, so that one run reports every
/// failing binary (a platform's CI otherwise shows only the first).
/// The quick check's test gate: the job crate's integration tests, which read every corpus job
/// (format compatibility, D27) and so fail when a pull request's corpus job or job format change
/// breaks an older file. They build and run in about 15 s from a cold job crate, so the quick
/// check takes them rather than leaving the failure to a merge-queue batch (D111).
const QUICK_TEST_ARGS: &[&str] = &[
    "test",
    "-p",
    "pathcraft-job",
    "--tests",
    "--locked",
    "--no-fail-fast",
];

fn full_test_args() -> Vec<String> {
    let mut args: Vec<String> = [
        "test",
        "--workspace",
        "--locked",
        "--features",
        GATED_FEATURES,
        "--no-fail-fast",
        "--",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for t in GOLDEN_TESTS {
        args.push("--skip".to_owned());
        args.push((*t).to_owned());
    }
    args
}

/// The thread counts the golden gate compares with: the output must not depend on them
/// (architecture §10).
const GOLDEN_THREADS: &[&str] = &["1", "8"];

/// The thread counts of the golden gate in a `ci` run. The quick check compares with 8 threads
/// only (D111); the merge queue's full gate, and `cargo xtask golden`, with both.
fn golden_threads(quick: bool) -> &'static [&'static str] {
    if quick { &["8"] } else { GOLDEN_THREADS }
}

fn golden(root: &Path, bless: bool, threads: &[&str]) -> Result<(), String> {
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
    for t in threads {
        test(t, false)?;
    }
    println!(
        "golden: every corpus golden matches with {} thread(s)",
        threads.join(" and ")
    );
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

/// One corpus run: a part's job on its machine's own dialect (`dialect: None`), or on the same
/// machine with another controller (`expect.json` `dialects`, M5.21).
struct CorpusRun {
    name: String,
    dialect: Option<String>,
    expect_path: PathBuf,
    expect: Value,
    result: Value,
    exit_ok: bool,
}

impl CorpusRun {
    /// `corpus/<part>`, with ` on <dialect>` for another dialect than the machine's own.
    fn label(&self) -> String {
        match &self.dialect {
            None => format!("corpus/{}", self.name),
            Some(d) => format!("corpus/{} on {d}", self.name),
        }
    }

    /// The dialect for the logs: the other one, or the machine's own as the run reports it.
    fn on(&self) -> String {
        match &self.dialect {
            Some(d) => d.clone(),
            None => format!(
                "{} (own)",
                self.result["value"]["dialect"].as_str().unwrap_or("?")
            ),
        }
    }

    /// The floors this run must meet.
    fn floors(&self) -> Result<BTreeMap<String, f64>, String> {
        let at = |e: String| format!("{}: {e}", self.expect_path.display());
        match &self.dialect {
            None => corpus::floors(&self.expect).map_err(at),
            Some(d) => match corpus::dialects(&self.expect).map_err(at)?.remove(d) {
                Some(corpus::OnDialect::Floors(f)) => Ok(f),
                _ => Err(at(format!("`dialects.{d}` holds no floors"))),
            },
        }
    }
}

/// A part's job that does not apply to a dialect, and why (`expect.json` `dialects`).
struct Skipped {
    name: String,
    dialect: String,
    reason: String,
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

/// The machine library with every controller set to `dialect`, written to
/// `target/corpus/machines/<dialect>/`: a job run with it keeps its machine (travel, feeds,
/// spindle, WCS hint) and is posted and verified for that controller.
fn machines_on(root: &Path, dialect: &str) -> Result<PathBuf, String> {
    if !corpus::is_dialect_id(dialect) {
        return Err(format!("`{dialect}` is not a dialect id"));
    }
    let arc = pathcraft_post::dialects::default_arc_tolerance_mm(dialect);
    let src = root.join("machines");
    let dir = root
        .join("target")
        .join("corpus")
        .join("machines")
        .join(dialect);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&src).map_err(|e| format!("{}: {e}", src.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", src.display()))?.path();
        if path.extension().is_some_and(|e| e == "json") {
            names.push(path);
        }
    }
    names.sort();
    for path in names {
        let mut m = read_json(&path)?;
        let controller = m
            .get_mut("controller")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| format!("{}: no `controller` object", path.display()))?;
        controller.insert("dialect".to_owned(), Value::String(dialect.to_owned()));
        // As the engine's corpus tests do (`ctx_on`): a controller that cuts arcs within a
        // configured tolerance has it stated (D94, D112), its default where the machine states
        // none.
        if let Some(a) = arc
            && !controller.contains_key("arc_tolerance_mm")
        {
            controller.insert("arc_tolerance_mm".to_owned(), serde_json::json!(a));
        }
        let text = serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
        let out = dir.join(path.file_name().unwrap_or_default());
        std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    Ok(dir)
}

/// How many corpus runs go at once: each run's strategies already use every core, so two keep
/// the cores busy through the single-threaded post and oracle stages without crowding them.
const CORPUS_WORKERS: usize = 2;

/// A corpus part on one dialect it applies to: its machine's own (`dialect` `None`) or another
/// one its `expect.json` gives floors for.
struct Target {
    name: String,
    dialect: Option<String>,
    expect_path: PathBuf,
    expect: Value,
    /// The job, relative to the root.
    job: String,
    /// The setup the part runs (`expect.json` `setup`), where its job has several.
    setup: Option<String>,
}

/// A corpus part's job relative to the root, from its `expect.json` `job`: a file name in the
/// part's directory (`corpus/<name>/<job>`), or `../<part>/job.json`, the job of another part
/// (M5.41's inlay plug runs a setup of the pocket's job). Anything else is an error, so the path
/// never leaves `corpus/`.
fn corpus_job(name: &str, job: &str) -> Result<String, String> {
    let plain = |s: &str| !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':']);
    let other = job
        .strip_prefix("../")
        .and_then(|rest| rest.strip_suffix("/job.json"));
    match other {
        Some(dir) if plain(dir) => Ok(format!("corpus/{dir}/job.json")),
        None if plain(job) => Ok(format!("corpus/{name}/{job}")),
        _ => Err(format!(
            "corpus/{name}/expect.json: `job` {job:?} is neither a file of the part's directory \
             nor `../<part>/job.json`"
        )),
    }
}

/// A corpus part's setup, from its `expect.json` `setup`: absent for a job of one setup, else
/// the setup's id.
fn corpus_setup(name: &str, expect: &Value) -> Result<Option<String>, String> {
    match expect.get("setup") {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(format!(
            "corpus/{name}/expect.json: `setup` must be a setup's id, is {v}"
        )),
    }
}

/// Every corpus part on every dialect it applies to, in part, then dialect order, and the
/// dialects it is skipped on (`expect.json` `dialects`).
fn corpus_targets(root: &Path) -> Result<(Vec<Target>, Vec<Skipped>), String> {
    let mut targets = Vec::new();
    let mut skipped = Vec::new();
    for name in corpus_dirs(root)? {
        let expect_path = root.join("corpus").join(&name).join("expect.json");
        let expect = read_json(&expect_path)?;
        let job = expect["job"]
            .as_str()
            .ok_or_else(|| format!("corpus/{name}/expect.json: no `job`"))?;
        let job = corpus_job(&name, job)?;
        let setup = corpus_setup(&name, &expect)?;
        let others =
            corpus::dialects(&expect).map_err(|e| format!("corpus/{name}/expect.json: {e}"))?;
        let mut dialects = vec![None];
        for (d, on) in others {
            match on {
                corpus::OnDialect::Floors(_) => dialects.push(Some(d)),
                corpus::OnDialect::Skip(reason) => skipped.push(Skipped {
                    name: name.clone(),
                    dialect: d,
                    reason,
                }),
            }
        }
        for dialect in dialects {
            targets.push(Target {
                name: name.clone(),
                dialect,
                expect_path: expect_path.clone(),
                expect: expect.clone(),
                job: job.clone(),
                setup: setup.clone(),
            });
        }
    }
    Ok((targets, skipped))
}

/// Builds the CLI and runs `pathcraft-cli run` on every corpus job, on its machine's own dialect
/// and on every other dialect its `expect.json` gives floors for (nothing is written but the
/// machine libraries of `machines_on`). The runs come back in part, then dialect order, however
/// many run at once; the skipped dialects come back beside them.
fn run_corpus(root: &Path) -> Result<(Vec<CorpusRun>, Vec<Skipped>), String> {
    struct Planned {
        name: String,
        dialect: Option<String>,
        expect_path: PathBuf,
        expect: Value,
        job: String,
        setup: Option<String>,
        machines: PathBuf,
    }
    let bin = build_cli(root)?;
    // The font engraved text names in the corpus: generated, written under target/ and named
    // to the CLI by PATHCRAFT_FONTS_DIR, as the engine's corpus tests do.
    test_font::write_corpus_font(root).map_err(|e| format!("cannot write the corpus font: {e}"))?;
    let (targets, skipped) = corpus_targets(root)?;
    let mut planned = Vec::new();
    let mut libraries: BTreeMap<String, PathBuf> = BTreeMap::new();
    for t in targets {
        let machines = match &t.dialect {
            None => root.join("machines"),
            Some(d) => match libraries.get(d) {
                Some(lib) => lib.clone(),
                None => {
                    let lib = machines_on(root, d)?;
                    libraries.insert(d.clone(), lib.clone());
                    lib
                }
            },
        };
        let job = t.job.clone();
        planned.push(Planned {
            name: t.name,
            dialect: t.dialect,
            expect_path: t.expect_path,
            expect: t.expect,
            job,
            setup: t.setup,
            machines,
        });
    }
    /// A run's result JSON and whether the CLI exited with success.
    type Ran = (Value, bool);
    let run_one = |p: &Planned| -> Result<Ran, String> {
        let mut cmd = Command::new(&bin);
        cmd.env("PATHCRAFT_FONTS_DIR", test_font::CORPUS_FONTS_DIR)
            .arg("--machines")
            .arg(&p.machines)
            .args(["run", &p.job]);
        if let Some(s) = &p.setup {
            cmd.args(["--setup", s]);
        }
        let out = cmd
            .current_dir(root)
            .output()
            .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
        let result: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
            format!(
                "{}{}: the CLI printed no JSON ({e}): {}",
                p.job,
                p.dialect
                    .as_deref()
                    .map_or(String::new(), |d| format!(" on {d}")),
                String::from_utf8_lossy(&out.stderr)
            )
        })?;
        Ok((result, out.status.success()))
    };
    // Workers take the next run by index; each result goes to its run's slot, so the order
    // does not depend on which worker finished first.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let worker = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(p) = planned.get(i) else {
                return done;
            };
            done.push((i, run_one(p)));
        }
    };
    let mut slots: Vec<Option<Result<Ran, String>>> = (0..planned.len()).map(|_| None).collect();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..CORPUS_WORKERS).map(|_| s.spawn(worker)).collect();
        for h in handles {
            let done = h
                .join()
                .map_err(|_| "verify-corpus: a worker thread panicked".to_owned())?;
            for (i, r) in done {
                if let Some(slot) = slots.get_mut(i) {
                    *slot = Some(r);
                }
            }
        }
        Ok::<(), String>(())
    })?;
    let mut runs = Vec::new();
    for (p, slot) in planned.into_iter().zip(slots) {
        let (result, exit_ok) = slot.ok_or_else(|| format!("{}: not run", p.job))??;
        runs.push(CorpusRun {
            name: p.name,
            dialect: p.dialect,
            expect_path: p.expect_path,
            expect: p.expect,
            result,
            exit_ok,
        });
    }
    Ok((runs, skipped))
}

/// The floor sets of `corpus/<name>/expect.json` at a git revision, if the file exists there.
fn floors_at(
    root: &Path,
    rev: &str,
    name: &str,
) -> Option<BTreeMap<String, BTreeMap<String, f64>>> {
    let mut cmd = Command::new("git");
    cmd.args(["show", &format!("{rev}:corpus/{name}/expect.json")]);
    let text = output(root, cmd).ok()?;
    corpus::floor_sets(&serde_json::from_str(&text).ok()?).ok()
}

/// Floors weaker than on `main` or `HEAD`, for every corpus part and every dialect, except a
/// lowering the part's `expect.json` `lowered` records exactly (D86).
fn check_floors_not_lowered(root: &Path) -> Result<Vec<String>, String> {
    let mut errs = Vec::new();
    for name in corpus_dirs(root)? {
        let expect = read_json(&root.join("corpus").join(&name).join("expect.json"))?;
        let now =
            corpus::floor_sets(&expect).map_err(|e| format!("corpus/{name}/expect.json: {e}"))?;
        let allowed =
            corpus::lowerings(&expect).map_err(|e| format!("corpus/{name}/expect.json: {e}"))?;
        for rev in ["main", "HEAD"] {
            if let Some(before) = floors_at(root, rev, &name) {
                errs.extend(
                    corpus::check_sets_not_lowered(&now, &before, rev, &allowed)
                        .into_iter()
                        .map(|e| format!("corpus/{name}: {e}")),
                );
            }
        }
    }
    Ok(errs)
}

/// The committed verify report of a corpus part on a dialect: `tests/golden/<part>/` on its
/// machine's own dialect, `tests/golden/<part>/<dialect>/` on another one (as the engine's
/// `corpus_tests::goldens_match` writes and checks them).
fn golden_report_path(root: &Path, name: &str, dialect: Option<&str>) -> PathBuf {
    let mut dir = root.join("tests").join("golden").join(name);
    if let Some(d) = dialect {
        dir = dir.join(d);
    }
    dir.join("expected.verify.json")
}

/// The dialect of the machine a corpus job names in the library (`machines/*.json`), for the
/// logs and the report; `None` when the job's machine is not a library reference that resolves.
fn own_dialect(root: &Path, job: &str) -> Option<String> {
    let job = read_json(&root.join(job)).ok()?;
    let id = job["machine"]["ref"]["id"].as_str()?;
    let entries = std::fs::read_dir(root.join("machines")).ok()?;
    entries
        .filter_map(Result::ok)
        .filter_map(|e| read_json(&e.path()).ok())
        .find(|m| m["id"].as_str() == Some(id))
        .and_then(|m| m["controller"]["dialect"].as_str().map(str::to_owned))
}

/// What is wrong with a committed verify report against its floors (oracle.md §5, D115): a
/// report that does not pass (any `block` finding), a metric it lacks, a floor that is missing
/// or a metric worse than its floor; and the measured metrics. The report holds no engine
/// diagnostics: that none is an error is asserted by `goldens_match` on the run that the
/// report equals.
fn report_problems(
    report: &Value,
    floors: &BTreeMap<String, f64>,
) -> (corpus::Measured, Vec<String>) {
    let mut errs = Vec::new();
    if report["pass"] != Value::Bool(true) {
        errs.push("the committed oracle report does not pass".to_owned());
    }
    let blocks = report["findings"]
        .as_array()
        .map_or(0, |f| f.iter().filter(|f| f["severity"] == "block").count());
    if blocks > 0 && report["pass"] == Value::Bool(true) {
        errs.push(format!(
            "the committed oracle report passes with {blocks} block finding(s)"
        ));
    }
    let measured = match corpus::measure(&serde_json::json!({ "value": { "report": report } })) {
        Ok(m) => m,
        Err(e) => {
            errs.push(e);
            corpus::Measured::new()
        }
    };
    let missing = corpus::missing_metrics(floors, &measured);
    if !missing.is_empty() {
        errs.push(format!(
            "no floor for {}; `cargo xtask floors --raise` sets it to the measured value",
            missing.join(", ")
        ));
    }
    errs.extend(corpus::check_metrics(floors, &measured));
    (measured, errs)
}

/// `cargo xtask verify-corpus` (oracle.md §5, D115): every corpus part's metrics, on every
/// dialect it applies to, from its committed verify report (`tests/golden/<part>/[<dialect>/]
/// expected.verify.json`), checked against its floors; and no floor weaker than on `main` or
/// `HEAD`. It runs no job: the `golden` gate's `goldens_match` has run each one and proved the
/// committed report equal to that run, and the merge queue and the full `ci` always select the
/// two together (`affected::jobs`). Writes `target/corpus/report.json`.
fn verify_corpus(root: &Path) -> Result<(), String> {
    let mut errs = check_floors_not_lowered(root)?;
    let (targets, skipped) = corpus_targets(root)?;
    let mut parts = serde_json::Map::new();
    let mut own_dialects: BTreeMap<String, Option<String>> = BTreeMap::new();
    for t in &targets {
        let label = match &t.dialect {
            None => format!("corpus/{}", t.name),
            Some(d) => format!("corpus/{} on {d}", t.name),
        };
        let at = |e: String| format!("{}: {e}", t.expect_path.display());
        let floors = match &t.dialect {
            None => corpus::floors(&t.expect).map_err(at)?,
            Some(d) => match corpus::dialects(&t.expect).map_err(at)?.remove(d) {
                Some(corpus::OnDialect::Floors(f)) => f,
                _ => return Err(at(format!("`dialects.{d}` holds no floors"))),
            },
        };
        let dialect = match &t.dialect {
            Some(d) => Some(d.clone()),
            None => own_dialects
                .entry(t.name.clone())
                .or_insert_with(|| own_dialect(root, &t.job))
                .clone(),
        };
        let path = golden_report_path(root, &t.name, t.dialect.as_deref());
        let shown = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let (measured, part_errs) = match std::fs::read_to_string(&path) {
            Err(e) => (
                corpus::Measured::new(),
                vec![format!(
                    "no committed report {shown} ({e}); `cargo xtask golden --bless` writes it"
                )],
            ),
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Err(e) => (corpus::Measured::new(), vec![format!("{shown}: {e}")]),
                Ok(report) => report_problems(&report, &floors),
            },
        };
        let on = match &t.dialect {
            Some(d) => d.clone(),
            None => format!("{} (own)", dialect.as_deref().unwrap_or("?")),
        };
        println!(
            "verify-corpus: {:<18} {:<16} {}",
            t.name,
            on,
            measured
                .iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        errs.extend(part_errs.iter().map(|e| format!("{label}: {e}")));
        let entry = serde_json::json!({
            "pass": part_errs.is_empty(),
            "dialect": dialect,
            "report": shown,
            "measured": measured,
            "floors": floors,
            "errors": part_errs,
        });
        match &t.dialect {
            None => {
                parts.insert(t.name.clone(), entry);
            }
            Some(d) => {
                if let Some(part) = parts.get_mut(&t.name).and_then(Value::as_object_mut) {
                    let dialects = part
                        .entry("dialects")
                        .or_insert_with(|| Value::Object(serde_json::Map::new()));
                    if let Some(map) = dialects.as_object_mut() {
                        map.insert(d.clone(), entry);
                    }
                }
            }
        }
    }
    for s in &skipped {
        println!(
            "verify-corpus: {:<18} {:<16} skipped: {}",
            s.name, s.dialect, s.reason
        );
        if let Some(part) = parts.get_mut(&s.name).and_then(Value::as_object_mut) {
            let dialects = part
                .entry("dialects")
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let Some(map) = dialects.as_object_mut() {
                map.insert(s.dialect.clone(), serde_json::json!({ "skip": s.reason }));
            }
        }
    }
    let dir = root.join("target").join("corpus");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let report = serde_json::to_string_pretty(&serde_json::json!({ "parts": parts }))
        .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("report.json"), report)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let dialect_runs = targets.iter().filter(|t| t.dialect.is_some()).count();
    if errs.is_empty() {
        println!(
            "verify-corpus: {} parts pass on their machine's dialect, {} reports on other \
             dialects pass, {} skipped; every floor met by the committed reports \
             (target/corpus/report.json)",
            targets.len().saturating_sub(dialect_runs),
            dialect_runs,
            skipped.len(),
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
    let (runs, skipped) = run_corpus(root)?;
    // A part's runs share its expect.json: each run's raise goes into the part's copy, which is
    // written once after its last run.
    let mut raised: BTreeMap<String, (PathBuf, Value, Vec<String>)> = BTreeMap::new();
    for r in &runs {
        if !r.exit_ok || r.result["ok"] != Value::Bool(true) {
            return Err(format!(
                "floors: {}: the run failed: {}",
                r.label(),
                r.result["error"]["message"]
                    .as_str()
                    .unwrap_or("(no message)")
            ));
        }
        let measured = corpus::measure(&r.result).map_err(|e| format!("{}: {e}", r.label()))?;
        let floors = r.floors()?;
        let on = r.on();
        for (k, floor) in &floors {
            let (_, metric) = corpus::parse_floor(k)?;
            let m = measured.get(metric).copied();
            println!(
                "floors: {:<18} {on:<16} {k:<18} floor {floor:<10} measured {}",
                r.name,
                m.map_or("-".to_owned(), |m| m.to_string())
            );
        }
        for metric in corpus::missing_metrics(&floors, &measured) {
            println!(
                "floors: {:<18} {on:<16} {metric:<18} no floor   measured {}",
                r.name,
                measured
                    .get(metric)
                    .map_or("-".to_owned(), |m| m.to_string())
            );
        }
        if raise {
            let (_, expect, changed) = raised
                .entry(r.name.clone())
                .or_insert_with(|| (r.expect_path.clone(), r.expect.clone(), Vec::new()));
            let at = r
                .dialect
                .as_deref()
                .map_or(String::new(), |d| format!("{d}: "));
            changed.extend(
                corpus::raise(expect, r.dialect.as_deref(), &measured)?
                    .into_iter()
                    .map(|c| format!("{at}{c}")),
            );
        }
    }
    for s in &skipped {
        println!(
            "floors: {:<18} {:<16} skipped: {}",
            s.name, s.dialect, s.reason
        );
    }
    for (name, (path, expect, changed)) in raised {
        if changed.is_empty() {
            continue;
        }
        let mut text = serde_json::to_string_pretty(&expect).map_err(|e| e.to_string())?;
        text.push('\n');
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("floors: raised corpus/{name}: {}", changed.join(", "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The docs gate reads the pull request's package from its `pull_request` event.
    #[test]
    fn a_pull_request_event_names_its_package() {
        let event = |title: &str| {
            serde_json::json!({"action": "synchronize", "pull_request": {"number": 7, "title": title}})
                .to_string()
        };
        assert_eq!(
            event_package(&event("M2h.11: mesh faces by seed triangle")).as_deref(),
            Some("M2h.11")
        );
        assert_eq!(event_package(&event("M6.4: ik")).as_deref(), Some("M6.4"));
        // A shared change may be its milestone's first pull request.
        assert_eq!(
            event_package(&event(
                "M2h.14: the waterline's order field (shared change)"
            ))
            .as_deref(),
            Some("M2h.14")
        );
        for title in [
            "chore: roadmap",
            "D117: round bar",
            "M2h.14 without a colon",
            "M2h.14x: not an ID",
            " M2h.14: leading space",
            "m2h.14: lower case",
            "M2H.14: capital letter",
            "M2hh.14: two letters",
            "M2h.: no number",
            "[M2h.14]: brackets",
        ] {
            assert_eq!(event_package(&event(title)), None, "{title}");
        }
        assert_eq!(event_package("{}"), None);
        assert_eq!(event_package("not json"), None);
        assert_eq!(event_package(r#"{"pull_request": {"title": 3}}"#), None);
    }

    #[test]
    fn as_merged_takes_a_package_id_only() {
        let args = |v: &[&str]| -> Vec<String> { v.iter().map(|s| (*s).to_owned()).collect() };
        assert_eq!(
            own_package(&args(&["docs", "--as-merged", "M2h.11"])),
            Ok(Some("M2h.11".to_owned()))
        );
        for bad in ["M2h", "M2h.11:", "x", "M2h.11a"] {
            assert!(
                own_package(&args(&["docs", "--as-merged", bad])).is_err(),
                "{bad}"
            );
        }
        assert!(own_package(&args(&["docs", "--as-merged"])).is_err());
    }

    /// The `test` gate leaves out exactly the golden tests, which the `golden` gate runs.
    #[test]
    fn the_full_test_skips_exactly_the_golden_tests() {
        let args = full_test_args();
        assert_eq!(
            args[..7],
            [
                "test",
                "--workspace",
                "--locked",
                "--features",
                GATED_FEATURES,
                "--no-fail-fast",
                "--"
            ]
        );
        let skipped: Vec<&str> = args[7..]
            .chunks(2)
            .map(|c| {
                assert_eq!(c[0], "--skip");
                c[1].as_str()
            })
            .collect();
        assert_eq!(skipped, GOLDEN_TESTS);
    }

    /// The parallel CI jobs together run what one full `ci --no-deny` runs: every gate but
    /// `deny` is in exactly one part.
    #[test]
    fn the_parts_are_every_gate_but_deny_exactly_once() {
        let (full, _) = ci_gates(true, false, None).unwrap();
        let mut from_parts = Vec::new();
        for (part, members) in CI_PARTS {
            let (gates, skipped) = ci_gates(true, false, Some(part)).unwrap();
            assert_eq!(gates, *members, "{part}");
            assert!(skipped.iter().any(|s| s.contains(part)), "{skipped:?}");
            from_parts.extend(gates);
        }
        let mut sorted = from_parts.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), from_parts.len(), "a gate in two parts");
        let mut want = full.clone();
        want.sort_unstable();
        assert_eq!(sorted, want);
        assert_eq!(full.len() + 1, CI_GATES.len());
        assert!(!full.contains(&"deny") && CI_GATES.contains(&"deny"));
        // A part never runs deny, with or without --no-deny.
        for (part, _) in CI_PARTS {
            assert!(
                !ci_gates(false, false, Some(part))
                    .unwrap()
                    .0
                    .contains(&"deny")
            );
        }
    }

    /// D115: the full `ci` runs `golden` before `verify-corpus`, which reads the reports that
    /// `golden` proves current; every selection of the full gate that runs one runs the other.
    #[test]
    fn the_full_ci_runs_golden_before_verify_corpus() {
        let at = |g: &str| CI_GATES.iter().position(|x| *x == g).unwrap();
        assert!(at("golden") < at("verify-corpus"));
        for no_deny in [false, true] {
            let (gates, _) = ci_gates(no_deny, false, None).unwrap();
            assert!(gates.contains(&"golden") && gates.contains(&"verify-corpus"));
        }
    }

    fn report(pass: bool, coverage: f64, findings: Value, counts: Value) -> Value {
        serde_json::json!({
            "pass": pass,
            "counts": counts,
            "findings": findings,
            "metrics": { "coverage_pct": coverage, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0 },
        })
    }

    fn floors_of(v: Value) -> BTreeMap<String, f64> {
        corpus::floors(&serde_json::json!({ "floors": v })).unwrap()
    }

    #[test]
    fn a_committed_report_is_checked_against_its_floors() {
        let floors = floors_of(serde_json::json!({
            "min_coverage_pct": 99.0, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0,
            "max_warnings": 0,
        }));
        let none = serde_json::json!([]);
        let (m, errs) = report_problems(&report(true, 100.0, none.clone(), json!({})), &floors);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(m["coverage_pct"], 100.0);
        // Worse than its floor.
        let (_, errs) = report_problems(&report(true, 98.0, none.clone(), json!({})), &floors);
        assert!(errs.iter().any(|e| e.contains("coverage_pct")), "{errs:?}");
        // A report that does not pass.
        let block = json!([{ "code": "gouge", "severity": "block" }]);
        let (_, errs) = report_problems(
            &report(false, 100.0, block.clone(), json!({"gouge": 1})),
            &floors,
        );
        assert!(errs.iter().any(|e| e.contains("does not pass")), "{errs:?}");
        // A block finding in a report that claims to pass.
        let (_, errs) = report_problems(&report(true, 100.0, block, json!({"gouge": 1})), &floors);
        assert!(errs.iter().any(|e| e.contains("block finding")), "{errs:?}");
        // A warning over `max_warnings`.
        let warn = json!([{ "code": "slow", "severity": "warn" }]);
        let (_, errs) = report_problems(&report(true, 100.0, warn, json!({"slow": 2})), &floors);
        assert!(errs.iter().any(|e| e.contains("warnings")), "{errs:?}");
        // A metric with no floor.
        let partial = floors_of(serde_json::json!({ "min_coverage_pct": 99.0 }));
        let (_, errs) = report_problems(&report(true, 100.0, none, json!({})), &partial);
        assert!(errs.iter().any(|e| e.contains("no floor for")), "{errs:?}");
        // Not a report.
        let (_, errs) = report_problems(&json!({ "pass": true }), &floors);
        assert!(!errs.is_empty());
    }

    /// A scratch git repository for the roadmap derivation, without the user's git config.
    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Repo {
            let dir = std::env::temp_dir().join(format!("pathcraft-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let repo = Repo(dir);
            repo.git(&["init", "-q", "-b", "main"]);
            repo.git(&["commit", "-q", "--allow-empty", "-m", "chore: start"]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            let mut cmd = Command::new("git");
            // A global config file that does not exist reads as empty, on every platform.
            cmd.env("GIT_CONFIG_GLOBAL", self.0.join("no-global.gitconfig"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(args);
            output(&self.0, cmd).unwrap()
        }

        /// A pull request `#n` for `id`, merged into `main` with a merge commit.
        fn merge_pr(&self, n: u32, id: &str) {
            let branch = format!("{id}-x");
            self.git(&["checkout", "-q", "-b", &branch, "main"]);
            self.git(&["commit", "-q", "--allow-empty", "-m", &format!("{id}: x")]);
            self.git(&["checkout", "-q", "main"]);
            let msg = format!("Merge pull request #{n} from o/{branch}\n\n{id}: x");
            self.git(&["merge", "-q", "--no-ff", "-m", &msg, &branch]);
        }

        /// The docs gate's milestone errors for ROADMAP.md claiming M1 `packages done`.
        fn m1_done_errors(&self) -> Vec<String> {
            let detail = "# PathCraft roadmap\n\n> **Last reviewed:** 2026-12-22 (test)\n\n\
                ## M1 — Core (≈ 4 h)\n\nBlocked by: —\n\n| ID | Work package | h | Done |\n\
                |---|---|---|---|\n| M1.1 | a | 2 | |\n| M1.2 | b | 2 | |\n";
            let summary = "# PathCraft roadmap\n\n> **Last reviewed:** 2026-12-22 (test)\n\n\
                | Number | Value |\n|---|---|\n| Owner questions open | **0** |\n\n\
                | Milestone | Scope | State | Blocked by |\n|---|---|---|---|\n\
                | M1 | core | packages done | — |\n";
            let docs = vec![
                ("ROADMAP.md".to_owned(), summary.to_owned()),
                ("docs/roadmap.md".to_owned(), detail.to_owned()),
            ];
            docs::check(&docs::Inputs {
                status_docs: &docs,
                marked_docs: &docs,
                summary,
                detail,
                answered: &BTreeSet::new(),
                merged: &merged_packages(&self.0, detail).unwrap(),
                own: None,
            })
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A feature branch that merged `main` with a merge commit holds main's pull request merges
    /// off its first parents; the roadmap counts them as `main` does, and no more than the
    /// branch holds.
    #[test]
    fn a_branch_that_merged_main_counts_main_s_merges() {
        let repo = Repo::new("roadmap-merged-main");
        repo.git(&["checkout", "-q", "-b", "feature", "main"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "M2.1: own work"]);
        repo.git(&["checkout", "-q", "main"]);
        repo.merge_pr(1, "M1.1");
        repo.merge_pr(2, "M1.2");
        // On main both are merged and M1 `packages done` passes.
        assert_eq!(repo.m1_done_errors(), Vec::<String>::new());
        // The feature branch merges main: its first parents alone miss #1 and #2.
        repo.git(&["checkout", "-q", "feature"]);
        repo.git(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge main into feature",
            "main",
        ]);
        let first_parent = repo.git(&["log", "--first-parent", "--format=%s"]);
        assert!(!first_parent.contains("#1"), "{first_parent}");
        // Without an origin/main only HEAD's first parents count: the old false failure.
        let errs = repo.m1_done_errors();
        assert!(
            errs.iter()
                .any(|e| e.contains("M1 is `packages done` but M1.1, M1.2 not done")),
            "{errs:?}"
        );
        // With origin/main at main, the branch passes as on GitHub's trial merge.
        let main = repo.git(&["rev-parse", "main"]);
        repo.git(&["update-ref", "refs/remotes/origin/main", main.trim()]);
        assert_eq!(repo.m1_done_errors(), Vec::<String>::new());
        let merged = merged_packages(&repo.0, "").unwrap();
        assert_eq!(merged.get("M1.1"), Some(&vec![1]));
        assert_eq!(merged.get("M1.2"), Some(&vec![2]));
    }

    /// A branch whose ROADMAP.md claims more than it holds still fails, though origin/main holds
    /// the missing merge: only main's history up to the branch's merge base counts.
    #[test]
    fn a_stale_roadmap_on_a_branch_still_fails() {
        let repo = Repo::new("roadmap-stale");
        repo.merge_pr(1, "M1.1");
        repo.git(&["checkout", "-q", "-b", "feature", "main"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "M2.1: own work"]);
        repo.git(&["checkout", "-q", "main"]);
        repo.merge_pr(2, "M1.2");
        let main = repo.git(&["rev-parse", "main"]);
        repo.git(&["update-ref", "refs/remotes/origin/main", main.trim()]);
        repo.git(&["checkout", "-q", "feature"]);
        let errs = repo.m1_done_errors();
        assert!(
            errs.iter()
                .any(|e| e.contains("M1 is `packages done` but M1.2 not done")),
            "{errs:?}"
        );
        // Merged main, the claim holds.
        repo.git(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge main into feature",
            "main",
        ]);
        assert_eq!(repo.m1_done_errors(), Vec::<String>::new());
    }

    #[test]
    fn a_corpus_part_runs_its_own_job_or_the_one_it_names() {
        assert_eq!(
            corpus_job("01-block", "job.json"),
            Ok("corpus/01-block/job.json".to_owned())
        );
        assert_eq!(
            corpus_job("48-inlay-plug", "../47-inlay-pocket/job.json"),
            Ok("corpus/47-inlay-pocket/job.json".to_owned())
        );
        // Nothing outside `corpus/`, and nothing but another part's `job.json`.
        for bad in [
            "../../../etc/x",
            "../../job.json",
            "../47-inlay-pocket/../../x/job.json",
            "../47-inlay-pocket/expect.json",
            "../../47-inlay-pocket/job.json",
            ".././job.json",
            "/etc/job.json",
            "sub/job.json",
            "..",
            "",
            "..\\x\\job.json",
        ] {
            assert!(corpus_job("48-inlay-plug", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_corpus_setup_is_a_string_or_absent() {
        let s = |v: Value| corpus_setup("48-inlay-plug", &v);
        assert_eq!(s(serde_json::json!({})), Ok(None));
        assert_eq!(
            s(serde_json::json!({ "setup": "plug-board" })),
            Ok(Some("plug-board".to_owned()))
        );
        assert!(s(serde_json::json!({ "setup": 1 })).is_err());
        assert!(s(serde_json::json!({ "setup": null })).is_err());
    }

    /// verify-corpus on a small tree: a part on its own dialect and on another one passes from
    /// its committed reports alone (no CLI, no job), and fails once a report is missing.
    #[test]
    fn verify_corpus_reads_the_committed_reports() {
        let root =
            std::env::temp_dir().join(format!("pathcraft-verify-corpus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let floors = json!({
            "min_coverage_pct": 100.0, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0,
            "max_warnings": 0,
        });
        let part = root.join("corpus/01-a");
        std::fs::create_dir_all(&part).unwrap();
        // The job is never read for a run: verify-corpus runs none.
        std::fs::write(
            part.join("expect.json"),
            json!({
                "job": "job.json",
                "floors": floors,
                "dialects": {
                    "fluidnc": { "floors": floors },
                    "linuxcnc": { "skip": "not this one" },
                },
            })
            .to_string(),
        )
        .unwrap();
        let golden = root.join("tests/golden/01-a");
        std::fs::create_dir_all(golden.join("fluidnc")).unwrap();
        let good = report(true, 100.0, json!([]), json!({})).to_string();
        std::fs::write(golden.join("expected.verify.json"), &good).unwrap();
        std::fs::write(golden.join("fluidnc/expected.verify.json"), &good).unwrap();
        verify_corpus(&root).unwrap();
        let written = read_json(&root.join("target/corpus/report.json")).unwrap();
        assert_eq!(written["parts"]["01-a"]["pass"], json!(true));
        assert_eq!(
            written["parts"]["01-a"]["dialects"]["fluidnc"]["pass"],
            json!(true)
        );
        assert_eq!(
            written["parts"]["01-a"]["dialects"]["linuxcnc"]["skip"],
            json!("not this one")
        );
        // A worse metric on the other dialect.
        std::fs::write(
            golden.join("fluidnc/expected.verify.json"),
            report(true, 99.5, json!([]), json!({})).to_string(),
        )
        .unwrap();
        let err = verify_corpus(&root).unwrap_err();
        assert!(err.contains("corpus/01-a on fluidnc"), "{err}");
        // A missing report.
        std::fs::remove_file(golden.join("fluidnc/expected.verify.json")).unwrap();
        let err = verify_corpus(&root).unwrap_err();
        assert!(err.contains("no committed report"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// D111: the quick check compares the goldens with 8 threads only; the full gate keeps both
    /// thread counts. Both run verify-corpus after golden: it reads only the committed reports
    /// (D115) and takes seconds, and a part without a report failed a queue batch (#47) that the
    /// quick check had passed.
    #[test]
    fn the_quick_check_runs_golden_with_8_threads_and_verify_corpus() {
        let (quick, skipped) = ci_gates(true, true, None).unwrap();
        let at = |gate: &str| quick.iter().position(|g| *g == gate).unwrap();
        assert!(at("golden") < at("floors --check") && at("golden") < at("verify-corpus"));
        assert!(!skipped.iter().any(|s| s.contains("verify")));
        assert!(
            skipped
                .iter()
                .any(|s| s == "golden with 1 thread (--quick)")
        );
        assert_eq!(golden_threads(true), ["8"]);
        let (full, skipped) = ci_gates(true, false, None).unwrap();
        assert!(full.contains(&"verify-corpus") && full.contains(&"golden"));
        assert!(
            !skipped
                .iter()
                .any(|s| s.contains("golden") || s.contains("verify"))
        );
        assert_eq!(golden_threads(false), ["1", "8"]);
        // The queue's parts are full runs: its golden and corpus jobs keep everything.
        for part in ["golden", "corpus"] {
            let (gates, _) = ci_gates(true, false, Some(part)).unwrap();
            assert_eq!(gates, CI_PARTS.iter().find(|(p, _)| *p == part).unwrap().1);
        }
    }

    #[test]
    fn the_flags_of_ci_select_the_gates_and_name_what_they_leave_out() {
        let (all, skipped) = ci_gates(false, false, None).unwrap();
        assert_eq!(all, CI_GATES);
        assert!(skipped.is_empty());
        let (quick, skipped) = ci_gates(true, true, None).unwrap();
        assert!(quick.contains(&"test") && !quick.contains(&"deny"));
        assert_eq!(quick.len() + 1, CI_GATES.len());
        assert_eq!(
            skipped,
            [
                "test beyond pathcraft-job's integration tests (--quick)",
                "golden with 1 thread (--quick)",
                "deny (--no-deny)"
            ]
        );
        // The quick check's tests are the job crate's integration tests, which read the corpus
        // (#100 failed a queue batch on one of them).
        assert_eq!(
            QUICK_TEST_ARGS[..4],
            ["test", "-p", "pathcraft-job", "--tests"]
        );
        // The quick check of a part; a part of the split test gate has nothing left.
        let (checks, _) = ci_gates(true, true, Some("checks")).unwrap();
        assert_eq!(checks.first(), Some(&"fmt"));
        assert_eq!(ci_gates(true, true, Some("test")).unwrap().0, ["test"]);
        assert!(ci_gates(true, true, Some("test-a")).is_err());
        assert!(ci_gates(true, false, Some("tests")).is_err());
        assert!(ci_gates(true, false, Some("")).is_err());
    }

    #[test]
    fn a_flag_value_is_read_or_missing() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        assert_eq!(
            flag_value(&args(&["ci", "--no-deny", "--part", "test"]), "--part"),
            Ok(Some("test"))
        );
        assert_eq!(flag_value(&args(&["ci", "--no-deny"]), "--part"), Ok(None));
        assert!(flag_value(&args(&["ci", "--part"]), "--part").is_err());
        assert!(flag_value(&args(&["ci", "--part", "--quick"]), "--part").is_err());
    }

    #[test]
    fn a_consistency_test_that_is_not_listed_is_named() {
        let listed = "explain_tests::every_code_has_an_explanation: test\n\
                      explain_tests: module\n\
                      tests::documented_examples_run: test\n\
                      tests::documented_examples_run_twice: test\n";
        assert!(
            unlisted(
                listed,
                &[
                    "explain_tests::every_code_has_an_explanation",
                    "tests::documented_examples_run"
                ]
            )
            .is_empty()
        );
        // Renamed, a prefix of another test, a module: each is missing.
        assert_eq!(
            unlisted(
                listed,
                &[
                    "explain_tests::every_code_has_an_explanatio",
                    "tests::documented_examples",
                    "explain_tests",
                ]
            ),
            [
                "explain_tests::every_code_has_an_explanatio",
                "tests::documented_examples",
                "explain_tests",
            ]
        );
        // The gate names each test once, and every package of it is a workspace member.
        for (package, _, tests) in CONSISTENCY_TESTS {
            let mut sorted = tests.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), tests.len(), "{package}");
            assert!(!tests.is_empty(), "{package}");
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// The `--test` names of a `cargo test` command, and its other target flags.
    fn targets(args: &[String]) -> (Vec<&str>, Vec<&str>) {
        let own = args.iter().position(|a| a == "--").unwrap();
        let mut tests = Vec::new();
        let mut flags = Vec::new();
        let mut it = args[6..own].iter();
        while let Some(a) = it.next() {
            if a == "--test" {
                tests.push(it.next().unwrap().as_str());
            } else {
                flags.push(a.as_str());
            }
        }
        (tests, flags)
    }

    fn named_tests() -> Vec<&'static str> {
        TEST_PARTS
            .iter()
            .flat_map(|(_, m)| m.iter().copied())
            .collect()
    }

    /// Every integration test of a workspace, named in a part or not, is run by exactly one of
    /// the three parts; unit tests, binaries, tested examples and doctests by `test-c` alone.
    #[test]
    fn the_test_parts_run_every_test_binary_exactly_once() {
        let mut all = named_tests();
        // Tests nobody names, one of them new and one sharing its name across two packages.
        all.extend(["laser", "user_guide", "a_new_slow_oracle_test"]);
        let tests = names(&all);
        let examples = names(&["tested_example"]);
        let full = full_test_args();
        let mut seen: Vec<&str> = Vec::new();
        let mut rest_flags = Vec::new();
        let mut commands = Vec::new();
        for (part, members) in TEST_PARTS {
            let cmds = test_commands(Some(part), &tests, &examples).unwrap();
            if *part == TEST_REST {
                // Two test runs, then the examples built as the whole gate builds them.
                assert_eq!(cmds.len(), 3);
                assert_eq!(
                    cmds[2],
                    [
                        "build",
                        "--workspace",
                        "--locked",
                        "--features",
                        GATED_FEATURES,
                        "--examples"
                    ]
                );
            } else {
                // The named tests, then the shares of libraries' unit tests.
                let shares: Vec<_> = TEST_LIB_SHARES
                    .iter()
                    .filter(|(p, _, _)| p == part)
                    .collect();
                assert_eq!(cmds.len(), 1 + shares.len(), "{part}");
                for (c, (_, pkg, filters)) in cmds[1..].iter().zip(shares) {
                    assert_eq!(*c, lib_share_args(pkg, filters), "{part}");
                }
                let (t, f) = targets(&cmds[0]);
                assert_eq!(t, *members, "{part}");
                assert!(f.is_empty(), "{part}: {f:?}");
            }
            commands.push((*part, cmds));
        }
        let skips = lib_share_skips(None);
        for (part, cmds) in &commands {
            for c in cmds
                .iter()
                .filter(|c| c[0] == "test" && c.contains(&"--workspace".to_owned()))
            {
                // The same run as the whole gate, but for the targets, and in the rest part
                // without the unit tests the shares run.
                let own = c.iter().position(|a| a == "--").unwrap();
                assert_eq!(c[..6], full[..6], "{part}");
                let end = own + full.len() - 6;
                assert_eq!(c[own..end], full[6..], "{part}");
                let with_libs = c.contains(&"--lib".to_owned());
                let tail: &[String] = if with_libs { &skips } else { &[] };
                assert_eq!(c[end..], *tail, "{part}");
                let (t, f) = targets(c);
                seen.extend(t);
                if *part == TEST_REST {
                    rest_flags.push(f);
                }
            }
        }
        let mut sorted = seen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            seen.len(),
            "a test binary in two parts: {seen:?}"
        );
        let mut want = all.clone();
        want.sort_unstable();
        assert_eq!(sorted, want);
        // What is not an integration test runs in the rest part, once each.
        assert_eq!(
            rest_flags,
            [
                vec!["--lib", "--bins", "--example", "tested_example"],
                vec!["--doc"]
            ]
        );
        // A test nobody names lands in the rest part.
        let (rest_tests, _) = targets(&commands[2].1[0]);
        assert_eq!(
            rest_tests,
            ["a_new_slow_oracle_test", "laser", "user_guide"]
        );
    }

    /// Whether libtest runs the test `name` of the library `package` for the `cargo test`
    /// command `c`: the command selects the library (with `--workspace` or `-p`, and `--lib`),
    /// then the name must contain one of the filters, if there are any, and none of the skips.
    fn runs_unit_test(c: &[String], package: &str, name: &str) -> bool {
        let Some(own) = c.iter().position(|a| a == "--") else {
            return false;
        };
        let cargo = &c[..own];
        let has = |a: &str| cargo.iter().any(|x| x == a);
        let picked =
            has("--workspace") || cargo.windows(2).any(|w| w[0] == "-p" && w[1] == package);
        if c[0] != "test" || !picked || !has("--lib") {
            return false;
        }
        let mut filters = Vec::new();
        let mut skips = Vec::new();
        let mut it = c[own + 1..].iter();
        while let Some(a) = it.next() {
            if a == "--skip" {
                skips.push(it.next().unwrap().as_str());
            } else {
                assert!(!a.starts_with('-'), "an unknown test argument {a}");
                filters.push(a.as_str());
            }
        }
        (filters.is_empty() || filters.iter().any(|f| name.contains(f)))
            && !skips.iter().any(|s| name.contains(s))
    }

    /// Every unit test of a library with shares runs in exactly one part: a test of a filtered
    /// module in its share's part, any other test, of a new module too, in the rest part, and
    /// the golden tests in none (the golden gate runs them).
    #[test]
    fn every_unit_test_of_a_shared_library_runs_in_exactly_one_part() {
        let tests = names(&named_tests());
        let commands: Vec<(&str, Vec<Vec<String>>)> = TEST_PARTS
            .iter()
            .map(|(part, _)| (*part, test_commands(Some(part), &tests, &[]).unwrap()))
            .collect();
        let parts_running = |package: &str, name: &str| -> Vec<&str> {
            commands
                .iter()
                .filter(|(_, cmds)| cmds.iter().any(|c| runs_unit_test(c, package, name)))
                .map(|(p, _)| *p)
                .collect()
        };
        for (part, package, filters) in TEST_LIB_SHARES {
            assert!(
                !filters.is_empty(),
                "{part}: {package} has a share without filters"
            );
            for f in *filters {
                let name = if f.ends_with("::") {
                    format!("{f}a_test_of_it")
                } else {
                    (*f).to_owned()
                };
                assert_eq!(parts_running(package, &name), [*part], "{name}");
            }
            for name in [
                "a_new_module_tests::its_first_test",
                "tests::a_test_at_the_root",
            ] {
                assert_eq!(parts_running(package, name), [TEST_REST], "{name}");
            }
            for golden in GOLDEN_TESTS {
                assert!(parts_running(package, golden).is_empty(), "{golden}");
            }
        }
    }

    /// The filters of [`TEST_LIB_SHARES`] mean only what they name, though libtest matches them
    /// by substring: a module filter is a top-level module of its library whose name no other
    /// module of the workspace ends with, a test filter is a test of a top-level module's file
    /// whose name no other function of the workspace starts with, and no filter contains another.
    #[test]
    fn the_share_filters_match_only_what_they_name() {
        let root = workspace_root().unwrap();
        let ws = workspace_packages(&root).unwrap();
        // Every `mod <name>` and `fn <name>` of the workspace's Rust sources, with its file.
        let mut mods: Vec<(String, std::path::PathBuf)> = Vec::new();
        let mut fns: Vec<(String, std::path::PathBuf)> = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if path.is_dir() {
                    if name != "target" && !name.starts_with('.') {
                        stack.push(path);
                    }
                } else if name.ends_with(".rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let words: Vec<&str> = text
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .filter(|w| !w.is_empty())
                        .collect();
                    for w in words.windows(2) {
                        match w[0] {
                            "mod" => mods.push((w[1].to_owned(), path.clone())),
                            "fn" => fns.push((w[1].to_owned(), path.clone())),
                            _ => {}
                        }
                    }
                }
            }
        }
        let srcs: Vec<(String, std::path::PathBuf)> = ws
            .iter()
            .filter(|p| p.has_lib)
            .map(|p| (p.name.clone(), root.join(&p.dir).join("src")))
            .collect();
        let problems = share_filter_problems(TEST_LIB_SHARES, &mods, &fns, &srcs);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    type Names = [(String, std::path::PathBuf)];

    /// What is wrong with the filters of `shares`, given the workspace's `mod` and `fn` names
    /// with their files and each library's `src` directory. A filter must mean nothing outside
    /// what it names in the whole workspace, not only in its own library: [`TEST_REST`] runs
    /// it as a `--skip` over every crate's tests.
    fn share_filter_problems(
        shares: &[(&str, &str, &[&str])],
        mods: &Names,
        fns: &Names,
        srcs: &Names,
    ) -> Vec<String> {
        let ident =
            |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let all: Vec<&str> = shares
            .iter()
            .flat_map(|(_, _, f)| f.iter().copied())
            .collect();
        let mut problems = Vec::new();
        let mut bad = |p: String| problems.push(p);
        for (part, package, filters) in shares {
            let Some((_, src)) = srcs.iter().find(|(n, _)| n == package) else {
                bad(format!("{part}: {package} is no library of the workspace"));
                continue;
            };
            let lib_rs = src.join("lib.rs");
            for f in *filters {
                let others: Vec<&&str> = all.iter().filter(|o| *o != f && o.contains(f)).collect();
                if !others.is_empty() {
                    bad(format!("{f} is in {others:?}"));
                }
                if all.iter().filter(|o| *o == f).count() != 1 {
                    bad(format!("{f} is in two shares"));
                }
                let Some((m, test)) = f.split_once("::").filter(|(m, _)| ident(m)) else {
                    bad(format!("{f} is no <module>:: or <module>::<fn>"));
                    continue;
                };
                if !mods.iter().any(|(n, p)| n == m && *p == lib_rs) {
                    bad(format!("{f}: {m} is no top-level module of {package}"));
                }
                if test.is_empty() {
                    let ending: Vec<_> = mods
                        .iter()
                        .filter(|(n, p)| n.ends_with(m) && !(n == m && *p == lib_rs))
                        .collect();
                    if !ending.is_empty() {
                        bad(format!(
                            "{f}: other modules end with {m}, whose tests {TEST_REST}'s --skip \
                             {f} would drop from every part; leave {f} out of {part}'s share or \
                             name its long tests one by one: {ending:?}"
                        ));
                    }
                } else if !ident(test) {
                    bad(format!("{f} names more than one test"));
                } else {
                    let starting: Vec<_> =
                        fns.iter().filter(|(n, _)| n.starts_with(test)).collect();
                    let file = src.join(format!("{m}.rs"));
                    if starting.len() != 1 || starting[0].0 != test || starting[0].1 != file {
                        bad(format!(
                            "{f}: the functions whose names start with {test} are not just \
                             the one in {}: {starting:?}",
                            file.display()
                        ));
                    }
                }
            }
        }
        problems
    }

    /// A module of another crate with a filter's name is a problem: test-c's `--skip` runs over
    /// every crate's tests, so that crate's tests would run in no part (#142 added a ui-egui
    /// `inlay_tests` while the engine's `inlay_tests::` was a filter). The same goes for a
    /// function of another crate that starts like a test filter.
    #[test]
    fn a_filter_named_like_another_crates_module_or_function_is_refused() {
        let path = |p: &str| std::path::PathBuf::from(p);
        let names = |v: &[(&str, &str)]| -> Vec<(String, std::path::PathBuf)> {
            v.iter().map(|(n, p)| ((*n).to_owned(), path(p))).collect()
        };
        let srcs = names(&[("engine", "e/src"), ("ui", "u/src")]);
        let mods = names(&[
            ("inlay_tests", "e/src/lib.rs"),
            ("thread_tests", "e/src/lib.rs"),
            ("thread_tests", "u/src/lib.rs"),
        ]);
        let fns = names(&[
            ("a_long_test", "e/src/thread_tests.rs"),
            ("a_short_test", "e/src/thread_tests.rs"),
        ]);
        let ok: &[(&str, &str, &[&str])] = &[(
            "test-a",
            "engine",
            &["inlay_tests::", "thread_tests::a_long_test"],
        )];
        assert!(share_filter_problems(ok, &mods, &fns, &srcs).is_empty());
        // The other crate gains a module of the filter's name, or one that ends with it.
        for other in ["inlay_tests", "laser_inlay_tests"] {
            let mut more = mods.clone();
            more.push((other.to_owned(), path("u/src/lib.rs")));
            let p = share_filter_problems(ok, &more, &fns, &srcs);
            assert_eq!(p.len(), 1, "{p:?}");
            assert!(
                p[0].contains("would drop") && p[0].contains("u/src/lib.rs"),
                "{p:?}"
            );
        }
        // ... or a function that starts like a test filter.
        let mut more = fns.clone();
        more.push(("a_long_test_too".to_owned(), path("u/src/thread_tests.rs")));
        assert_eq!(share_filter_problems(ok, &mods, &more, &srcs).len(), 1);
        // A module filter for a name other crates share is refused outright.
        let shared: &[(&str, &str, &[&str])] = &[("test-a", "engine", &["thread_tests::"])];
        assert_eq!(share_filter_problems(shared, &mods, &fns, &srcs).len(), 1);
    }

    fn pkg(name: &str, deps: &[&str], lib: bool, bins: bool, tests: &[&str]) -> affected::Package {
        affected::Package {
            name: name.to_owned(),
            dir: format!("crates/{name}"),
            deps: deps.iter().map(|s| (*s).to_owned()).collect(),
            has_lib: lib,
            has_bins: bins,
            tests: tests.iter().map(|s| (*s).to_owned()).collect(),
            tested_examples: Vec::new(),
            examples: Vec::new(),
        }
    }

    /// A workspace with the parts' named tests in an oracle-like package.
    fn small_ws() -> Vec<affected::Package> {
        let named: Vec<&str> = TEST_PARTS
            .iter()
            .flat_map(|(_, m)| m.iter().copied())
            .collect();
        let mut examples_pkg = pkg("ui", &["engine"], true, false, &[]);
        examples_pkg.examples = vec!["bench".to_owned()];
        vec![
            pkg("geom", &[], true, false, &["geom_props"]),
            pkg("pathcraft-nest", &["geom"], true, false, &[]),
            pkg("oracle", &["geom"], true, false, &named),
            pkg("engine", &["oracle", "pathcraft-nest"], true, false, &[]),
            pkg("cli", &["engine"], false, true, &["user_guide"]),
            examples_pkg,
        ]
    }

    fn picked(sel: &[&str]) -> BTreeSet<String> {
        sel.iter().map(|s| (*s).to_owned()).collect()
    }

    /// D111.7: a part limited to the selected packages runs their targets with `-p`, the same
    /// test arguments, and nothing when none of its tests is selected.
    #[test]
    fn a_selected_test_part_runs_only_the_selected_packages() {
        let ws = small_ws();
        let full = full_test_args();
        let own = |c: &[String]| c[c.iter().position(|a| a == "--").unwrap()..].to_vec();
        // The oracle's long tests: test-a and test-b run them for the oracle alone.
        let sel = picked(&["oracle", "engine", "cli", "ui"]);
        for part in ["test-a", "test-b"] {
            let cmds = restricted_test_commands(part, &ws, &sel).unwrap();
            assert_eq!(cmds.len(), 1, "{part}");
            let c = &cmds[0];
            assert_eq!(c[..4], ["test", "--locked", "-p", "oracle"], "{part}");
            assert!(!c.contains(&"--workspace".to_owned()));
            assert_eq!(own(c), full[6..], "{part}");
            // The oracle does not depend on the gated crate: no feature named.
            assert!(!c.contains(&GATED_FEATURES.to_owned()), "{part}");
        }
        // A selection without the oracle: the named parts have nothing to run.
        let ui_only = picked(&["ui", "cli"]);
        for part in ["test-a", "test-b"] {
            assert!(
                restricted_test_commands(part, &ws, &ui_only)
                    .unwrap()
                    .is_empty()
            );
        }
        // The rest part: libraries, binaries, the rest tests, doctests of the libraries, and the
        // examples built.
        // Neither depends on the gated crate directly, so no command names its feature: cargo
        // refuses `pathcraft-nest/nest` for packages that only reach it (the first restricted
        // batch, 48580101659, failed on exactly that).
        let cmds = restricted_test_commands(TEST_REST, &ws, &ui_only).unwrap();
        assert_eq!(cmds.len(), 3, "{cmds:?}");
        let joined: Vec<String> = cmds.iter().map(|c| c.join(" ")).collect();
        assert!(
            joined[0].starts_with("test --locked -p cli -p ui --lib --bins --test user_guide --")
        );
        assert_eq!(own(&cmds[0]), full[6..]);
        assert!(joined[1].starts_with("test --locked -p ui --doc --"));
        assert_eq!(joined[2], "build --locked -p ui --examples");
        // With the engine, which depends on the gated crate, the commands that name the engine
        // carry the feature; the examples build, which names only `ui`, does not.
        let cmds = restricted_test_commands(TEST_REST, &ws, &picked(&["engine", "ui"])).unwrap();
        let joined: Vec<String> = cmds.iter().map(|c| c.join(" ")).collect();
        let feature = format!("--features {GATED_FEATURES}");
        assert!(joined[0].starts_with(&format!("test --locked -p engine -p ui {feature} --lib")));
        assert!(joined[1].starts_with(&format!("test --locked -p engine -p ui {feature} --doc")));
        assert_eq!(joined[2], "build --locked -p ui --examples");
        // The gated crate itself selected: its commands carry the feature.
        let cmds = restricted_test_commands(TEST_REST, &ws, &picked(&["pathcraft-nest"])).unwrap();
        assert!(
            cmds.iter().all(|c| c.join(" ").contains(&feature)),
            "{cmds:?}"
        );
        // Nothing selected: nothing to run.
        assert!(
            restricted_test_commands(TEST_REST, &ws, &picked(&[]))
                .unwrap()
                .is_empty()
        );
        // A library-only selection outside the gated crate's dependents: no feature, no --bins.
        let cmds = restricted_test_commands(TEST_REST, &ws, &picked(&["geom"])).unwrap();
        assert_eq!(
            cmds[0].join(" "),
            format!(
                "test --locked -p geom --lib --test geom_props -- {}",
                full[7..].join(" ")
            )
        );
        // Unknown names and parts are errors.
        assert!(restricted_test_commands(TEST_REST, &ws, &picked(&["nope"])).is_err());
        assert!(restricted_test_commands("test-d", &ws, &sel).is_err());
    }

    /// D111.7 with shares: a part limited to a selection with the shared library runs its share
    /// with `-p` and the filters, and the rest part skips them; without the library neither.
    #[test]
    fn a_selected_test_part_runs_its_share_of_a_selected_library() {
        let mut ws = small_ws();
        let shared: BTreeSet<&str> = TEST_LIB_SHARES.iter().map(|(_, p, _)| *p).collect();
        for p in &shared {
            ws.push(pkg(p, &["pathcraft-nest"], true, false, &[]));
        }
        let with_libs = picked(&shared.iter().copied().collect::<Vec<_>>());
        for (part, package, filters) in TEST_LIB_SHARES {
            let cmds = restricted_test_commands(part, &ws, &with_libs).unwrap();
            assert!(
                cmds.iter().any(|c| {
                    c.windows(2).any(|w| w[0] == "-p" && w[1] == *package)
                        && c.contains(&"--lib".to_owned())
                        && c.ends_with(&names(filters))
                }),
                "{part}: {cmds:?}"
            );
            for f in *filters {
                let name = format!("{f}_or_a_test_of_it");
                let rest = restricted_test_commands(TEST_REST, &ws, &with_libs).unwrap();
                assert!(!rest.iter().any(|c| runs_unit_test(c, package, &name)));
                assert!(cmds.iter().any(|c| runs_unit_test(c, package, &name)));
            }
        }
        // A selection without the shared libraries: no share runs, the rest skips nothing.
        let other = picked(&["geom"]);
        for (part, _, _) in TEST_LIB_SHARES {
            assert!(
                restricted_test_commands(part, &ws, &other)
                    .unwrap()
                    .is_empty()
            );
        }
        let rest = restricted_test_commands(TEST_REST, &ws, &other).unwrap();
        assert!(rest.iter().all(|c| {
            !TEST_LIB_SHARES
                .iter()
                .flat_map(|(_, _, f)| f.iter())
                .any(|f| c.contains(&(*f).to_owned()))
        }));
    }

    /// Every package-restricted command cargo is given over the real tree accepts its packages
    /// and features: the first restricted batch (48580101659, #510) selected pathcraft,
    /// pathcraft-strategy and pathcraft-ui-egui for the examples build, and cargo refused
    /// `--features pathcraft-nest/nest` for them. `cargo tree` resolves the same `-p` and
    /// `--features` arguments without building.
    #[test]
    fn every_restricted_command_names_features_cargo_takes() {
        let root = workspace_root().unwrap();
        let ws = workspace_packages(&root).unwrap();
        let mut selections: Vec<BTreeSet<String>> = ws
            .iter()
            .map(|p| BTreeSet::from([p.name.clone()]))
            .collect();
        selections.push(picked(&[
            "pathcraft",
            "pathcraft-strategy",
            "pathcraft-ui-egui",
        ]));
        // #510's batch: pathcraft-job and every package that depends on it.
        selections.push(picked(&[
            "pathcraft",
            "pathcraft-cli",
            "pathcraft-engine",
            "pathcraft-job",
            "pathcraft-linking",
            "pathcraft-mcp",
            "pathcraft-post",
            "pathcraft-reference",
            "pathcraft-strategy",
            "pathcraft-ui-egui",
            "xtask",
        ]));
        let mut resolved = BTreeSet::new();
        for sel in &selections {
            for (part, _) in TEST_PARTS {
                for cmd in restricted_test_commands(part, &ws, sel).unwrap() {
                    let mut args = vec!["tree".to_owned(), "--locked".to_owned()];
                    let mut it = cmd.iter().take_while(|a| *a != "--");
                    while let Some(a) = it.next() {
                        if a == "-p" || a == "--features" {
                            args.push(a.clone());
                            args.extend(it.next().cloned());
                        }
                    }
                    args.extend(["--depth".to_owned(), "0".to_owned()]);
                    if !resolved.insert(args.clone()) {
                        continue;
                    }
                    let out = Command::new(env!("CARGO"))
                        .args(&args)
                        .current_dir(&root)
                        .output()
                        .unwrap();
                    assert!(
                        out.status.success(),
                        "{part} for {sel:?}: cargo {} refused: {}",
                        cmd.join(" "),
                        String::from_utf8_lossy(&out.stderr)
                    );
                }
            }
        }
        assert!(
            resolved.len() > ws.len(),
            "{} commands checked",
            resolved.len()
        );
    }

    /// The selection over the real tree (D111.7 review): cross-package source reads and the
    /// path forms the tests use are found, and data no test reads fails closed.
    #[test]
    fn the_selection_finds_the_real_trees_readers() {
        let root = workspace_root().unwrap();
        let ws = workspace_packages(&root).unwrap();
        let readers = data_readers(&root, &ws).unwrap();
        let has = |f: &str, p: &str| readers(f).contains(p);
        // The engine's explanation test scans other crates' sources, the mcp crate's among
        // them, though the engine does not depend on it.
        assert!(has("crates/mcp/src/lib.rs", "pathcraft-engine"));
        // The user guide's label test scans the app's sources, which nothing depends on.
        assert!(has("apps/pathcraft/src/main.rs", "pathcraft-cli"));
        // `concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus")` in the app.
        assert!(has("corpus/01-block/part.stl", "pathcraft"));
        // `#[path = "../../../oracle/tests/common/mod.rs"]` in the reference's tests.
        assert!(has("oracle/tests/common/mod.rs", "pathcraft-reference"));
        assert!(has("schemas/pathcraft.job-1.json", "pathcraft-job"));
        assert!(has("docs/guide/README.md", "pathcraft-cli"));
        // xtask is no reader; most documentation has none.
        assert!(!has("docs/workflow.md", "xtask") && readers("docs/workflow.md").is_empty());
        let select = |f: &str| affected::select(&ws, &readers, &[f.to_owned()]);
        let s = select("crates/mcp/src/lib.rs");
        assert!(s.all.is_none() && s.packages.contains("pathcraft-engine"));
        let s = select("apps/pathcraft/src/main.rs");
        assert!(s.packages.contains("pathcraft-cli"));
        let j = affected::jobs(&s, &ws, TEST_PARTS, TEST_LIB_SHARES);
        assert!(j["test-c"]);
        assert!(select("docs/workflow.md").docs_only);
        // Data no test reads selects every package's tests, Markdown excepted.
        let s = select("fuzz/no-reader-here/x.bin");
        assert_eq!(s.packages.len(), ws.len());
    }

    #[test]
    fn a_commit_is_hex_and_never_an_option() {
        assert!(is_commit("92534d3"));
        assert!(is_commit(&"a".repeat(40)));
        for bad in [
            "--output=/x",
            "HEAD~1",
            "main",
            "abc",
            &"a".repeat(41),
            "92534d3 ",
        ] {
            assert!(!is_commit(bad), "{bad}");
        }
        let root = workspace_root().unwrap();
        assert!(changed_files(&root, "--output=/tmp/x", None).is_err());
        assert!(changed_files(&root, "92534d3", Some("-p")).is_err());
    }

    #[test]
    fn the_whole_test_gate_is_one_plain_run() {
        for part in [None, Some("test")] {
            assert_eq!(test_commands(part, &[], &[]).unwrap(), [full_test_args()]);
        }
    }

    #[test]
    fn a_test_part_naming_a_missing_test_is_an_error() {
        let mut all = named_tests();
        assert!(test_commands(Some("test-a"), &names(&all), &[]).is_ok());
        let gone = all.remove(0);
        // Whichever part is asked for: the rest part must not pick up a renamed test unseen.
        for (part, _) in TEST_PARTS {
            let e = test_commands(Some(part), &names(&all), &[]).unwrap_err();
            assert!(e.contains(gone), "{e}");
        }
        assert!(test_commands(Some("test-d"), &names(&all), &[]).is_err());
        assert!(test_commands(Some("checks"), &names(&all), &[]).is_err());
    }

    #[test]
    fn a_test_part_is_the_test_gate_alone() {
        for (part, _) in TEST_PARTS {
            let (gates, skipped) = ci_gates(true, false, Some(part)).unwrap();
            assert_eq!(gates, ["test"]);
            assert!(skipped.iter().any(|s| s.contains(part)));
            assert!(ci_gates(true, true, Some(part)).is_err());
        }
        assert_eq!(
            TEST_PARTS.last().map(|(n, m)| (*n, m.len())),
            Some((TEST_REST, 0))
        );
    }

    /// The names in the parts are integration tests this workspace has.
    #[test]
    fn the_test_parts_name_tests_of_this_workspace() {
        let (tests, examples) = test_targets(&workspace_root().unwrap()).unwrap();
        for (part, members) in TEST_PARTS {
            test_commands(Some(part), &tests, &examples).unwrap();
            for m in *members {
                assert!(tests.contains(&(*m).to_owned()), "{part}: {m}");
            }
        }
    }

    /// The merge queue runs the parts by these names: `checks` and `corpus`, and the test gate
    /// as its three parts, never as a whole. A renamed part must not leave a job that fails at
    /// once, and a new part must get its job.
    #[test]
    fn the_merge_queue_runs_every_part() {
        let root = workspace_root().unwrap();
        let queue = std::fs::read_to_string(root.join(".github/workflows/queue.yml")).unwrap();
        let parts: Vec<&str> = CI_PARTS
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| *p != "test")
            .chain(TEST_PARTS.iter().map(|(p, _)| *p))
            .collect();
        for part in &parts {
            assert!(
                queue.contains(&format!("cargo xtask ci --no-deny --part {part}\n"))
                    || queue.contains(&format!("cargo xtask ci --no-deny --part {part} ")),
                "queue.yml runs no --part {part}"
            );
        }
        assert_eq!(
            queue.matches("cargo xtask ci --no-deny --part ").count(),
            parts.len()
        );
        // Only the job that imports the STEP corpus reads its deploy key; the goldens run without.
        // A job's text: from its `  name:` line to the next line indented like it.
        let job = |name: &str| -> String {
            queue
                .lines()
                .skip_while(|l| *l != format!("  {name}:"))
                .enumerate()
                .take_while(|(i, l)| {
                    *i == 0 || !l.starts_with("  ") || l.starts_with("   ") || l.starts_with("  #")
                })
                .map(|(_, l)| l)
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(job("corpus").contains("secrets.CORPUS_DEPLOY_KEY"));
        assert!(job("corpus").contains("--part corpus"));
        assert!(job("golden").contains("--part golden"));
        assert!(!job("golden").contains("CORPUS_DEPLOY_KEY"));
    }

    /// GitHub's merge queue (D129): ci.yml's `merge_group` run runs the same parts as the label
    /// queue, each once, selects every part but `checks` by name, gives the corpus deploy key
    /// only to the corpus part's steps, and its check `gate` waits for every job it judges.
    #[test]
    fn the_merge_group_runs_every_part_and_gate_needs_them_all() {
        let root = workspace_root().unwrap();
        let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        assert!(ci.contains("\n  merge_group:\n    types: [checks_requested]\n"));
        let job = |name: &str| -> String {
            ci.lines()
                .skip_while(|l| *l != format!("  {name}:"))
                .enumerate()
                .take_while(|(i, l)| {
                    *i == 0 || !l.starts_with("  ") || l.starts_with("   ") || l.starts_with("  #")
                })
                .map(|(_, l)| l)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let group = job("group");
        let select = job("group-select");
        let parts: Vec<&str> = CI_PARTS
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| *p != "test")
            .chain(TEST_PARTS.iter().map(|(p, _)| *p))
            .collect();
        for part in &parts {
            assert!(
                group.contains(&format!("cargo xtask ci --no-deny --part {part}\n"))
                    || group.contains(&format!("cargo xtask ci --no-deny --part {part} ")),
                "the merge group runs no --part {part}"
            );
            if *part != "checks" {
                assert!(
                    select.contains(&format!("\"{part}\"")),
                    "{part} is never selected"
                );
            }
        }
        assert_eq!(
            group.matches("cargo xtask ci --no-deny --part ").count(),
            parts.len()
        );
        // A step of `group`: from its `      - ` line to the next one.
        let steps: Vec<&str> = group.split("\n      - ").skip(1).collect();
        assert!(steps.iter().any(|s| s.contains("CORPUS_DEPLOY_KEY")));
        for step in steps.iter().filter(|s| s.contains("CORPUS_DEPLOY_KEY")) {
            assert!(step.contains("if: matrix.part == 'corpus'"), "{step}");
        }
        assert!(group.contains("fail-fast: true"));
        assert!(job("group-deny").contains("cargo-deny-action"));
        let gate = job("gate");
        assert!(gate.contains("    needs: [gates, group-select, group, group-deny]\n"));
        assert!(gate.contains("always()"));
        // No other job of ci.yml runs on a merge group.
        for name in ["gates", "tier2", "wasm", "golden-wasip1", "deny"] {
            assert!(
                job(name).contains("github.event_name != 'merge_group'"),
                "{name} runs on a merge group"
            );
        }
    }
}
