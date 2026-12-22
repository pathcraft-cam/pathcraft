//! `cargo xtask step-corpus`: the STEP files of `pathcraft-cam/pathcraft-corpus` (docs/workflow.md,
//! "Corpus files (D50)") at the pinned commit [`PIN`], checked against that commit's
//! `SHA256SUMS`, and the import test of roadmap M3: every STEP file through `part.import`, at
//! least [`MIN_IMPORTED`] imported, every failure an error.
//!
//! The corpus is the checkout `local/corpus` (gitignored). When it is missing, it is cloned from
//! [`URL`] (or `$PATHCRAFT_CORPUS_URL`) and checked out at the pin; without access to the private
//! repository the gate is not run, and `cargo xtask ci` names it among the gates it skipped. A
//! checkout that lacks the pinned commit fetches it; its `HEAD` must be the pin or contain it
//! (files are only ever added there, so a later commit keeps the pinned files unchanged). The
//! manifest and the list of files come from the pinned commit itself, so neither a newer `HEAD`
//! nor local edits change what is checked: every listed file is read from the checkout and its
//! SHA-256 compared before any file is imported, and a file of the pinned commit's `step/` that
//! `SHA256SUMS` does not list is an error. Nothing is written into `local/corpus` after the
//! clone or fetch: `part.import` only reads, and the digest it reports must equal the checked
//! one.
//!
//! SHA-256 is PathCraft's own FIPS 180-4 implementation (`crates/engine/src/sha256.rs`, included
//! into xtask by path), so the gate needs neither a new dependency nor a `sha256sum` program.

use crate::sha256;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// The commit of `pathcraft-cam/pathcraft-corpus` this repository uses. Pins only move forward (the
/// corpus repository's README, rule 5).
pub const PIN: &str = "35adead04176172022d5a4f70a5db81fe42e6fef";

/// Where a missing `local/corpus` is cloned from, unless `$PATHCRAFT_CORPUS_URL` names another.
pub const URL: &str = "https://github.com/pathcraft-cam/pathcraft-corpus.git";

/// STEP files of the pinned corpus that must import. The M3 criterion is 30 of the 33 NIST
/// files; this is the floor measured at the pin (33 of 34: the one failure, a tessellated model
/// without a B-rep solid, is an error), and floors only rise (AGENTS.md golden rule 4).
pub const MIN_IMPORTED: usize = 33;

/// No corpus file is read beyond this size (the STEP reader's own cap is the same).
const MAX_FILE_BYTES: u64 = 256 << 20;

/// The checkout, relative to the workspace root.
const CHECKOUT: &str = "local/corpus";

/// A line of `SHA256SUMS`: the lower-case hex digest and the path relative to the corpus root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sum {
    pub sha256: String,
    pub path: String,
}

/// Parses `sha256sum` output: `<64 hex digits>`, a space, a space or `*` (binary mode), then a
/// relative path with `/` separators. A blank, short or escaped line, a path that is absolute
/// or leaves the directory, and a path listed twice are errors naming the line.
pub fn parse_sums(text: &str) -> Result<Vec<Sum>, Vec<String>> {
    let mut sums = Vec::new();
    let mut errs = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some((hash, path)) = split_sum_line(line) else {
            errs.push(format!(
                "SHA256SUMS line {n}: malformed (want `<64 hex digits>  <path>`): {line:?}"
            ));
            continue;
        };
        if let Err(why) = check_rel_path(path) {
            errs.push(format!("SHA256SUMS line {n}: {path:?}: {why}"));
            continue;
        }
        if !seen.insert(path.to_owned()) {
            errs.push(format!("SHA256SUMS line {n}: {path} is listed twice"));
            continue;
        }
        sums.push(Sum {
            sha256: hash.to_ascii_lowercase(),
            path: path.to_owned(),
        });
    }
    if sums.is_empty() && errs.is_empty() {
        errs.push("SHA256SUMS lists no file".to_owned());
    }
    if errs.is_empty() { Ok(sums) } else { Err(errs) }
}

fn split_sum_line(line: &str) -> Option<(&str, &str)> {
    let hash = line.get(..64)?;
    if !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = line
        .get(64..)?
        .strip_prefix("  ")
        .or_else(|| line.get(64..)?.strip_prefix(" *"))?;
    (!path.is_empty()).then_some((hash, path))
}

/// A path inside the corpus: relative, `/`-separated, no empty, `.` or `..` component.
fn check_rel_path(path: &str) -> Result<(), &'static str> {
    if path.starts_with('/') {
        return Err("an absolute path");
    }
    if path.contains('\\') {
        return Err("a backslash (escaped names are not read)");
    }
    if path
        .split('/')
        .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err("an empty, `.` or `..` path component");
    }
    if path.chars().any(char::is_control) {
        return Err("a control character");
    }
    Ok(())
}

/// Files of the corpus tree that must have a line in `SHA256SUMS`: everything under `step/`
/// except Markdown (the corpus README's rule 3).
fn must_be_listed(path: &str) -> bool {
    path.starts_with("step/") && !path.ends_with(".md")
}

/// A STEP file, by its extension in any case.
pub fn is_step(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".stp") || lower.ends_with(".step")
}

/// Checks the manifest against the pinned commit's file list `tree` and every listed file under
/// `dir` against its digest, before anything is parsed. A malformed line, a listed file that is
/// missing, unreadable, too large or not in the tree, a digest mismatch and a file of the tree
/// that is not listed are errors, each naming its file.
pub fn verify(dir: &Path, sums_text: &str, tree: &[String]) -> Result<Vec<Sum>, Vec<String>> {
    let sums = parse_sums(sums_text)?;
    let mut errs = Vec::new();
    let listed: BTreeSet<&str> = sums.iter().map(|s| s.path.as_str()).collect();
    let in_tree: BTreeSet<&str> = tree.iter().map(String::as_str).collect();
    for path in &in_tree {
        if must_be_listed(path) && !listed.contains(path) {
            errs.push(format!("{path}: not listed in SHA256SUMS"));
        }
    }
    for s in &sums {
        if !in_tree.contains(s.path.as_str()) {
            errs.push(format!(
                "{}: listed in SHA256SUMS but not in the pinned commit",
                s.path
            ));
            continue;
        }
        match read_capped(&dir.join(&s.path)) {
            Err(e) => errs.push(format!("{}: {e}", s.path)),
            Ok(bytes) => {
                let got = sha256::hex(&bytes);
                if got != s.sha256 {
                    errs.push(format!(
                        "{}: SHA-256 mismatch: SHA256SUMS lists {}, the file has {got}",
                        s.path, s.sha256
                    ));
                }
            }
        }
    }
    if errs.is_empty() { Ok(sums) } else { Err(errs) }
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "missing".to_owned(),
        _ => format!("cannot read: {e}"),
    })?;
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("larger than {MAX_FILE_BYTES} bytes"));
    }
    std::fs::read(path).map_err(|e| format!("cannot read: {e}"))
}

/// What became of one STEP file.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A validated, closed mesh.
    Imported { triangles: u64 },
    /// An import error with its code: an allowed failure.
    Error { code: String, message: String },
    /// Neither: a panic, a crash, no JSON, a part without triangles, other bytes than the
    /// checked ones. Always fails the gate.
    Violation(String),
}

/// Judges `pathcraft-cli call part.import` from its exit code and output.
pub fn classify(exit: Option<i32>, stdout: &[u8], stderr: &[u8], sha256: &str) -> Outcome {
    let tail = || {
        let s = String::from_utf8_lossy(stderr);
        let lines: Vec<&str> = s.lines().rev().take(3).collect();
        lines.into_iter().rev().collect::<Vec<_>>().join(" | ")
    };
    let Ok(v) = serde_json::from_slice::<Value>(stdout) else {
        return Outcome::Violation(format!(
            "the CLI printed no JSON (exit code {exit:?}): {}",
            tail()
        ));
    };
    match (v["ok"].as_bool(), exit) {
        (Some(true), Some(0)) => {
            let errors = v["diagnostics"]
                .as_array()
                .map_or(0, |d| d.iter().filter(|d| d["severity"] == "error").count());
            let triangles = v["value"]["triangles"].as_u64().unwrap_or(0);
            if v["value"]["sha256"].as_str() != Some(sha256) {
                Outcome::Violation(format!(
                    "the CLI imported other bytes than the checked ones (sha256 {})",
                    v["value"]["sha256"]
                ))
            } else if triangles == 0 {
                Outcome::Violation("imported without a triangle".to_owned())
            } else if errors > 0 {
                Outcome::Violation(format!("imported with {errors} error diagnostic(s)"))
            } else {
                Outcome::Imported { triangles }
            }
        }
        (Some(false), Some(1)) => {
            let code = v["error"]["code"].as_str().unwrap_or_default();
            let message = v["error"]["message"].as_str().unwrap_or_default();
            if code.is_empty() || message.is_empty() {
                Outcome::Violation(format!(
                    "an error without a code or message: {}",
                    v["error"]
                ))
            } else if code == "internal_panic" {
                Outcome::Violation(format!("a panic, not an import error: {message}"))
            } else {
                Outcome::Error {
                    code: code.to_owned(),
                    message: message.to_owned(),
                }
            }
        }
        _ => Outcome::Violation(format!(
            "exit code {exit:?} with \"ok\": {}: {}",
            v["ok"],
            tail()
        )),
    }
}

/// The gate's result: run, or not run and why.
pub enum Gate {
    Passed,
    Skipped(String),
}

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir);
    // Never wait for a password: without access the clone fails and the gate is skipped.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    cmd
}

/// Runs git and returns its stdout, or its first stderr line as the error.
fn git_out(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = git(dir)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!(
            "git {}: {}",
            args.join(" "),
            err.lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("failed")
        ))
    }
}

fn has_commit(dir: &Path, rev: &str) -> bool {
    git_out(dir, &["cat-file", "-e", &format!("{rev}^{{commit}}")]).is_ok()
}

/// Finds `local/corpus` (cloning it when missing) at a `HEAD` that is or contains [`PIN`].
/// `Ok(Err(reason))` when it is missing and cannot be cloned: the gate is then not run.
fn checkout(root: &Path) -> Result<Result<PathBuf, String>, String> {
    let dir = root.join(CHECKOUT);
    if !dir.exists() {
        let url = std::env::var("PATHCRAFT_CORPUS_URL").unwrap_or_else(|_| URL.to_owned());
        let local = root.join("local");
        std::fs::create_dir_all(&local).map_err(|e| format!("{}: {e}", local.display()))?;
        println!("step-corpus: {CHECKOUT} is missing; cloning {url}");
        if let Err(e) = git_out(
            &local,
            &["clone", "--quiet", "--no-checkout", &url, "corpus"],
        ) {
            return Ok(Err(format!(
                "{CHECKOUT} is missing and {url} cannot be cloned ({e}); see docs/workflow.md, \"Corpus files (D50)\""
            )));
        }
        git_out(&dir, &["checkout", "--quiet", "--detach", PIN])
            .map_err(|e| format!("{CHECKOUT}: the clone has no pinned commit {PIN}: {e}"))?;
    }
    // A plain directory inside this repository would otherwise answer for PathCraft's own git.
    let top = git_out(&dir, &["rev-parse", "--show-toplevel"])
        .map_err(|e| format!("{CHECKOUT} is not a git checkout of pathcraft-corpus: {e}"))?;
    let top = PathBuf::from(String::from_utf8_lossy(&top).trim());
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same(&top, &dir) {
        return Err(format!(
            "{CHECKOUT} is not a git checkout of pathcraft-corpus (its repository is {})",
            top.display()
        ));
    }
    if !has_commit(&dir, PIN) {
        println!("step-corpus: fetching the pinned commit {PIN}");
        git_out(&dir, &["fetch", "--quiet", "origin", PIN]).map_err(|e| {
            format!("{CHECKOUT} does not have the pinned commit {PIN} and cannot fetch it: {e}")
        })?;
        if !has_commit(&dir, PIN) {
            return Err(format!(
                "{CHECKOUT}: the pinned commit {PIN} is still missing after the fetch"
            ));
        }
    }
    let head = git_out(&dir, &["rev-parse", "HEAD"])?;
    let head = String::from_utf8_lossy(&head).trim().to_owned();
    if head != PIN && git_out(&dir, &["merge-base", "--is-ancestor", PIN, "HEAD"]).is_err() {
        return Err(format!(
            "{CHECKOUT} is at {head}, which does not contain the pinned commit {PIN}; \
             run `git -C {CHECKOUT} checkout {PIN}` or pull"
        ));
    }
    Ok(Ok(dir))
}

/// The gate: the checkout, the digests, then the import of every STEP file with the
/// `pathcraft-cli` binary that `build_cli` builds (called only once the digests pass).
pub fn run(root: &Path, build_cli: &dyn Fn() -> Result<PathBuf, String>) -> Result<Gate, String> {
    let dir = match checkout(root)? {
        Ok(dir) => dir,
        Err(reason) => return Ok(Gate::Skipped(reason)),
    };
    let sums_text = git_out(&dir, &["show", &format!("{PIN}:SHA256SUMS")])?;
    let sums_text = String::from_utf8(sums_text)
        .map_err(|_| format!("{CHECKOUT}: SHA256SUMS at {PIN} is not UTF-8"))?;
    let tree = git_out(&dir, &["ls-tree", "-r", "-z", "--name-only", PIN])?;
    let tree: Vec<String> = String::from_utf8_lossy(&tree)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let sums = verify(&dir, &sums_text, &tree).map_err(|errs| {
        format!(
            "step-corpus: {CHECKOUT} does not match SHA256SUMS at {PIN}: {} problem(s)\n  {}",
            errs.len(),
            errs.join("\n  ")
        )
    })?;
    let steps: Vec<Sum> = sums.into_iter().filter(|s| is_step(&s.path)).collect();
    println!(
        "step-corpus: {CHECKOUT} at {PIN}: every file matches SHA256SUMS; importing {} STEP files",
        steps.len()
    );
    let cli = build_cli()?;
    let results = import_all(&cli, &dir, &steps)?;
    report(&results)
}

/// Imports every file with `pathcraft-cli call part.import`, one process per file (a crash of
/// one is reported as that file's), a few at a time; results in the order of `steps`.
fn import_all(cli: &Path, dir: &Path, steps: &[Sum]) -> Result<Vec<(Sum, Outcome, f64)>, String> {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    let next = AtomicUsize::new(0);
    let results: Mutex<BTreeMap<usize, (Outcome, f64)>> = Mutex::new(BTreeMap::new());
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, 8);
    let work = || -> Result<(), String> {
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(s) = steps.get(i) else {
                return Ok(());
            };
            let path = dir.join(&s.path);
            let params = serde_json::json!({ "path": path.to_string_lossy() }).to_string();
            // Dev tool: the runtime is printed, never part of an output.
            #[allow(clippy::disallowed_methods)]
            let t0 = std::time::Instant::now();
            let out = Command::new(cli)
                .args(["call", "part.import", &params])
                .output()
                .map_err(|e| format!("cannot run {}: {e}", cli.display()))?;
            let secs = t0.elapsed().as_secs_f64();
            let outcome = classify(out.status.code(), &out.stdout, &out.stderr, &s.sha256);
            results
                .lock()
                .map_err(|_| "step-corpus: a worker panicked".to_owned())?
                .insert(i, (outcome, secs));
        }
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        handles.into_iter().try_for_each(|h| {
            h.join()
                .map_err(|_| "step-corpus: a worker panicked".to_owned())?
        })
    })?;
    let mut results = results
        .into_inner()
        .map_err(|_| "step-corpus: a worker panicked".to_owned())?;
    steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            results
                .remove(&i)
                .map(|(o, secs)| (s.clone(), o, secs))
                .ok_or_else(|| format!("step-corpus: {} was not imported", s.path))
        })
        .collect()
}

fn report(results: &[(Sum, Outcome, f64)]) -> Result<Gate, String> {
    let mut imported = 0;
    let mut failed = Vec::new();
    let mut violations = Vec::new();
    for (s, outcome, secs) in results {
        let line = match outcome {
            Outcome::Imported { triangles } => {
                imported += 1;
                format!("imported, {triangles} triangles")
            }
            Outcome::Error { code, message } => {
                failed.push(format!("{} ({code})", s.path));
                format!("error {code}: {message}")
            }
            Outcome::Violation(why) => {
                violations.push(format!("{}: {why}", s.path));
                format!("NOT AN ERROR: {why}")
            }
        };
        println!("step-corpus: {:>6.1} s  {}: {line}", secs, s.path);
    }
    let total = results.len();
    let mut errs = Vec::new();
    if imported < MIN_IMPORTED {
        errs.push(format!(
            "{imported} of {total} STEP files import, fewer than the floor of {MIN_IMPORTED}"
        ));
    }
    errs.extend(
        violations
            .iter()
            .map(|v| format!("a failure that is not an import error: {v}")),
    );
    if errs.is_empty() {
        println!(
            "step-corpus: {imported} of {total} STEP files import (floor {MIN_IMPORTED}); {} fail, each with an error{}{}",
            failed.len(),
            if failed.is_empty() { "" } else { ": " },
            failed.join(", ")
        );
        Ok(Gate::Passed)
    } else {
        Err(format!(
            "step-corpus: {} problem(s)\n  {}",
            errs.len(),
            errs.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory under the system's temporary directory, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir()
                .join(format!("xtask-step-corpus-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn write(&self, path: &str, bytes: &[u8]) {
            let p = self.0.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const A: &[u8] = b"ISO-10303-21;\nEND-ISO-10303-21;\n";
    const B: &[u8] = b"a readme\n";

    fn line(bytes: &[u8], path: &str) -> String {
        format!("{}  {path}\n", sha256::hex(bytes))
    }

    /// Two files, written and listed; `tree` is the pinned commit's file list.
    fn corpus(name: &str) -> (TempDir, String, Vec<String>) {
        let d = TempDir::new(name);
        d.write("step/a/part.stp", A);
        d.write("step/a/README.txt", B);
        d.write("step/a/README.md", b"not listed: Markdown");
        let sums = line(A, "step/a/part.stp") + &line(B, "step/a/README.txt");
        let tree = ["README.md", "SHA256SUMS", "step/a/README.md"]
            .into_iter()
            .chain(["step/a/README.txt", "step/a/part.stp"])
            .map(str::to_owned)
            .collect();
        (d, sums, tree)
    }

    #[test]
    fn a_matching_corpus_passes() {
        let (d, sums, tree) = corpus("ok");
        let got = verify(&d.0, &sums, &tree).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].path, "step/a/part.stp");
        assert_eq!(got[0].sha256, sha256::hex(A));
        assert!(is_step(&got[0].path) && !is_step(&got[1].path));
        assert!(is_step("x/PART.STEP") && is_step("y.Stp") && !is_step("z.stl"));
    }

    #[test]
    fn a_digest_mismatch_names_the_file() {
        let (d, sums, tree) = corpus("mismatch");
        // A truncated file.
        d.write("step/a/part.stp", &A[..10]);
        let errs = verify(&d.0, &sums, &tree).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].starts_with("step/a/part.stp: SHA-256 mismatch"),
            "{errs:?}"
        );
        assert!(errs[0].contains(&sha256::hex(A)), "{errs:?}");
        assert!(errs[0].contains(&sha256::hex(&A[..10])), "{errs:?}");
    }

    #[test]
    fn a_missing_file_names_the_file() {
        let (d, sums, tree) = corpus("missing");
        std::fs::remove_file(d.0.join("step/a/README.txt")).unwrap();
        let errs = verify(&d.0, &sums, &tree).unwrap_err();
        assert_eq!(errs, ["step/a/README.txt: missing"]);
        // A directory where a file should be is no file either.
        std::fs::create_dir_all(d.0.join("step/a/README.txt")).unwrap();
        let errs = verify(&d.0, &sums, &tree).unwrap_err();
        assert_eq!(errs, ["step/a/README.txt: not a regular file"]);
    }

    #[test]
    fn an_unlisted_file_names_the_file() {
        let (d, sums, mut tree) = corpus("unlisted");
        d.write("step/b/other.STEP", A);
        tree.push("step/b/other.STEP".to_owned());
        let errs = verify(&d.0, &sums, &tree).unwrap_err();
        assert_eq!(errs, ["step/b/other.STEP: not listed in SHA256SUMS"]);
        // A file listed but not in the pinned commit (only in the working tree).
        let (d, mut sums, tree) = corpus("untracked");
        d.write("step/c.stp", A);
        sums.push_str(&line(A, "step/c.stp"));
        let errs = verify(&d.0, &sums, &tree).unwrap_err();
        assert_eq!(
            errs,
            ["step/c.stp: listed in SHA256SUMS but not in the pinned commit"]
        );
    }

    #[test]
    fn malformed_lines_are_errors_naming_the_line() {
        let h = sha256::hex(A);
        for (text, want) in [
            (format!("{h} step/a.stp\n"), "line 1: malformed"),
            (format!("{}  step/a.stp\n", &h[..63]), "line 1: malformed"),
            (format!("{}x  step/a.stp\n", &h[..63]), "line 1: malformed"),
            (format!("{h}  \n"), "line 1: malformed"),
            (format!("{h}  step/a.stp\n\n"), "line 2: malformed"),
            (format!("\\{h}  step\\\\a.stp\n"), "line 1: malformed"),
            (format!("{h}  /etc/passwd\n"), "an absolute path"),
            (format!("{h}  step/../../x.stp\n"), "`..` path component"),
            (format!("{h}  step//x.stp\n"), "`..` path component"),
            (format!("{h}  step\\x.stp\n"), "a backslash"),
            (
                format!("{h}  step/a.stp\n{h} *step/a.stp\n"),
                "line 2: step/a.stp is listed twice",
            ),
            (String::new(), "lists no file"),
            ("é".repeat(40), "line 1: malformed"),
        ] {
            let errs = parse_sums(&text).unwrap_err();
            assert!(errs.iter().any(|e| e.contains(want)), "{text:?}: {errs:?}");
        }
        // Binary mode, upper-case hex and CRLF are what sha256sum writes or accepts.
        let up = h.to_ascii_uppercase();
        let sums = parse_sums(&format!("{up} *step/a.stp\r\n{h}  step/b c.stp\n")).unwrap();
        assert_eq!(sums[0].sha256, h);
        assert_eq!(sums[0].path, "step/a.stp");
        assert_eq!(sums[1].path, "step/b c.stp");
        // A malformed manifest is an error before any file is read.
        let d = TempDir::new("malformed");
        assert!(verify(&d.0, "nonsense\n", &[]).is_err());
    }

    #[test]
    fn only_import_errors_are_allowed_failures() {
        let h = sha256::hex(A);
        let ok = |sha: &str, triangles: u64, severity: &str| {
            serde_json::json!({
                "ok": true,
                "diagnostics": [{ "severity": severity, "code": "c", "message": "m" }],
                "value": { "sha256": sha, "triangles": triangles },
            })
            .to_string()
        };
        let err = |code: &str, message: &str| {
            serde_json::json!({ "ok": false, "error": { "code": code, "message": message } })
                .to_string()
        };
        let c = |exit, out: String| classify(exit, out.as_bytes(), b"", &h);
        assert_eq!(
            c(Some(0), ok(&h, 12, "info")),
            Outcome::Imported { triangles: 12 }
        );
        assert_eq!(
            c(Some(1), err("import_failed", "no solid")),
            Outcome::Error {
                code: "import_failed".into(),
                message: "no solid".into()
            }
        );
        for (exit, out) in [
            (Some(0), ok(&"0".repeat(64), 12, "info")),
            (Some(0), ok(&h, 0, "info")),
            (Some(0), ok(&h, 12, "error")),
            (Some(1), ok(&h, 12, "info")),
            (Some(1), err("internal_panic", "index out of bounds")),
            (Some(1), err("", "m")),
            (Some(1), err("import_failed", "")),
            (Some(2), err("import_failed", "m")),
            (None, String::new()),
            (Some(101), "thread 'main' panicked".to_owned()),
        ] {
            assert!(
                matches!(c(exit, out.clone()), Outcome::Violation(_)),
                "{exit:?} {out}"
            );
        }
    }

    #[test]
    fn the_pin_is_a_full_commit_id() {
        assert_eq!(PIN.len(), 40);
        assert!(
            PIN.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
    }
}
