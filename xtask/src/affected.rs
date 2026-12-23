//! `cargo xtask affected`: what a change can affect, so that CI tests only that (D111.7, #505).
//!
//! The input is the list of files a change touches (from `git diff` or from the pull requests'
//! file lists); the output is a [`Selection`]:
//!
//! - `all`: run everything. Any file the rules below cannot map selects everything: the
//!   lockfile, any `Cargo.toml` (workspace, profiles, a crate's dependencies or features), the
//!   toolchain and build configuration (`rust-toolchain*`, `.cargo/`, `clippy.toml`,
//!   `rustfmt.toml`, `deny.toml`), CI itself (`.github/`, `xtask/`), `scripts/`, `shell.nix`,
//!   and every path outside the known places. So does an empty or unreadable file list.
//! - `packages`: the workspace packages changed, plus every package that depends on one of them
//!   (any dependency kind, transitively, from `cargo metadata`). A file belongs to the package
//!   whose directory holds it (the deepest one).
//! - Data directories outside the packages ([`DATA_DIRS`]): a change there selects the packages
//!   whose Rust sources name the file, a directory above it, or the whole data directory in a
//!   string literal (`"corpus/…"`, `"/../../corpus"`, `join("corpus")`, `#[path]`,
//!   `include_str!`), found by [`path_refs`], and their dependents. A data file no package reads
//!   selects every package's tests, unless it is Markdown (fail closed). A package's file also
//!   selects the packages whose sources name it (a test that scans another crate's sources).
//!   (xtask is no reader: what it reads is what the `checks` job's gates read.)
//! - `output`: whether the change can alter the program output that the golden and corpus gates
//!   check: a changed package in [`output_packages`] (`pathcraft-engine` and everything it
//!   depends on, plus `pathcraft-cli` and `pathcraft-mcp`, which run the corpus), or a file in
//!   [`OUTPUT_DATA`] (`corpus/`, `machines/`, `tests/golden/`).
//! - Documentation ([`is_docs`]): Markdown at the top level, the licence texts, `.claude/` and
//!   `.gitignore` select nothing; `docs/` selects only the packages whose tests read it. A
//!   change of documentation alone runs only the `checks` job, which every change runs.
//!
//! Every file name is hostile input (golden rule 3): a name that is empty, absolute, has `..`,
//! a backslash or a control character, or is longer than [`MAX_PATH`], selects everything.

use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

/// Directories outside the packages that tests read, and whether they shape output.
pub const DATA_DIRS: &[&str] = &["corpus", "machines", "tests", "schemas", "fuzz", "docs"];
/// Data whose change can alter what the golden and corpus gates compare.
pub const OUTPUT_DATA: &[&str] = &["corpus/", "machines/", "tests/golden/"];
/// Files and directories whose change selects everything.
const ALL_FILES: &[&str] = &[
    "Cargo.lock",
    "rust-toolchain",
    "rust-toolchain.toml",
    "clippy.toml",
    "rustfmt.toml",
    "deny.toml",
    "shell.nix",
];
const ALL_DIRS: &[&str] = &[".cargo/", ".github/", "xtask/", "scripts/"];
/// The package whose closure of dependencies is the output pipeline.
const OUTPUT_ROOT: &str = "pathcraft-engine";
/// Packages outside that closure that the corpus gates run.
const OUTPUT_RUNNERS: &[&str] = &["pathcraft-cli", "pathcraft-mcp"];
/// The most files a selection reads; more selects everything.
pub const MAX_FILES: usize = 10_000;
pub const MAX_PATH: usize = 1024;

/// A workspace package, as far as the selection needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    /// Its directory relative to the workspace root, `/`-separated, without a trailing `/`.
    pub dir: String,
    /// Workspace packages it depends on (any kind).
    pub deps: Vec<String>,
    pub has_lib: bool,
    pub has_bins: bool,
    /// Its integration test targets.
    pub tests: Vec<String>,
    /// Its examples that `cargo test` runs (`test = true`).
    pub tested_examples: Vec<String>,
    /// All its examples (`cargo test` builds them).
    pub examples: Vec<String>,
}

/// The workspace's packages from `cargo metadata --no-deps`.
pub fn packages(meta: &Value, root: &Path) -> Result<Vec<Package>, String> {
    const WHAT: &str = "cargo metadata";
    let list = meta["packages"]
        .as_array()
        .ok_or_else(|| format!("{WHAT}: no packages"))?;
    let names: BTreeSet<&str> = list.iter().filter_map(|p| p["name"].as_str()).collect();
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let mut out = Vec::new();
    for p in list {
        let name = p["name"]
            .as_str()
            .ok_or_else(|| format!("{WHAT}: a package without a name"))?;
        let manifest = p["manifest_path"]
            .as_str()
            .ok_or_else(|| format!("{WHAT}: {name} has no manifest_path"))?;
        // Both sides canonical: on Windows `canonicalize` gives the root a `\\?\` prefix that
        // cargo's manifest paths lack, and a symlinked checkout differs the same way.
        let dir = Path::new(manifest)
            .parent()
            .and_then(|d| {
                let d = d.canonicalize().unwrap_or_else(|_| d.to_path_buf());
                d.strip_prefix(&root).ok().map(Path::to_path_buf)
            })
            .ok_or_else(|| format!("{WHAT}: {name} is outside the workspace"))?;
        let dir = dir
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let mut pkg = Package {
            name: name.to_owned(),
            dir,
            ..Package::default()
        };
        for d in p["dependencies"].as_array().into_iter().flatten() {
            if let Some(n) = d["name"].as_str()
                && names.contains(n)
                && !pkg.deps.iter().any(|x| x == n)
            {
                pkg.deps.push(n.to_owned());
            }
        }
        for t in p["targets"].as_array().into_iter().flatten() {
            let kind = |k: &str| {
                t["kind"]
                    .as_array()
                    .is_some_and(|ks| ks.iter().any(|x| x == k))
            };
            let tname = t["name"]
                .as_str()
                .ok_or_else(|| format!("{WHAT}: {name} has a target without a name"))?
                .to_owned();
            if kind("lib") || kind("rlib") || kind("proc-macro") {
                pkg.has_lib = true;
            } else if kind("bin") {
                pkg.has_bins = true;
            } else if kind("test") {
                pkg.tests.push(tname);
            } else if kind("example") {
                if t["test"] == Value::Bool(true) {
                    pkg.tested_examples.push(tname.clone());
                }
                pkg.examples.push(tname);
            }
        }
        out.push(pkg);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// What a change selects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Run everything, and why.
    pub all: Option<String>,
    /// Changed packages and their dependents.
    pub packages: BTreeSet<String>,
    /// Whether the golden and corpus gates must run.
    pub output: bool,
    /// Every file was documentation.
    pub docs_only: bool,
    /// Why each package or flag was selected, one line per rule that fired.
    pub notes: Vec<String>,
}

impl Selection {
    pub fn everything(reason: String) -> Self {
        Selection {
            all: Some(reason),
            ..Selection::default()
        }
    }
}

/// Whether a path is documentation that no test reads: top-level Markdown, the licence texts,
/// `.claude/` and `.gitignore`. (`docs/` is data that some tests read, see [`DATA_DIRS`].)
pub fn is_docs(path: &str) -> bool {
    if path.starts_with(".claude/") || path == ".gitignore" {
        return true;
    }
    !path.contains('/')
        && (path.ends_with(".md") || path.starts_with("LICENSE") || path == "NOTICE")
}

fn hostile(path: &str) -> bool {
    path.is_empty()
        || path.len() > MAX_PATH
        || path.starts_with('/')
        || path.contains('\\')
        || path
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
        || path.chars().any(char::is_control)
}

/// The packages in the dependency closure of `name` (itself included).
fn closure<'a>(pkgs: &'a [Package], name: &str) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![name];
    while let Some(n) = todo.pop() {
        if let Some(p) = pkgs.iter().find(|p| p.name == n)
            && seen.insert(p.name.as_str())
        {
            todo.extend(p.deps.iter().map(String::as_str));
        }
    }
    seen
}

/// The packages whose change can alter program output: [`OUTPUT_ROOT`] with every package it
/// depends on, and [`OUTPUT_RUNNERS`].
pub fn output_packages(pkgs: &[Package]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = closure(pkgs, OUTPUT_ROOT)
        .into_iter()
        .map(str::to_owned)
        .collect();
    out.extend(OUTPUT_RUNNERS.iter().map(|s| (*s).to_owned()));
    out
}

/// Whether cargo takes `--features <target>/<feature>` with `-p` for each of `names`: one of
/// them is `target` or depends on it directly. Cargo refuses a `dep/feature` whose `dep` is
/// only further down the graph ("none of the selected packages contains this feature"), so being
/// in its dependency closure is not enough.
pub fn names_feature_of(pkgs: &[Package], names: &BTreeSet<String>, target: &str) -> bool {
    names.iter().any(|n| {
        n == target
            || pkgs
                .iter()
                .any(|p| &p.name == n && p.deps.iter().any(|d| d == target))
    })
}

/// Top-level directories of the workspace's packages: a test may read another package's files.
pub const PACKAGE_DIRS: &[&str] = &["crates", "apps", "oracle"];

/// The repository paths that Rust source `text` names in a string literal, as prefixes, for every
/// top-level name in [`DATA_DIRS`] and [`PACKAGE_DIRS`]. The name must be the literal's first
/// path component after any number of `../` and at most one leading `/` (as in
/// `concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus")`), followed by `/` or the closing quote.
/// The path runs to the closing quote, a `{` (a format argument) or whitespace: `"dir/sub/{p}"`
/// gives `dir/sub/`, `"../../dir/f.md"` gives `dir/f.md`, `include_str!("../../../oracle/src/a.rs")`
/// gives `oracle/src/a.rs`. A literal that is only a data directory's name (`"../../schemas"`,
/// `join("corpus")`, `Path::new("schemas")`, `const D: &str = "fuzz"`) gives the whole directory,
/// except `"docs"`, which is a common JSON key; a bare package directory name gives nothing.
pub fn path_refs(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut refs = Vec::new();
    for name in DATA_DIRS.iter().chain(PACKAGE_DIRS) {
        let mut from = 0;
        while let Some(i) = text.get(from..).and_then(|t| t.find(name)) {
            let at = from.saturating_add(i);
            from = at.saturating_add(1);
            let end = at.saturating_add(name.len());
            // Back over `../` and one `/` to the opening quote.
            let mut start = at;
            while start >= 3 && text.get(start - 3..start) == Some("../") {
                start -= 3;
            }
            if start >= 1 && bytes.get(start - 1) == Some(&b'/') {
                start -= 1;
            }
            if start == 0 || bytes.get(start - 1) != Some(&b'"') {
                continue;
            }
            match bytes.get(end) {
                Some(b'/') => {
                    let rest = text.get(end..).unwrap_or("");
                    let stop = rest
                        .find(|c: char| c == '"' || c == '{' || c.is_whitespace())
                        .unwrap_or(rest.len());
                    refs.push(format!("{name}{}", rest.get(..stop).unwrap_or("")));
                }
                Some(b'"')
                    if DATA_DIRS.contains(name)
                        && (*name != "docs" || joined(text, start, end)) =>
                {
                    refs.push((*name).to_owned());
                }
                _ => {}
            }
        }
    }
    refs
}

/// Whether the bare literal at `start..end` (without its quotes) is used as a path: the
/// argument of `new(`, `from(` or `join(`, or joined right after (`"docs").join(`).
fn joined(text: &str, start: usize, end: usize) -> bool {
    let before = text.get(..start.saturating_sub(1)).unwrap_or("").trim_end();
    let after = text.get(end.saturating_add(1)..).unwrap_or("").trim_start();
    ["new(", "from(", "join("]
        .iter()
        .any(|c| before.ends_with(c))
        || after.starts_with(").join(")
}

/// String literals that start with `../`, resolved against each of `bases` (repository-relative
/// directories: the source file's own and its package's), for sibling paths such as
/// `"../../mcp/src"` that [`path_refs`] does not see. A literal that is only `..` steps, or one
/// that leaves the repository, gives nothing. A wrong base only adds readers, which runs more.
pub fn relative_refs(text: &str, bases: &[&str]) -> Vec<String> {
    let mut refs = Vec::new();
    let mut from = 0;
    while let Some(i) = text.get(from..).and_then(|t| t.find("\"../")) {
        let at = from.saturating_add(i).saturating_add(1);
        from = at;
        let rest = text.get(at..).unwrap_or("");
        let stop = rest
            .find(|c: char| c == '"' || c == '{' || c.is_whitespace())
            .unwrap_or(rest.len());
        let lit = rest.get(..stop).unwrap_or("");
        if lit.split('/').all(|c| matches!(c, "" | "." | "..")) {
            continue;
        }
        for base in bases {
            if let Some(p) = resolve(base, lit) {
                refs.push(p);
            }
        }
    }
    refs
}

/// `rel` resolved against the repository-relative directory `base`; `None` above the root.
fn resolve(base: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|c| !c.is_empty()).collect();
    for c in rel.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            c => parts.push(c),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether a path reference from [`path_refs`] covers the file `f`.
pub fn covers(reference: &str, f: &str) -> bool {
    f == reference
        || f.strip_prefix(reference)
            .is_some_and(|rest| reference.ends_with('/') || rest.starts_with('/'))
        || (reference.ends_with('/') && f.starts_with(reference))
}

/// The selection for `files`. `readers(file)` names the packages whose sources read a data
/// or package file ([`path_refs`] over each package's `.rs` files, matched with [`covers`]).
pub fn select(
    pkgs: &[Package],
    readers: &dyn Fn(&str) -> BTreeSet<String>,
    files: &[String],
) -> Selection {
    if files.is_empty() {
        return Selection::everything("no changed files were listed".to_owned());
    }
    if files.len() > MAX_FILES {
        return Selection::everything(format!("{} changed files", files.len()));
    }
    let output_pkgs = output_packages(pkgs);
    let mut sel = Selection::default();
    let mut changed: BTreeSet<String> = BTreeSet::new();
    // Packages whose own files changed (not only data their tests read): these decide `output`.
    let mut code: BTreeSet<String> = BTreeSet::new();
    let mut docs = 0usize;
    for f in files {
        if hostile(f) {
            return Selection::everything(format!("{f:?} is no repository path"));
        }
        let top = f.split('/').next().unwrap_or(f);
        if ALL_FILES.contains(&f.as_str())
            || f == "Cargo.toml"
            || f.ends_with("/Cargo.toml")
            || ALL_DIRS.iter().any(|d| f.starts_with(d))
        {
            return Selection::everything(format!("{f} changes the build or CI"));
        }
        if is_docs(f) {
            docs = docs.saturating_add(1);
            continue;
        }
        // The deepest package directory holding the file.
        let owner = pkgs
            .iter()
            .filter(|p| !p.dir.is_empty() && f.starts_with(&format!("{}/", p.dir)))
            .max_by_key(|p| p.dir.len());
        if let Some(p) = owner {
            code.insert(p.name.clone());
            if changed.insert(p.name.clone()) {
                sel.notes.push(format!("{f}: package {}", p.name));
            }
            // Another package's tests may read this package's files.
            for r in readers(f) {
                if changed.insert(r.clone()) {
                    sel.notes.push(format!("{f}: read by package {r}"));
                }
            }
            continue;
        }
        if f.contains('/') && DATA_DIRS.contains(&top) {
            let readers = readers(f);
            // Output data is judged by the golden and corpus gates, whatever reads it.
            let is_output = OUTPUT_DATA.iter().any(|d| f.starts_with(d));
            if is_output && !sel.output {
                sel.output = true;
                sel.notes.push(format!("{f}: output data"));
            }
            if readers.is_empty() && !is_output {
                if f.ends_with(".md") {
                    // Markdown no test reads: documentation.
                    docs = docs.saturating_add(1);
                } else {
                    // Data no known test reads: fail closed, every package's tests run.
                    sel.notes
                        .push(format!("{f}: no known reader, every package"));
                    changed.extend(pkgs.iter().map(|p| p.name.clone()));
                }
            }
            for r in readers {
                if changed.insert(r.clone()) {
                    sel.notes.push(format!("{f}: read by package {r}"));
                }
            }
            continue;
        }
        return Selection::everything(format!("{f} is in no known place"));
    }
    // Every package that depends, transitively, on a changed one.
    let mut all = changed.clone();
    loop {
        let more: Vec<String> = pkgs
            .iter()
            .filter(|p| !all.contains(&p.name) && p.deps.iter().any(|d| all.contains(d)))
            .map(|p| p.name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        all.extend(more);
    }
    if let Some(p) = code.iter().find(|p| output_pkgs.contains(*p))
        && !sel.output
    {
        sel.output = true;
        sel.notes.push(format!("package {p} shapes output"));
    }
    sel.docs_only = all.is_empty() && !sel.output && docs == files.len();
    sel.packages = all;
    sel
}

/// The merge queue's gate jobs a selection needs. `test_parts` are the named integration tests
/// of each test part (the last part runs the rest); `lib_shares` the libraries whose unit tests a
/// part runs in part (`(part, package, filters)`), which that part needs when the package is
/// selected.
pub fn jobs(
    sel: &Selection,
    pkgs: &[Package],
    test_parts: &[(&str, &[&str])],
    lib_shares: &[(&str, &str, &[&str])],
) -> BTreeMap<String, bool> {
    let all = sel.all.is_some();
    let owned = |t: &str| {
        pkgs.iter()
            .any(|p| sel.packages.contains(&p.name) && p.tests.iter().any(|x| x == t))
    };
    let mut jobs = BTreeMap::new();
    jobs.insert("checks".to_owned(), true);
    jobs.insert("deny".to_owned(), all);
    // One value for both (D115): verify-corpus in `corpus` reads the committed verify reports,
    // which only `golden` proves equal to a fresh run, so neither is ever selected alone.
    let output = all || sel.output;
    jobs.insert("golden".to_owned(), output);
    jobs.insert("corpus".to_owned(), output);
    for (i, (part, members)) in test_parts.iter().enumerate() {
        let rest = i.saturating_add(1) == test_parts.len();
        let needed = all
            || if rest {
                !sel.packages.is_empty()
            } else {
                members.iter().any(|t| owned(t))
                    || lib_shares
                        .iter()
                        .any(|(p, pkg, _)| p == part && sel.packages.contains(*pkg))
            };
        jobs.insert((*part).to_owned(), needed);
    }
    jobs
}

/// The selection as JSON for the workflows: `jobs` says which gate jobs run, `packages` is the
/// comma-separated `--packages` argument (empty when `all`).
pub fn to_json(sel: &Selection, jobs: &BTreeMap<String, bool>) -> String {
    json!({
        "all": sel.all.is_some(),
        "reason": sel.all,
        "packages": if sel.all.is_some() { String::new() } else {
            sel.packages.iter().cloned().collect::<Vec<_>>().join(",")
        },
        "output": sel.all.is_some() || sel.output,
        "docs_only": sel.all.is_none() && sel.docs_only,
        "jobs": jobs,
        "notes": sel.notes,
    })
    .to_string()
}

/// What a selection needs, read back from [`to_json`] for the report job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needed {
    pub jobs: BTreeMap<String, bool>,
    /// Everything selected: a test part must have run unrestricted.
    pub all: bool,
    /// The packages a restricted test part must have covered.
    pub packages: BTreeSet<String>,
}

/// Reads [`to_json`] back. Every key of `expect` must be in `jobs` with a boolean, `all` must be
/// a boolean and `packages` a comma-separated list of package names; anything else is an error.
pub fn needed_from_json(v: &Value, expect: &[&str]) -> Result<Needed, String> {
    let map = v["jobs"].as_object().ok_or("selection: no jobs object")?;
    if let Some(extra) = map.keys().find(|k| !expect.contains(&k.as_str())) {
        return Err(format!("selection: unknown job {extra:?}"));
    }
    let jobs = expect
        .iter()
        .map(|k| {
            map.get(*k)
                .and_then(Value::as_bool)
                .map(|b| ((*k).to_owned(), b))
                .ok_or_else(|| format!("selection: job {k:?} is not a boolean"))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let all = v["all"]
        .as_bool()
        .ok_or("selection: `all` is not a boolean")?;
    let packages = package_list(v["packages"].as_str().ok_or("selection: no packages")?)?;
    Ok(Needed {
        jobs,
        all,
        packages,
    })
}

/// A comma-separated list of package names (a test job's `--packages`, or `all`'s absence).
pub fn package_list(s: &str) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for p in s.split(',').filter(|p| !p.is_empty()) {
        if p.len() > 64
            || !p
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("selection: {p:?} is no package name"));
        }
        out.insert(p.to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(name: &str, dir: &str, deps: &[&str], tests: &[&str]) -> Package {
        Package {
            name: name.to_owned(),
            dir: dir.to_owned(),
            deps: deps.iter().map(|s| (*s).to_owned()).collect(),
            has_lib: true,
            has_bins: false,
            tests: tests.iter().map(|s| (*s).to_owned()).collect(),
            tested_examples: Vec::new(),
            examples: Vec::new(),
        }
    }

    /// A manifest path that is not canonical (Windows' paths without the `\\?\` prefix that
    /// `canonicalize` adds to the root; here a symlinked checkout) is still inside the
    /// workspace. Before the fix: "cargo metadata: pathcraft-engine is outside the workspace".
    #[cfg(unix)]
    #[test]
    fn a_manifest_path_that_is_not_canonical_is_inside_the_workspace() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .canonicalize()
            .unwrap();
        let link_dir = std::env::temp_dir().join("pathcraft-affected-symlink");
        let _ = std::fs::remove_dir_all(&link_dir);
        std::fs::create_dir_all(&link_dir).unwrap();
        let link = link_dir.join("checkout");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let manifest = link.join("crates/engine/Cargo.toml");
        let meta = json!({ "packages": [{
            "name": "pathcraft-engine",
            "manifest_path": manifest.to_str().unwrap(),
            "dependencies": [],
            "targets": [],
        }]});
        let pkgs = packages(&meta, &root).unwrap();
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].dir, "crates/engine");
        let _ = std::fs::remove_dir_all(&link_dir);
    }

    /// A small copy of the workspace's shape.
    fn ws() -> Vec<Package> {
        vec![
            pkg("pathcraft-geom", "crates/geom", &[], &[]),
            pkg("pathcraft-nest", "crates/nest", &["pathcraft-geom"], &[]),
            pkg(
                "pathcraft-strategy",
                "crates/strategy",
                &["pathcraft-geom"],
                &[],
            ),
            pkg(
                "pathcraft-oracle",
                "oracle",
                &["pathcraft-geom"],
                &["cancel", "thread_mill"],
            ),
            pkg(
                "pathcraft-engine",
                "crates/engine",
                &["pathcraft-strategy", "pathcraft-oracle", "pathcraft-nest"],
                &[],
            ),
            pkg("pathcraft-mcp", "crates/mcp", &["pathcraft-engine"], &[]),
            pkg(
                "pathcraft-ui-egui",
                "crates/ui-egui",
                &["pathcraft-engine"],
                &[],
            ),
            pkg(
                "pathcraft-cli",
                "apps/pathcraft-cli",
                &["pathcraft-engine", "pathcraft-mcp"],
                &["user_guide"],
            ),
        ]
    }

    fn readers(f: &str) -> BTreeSet<String> {
        let refs: &[(&str, &str)] = &[
            ("corpus", "pathcraft-engine"),
            ("corpus/01-block/", "pathcraft-ui-egui"),
            ("machines", "pathcraft-engine"),
            ("tests/golden/", "pathcraft-engine"),
            ("docs/guide", "pathcraft-cli"),
            ("docs/agent-tutorial.md", "pathcraft-cli"),
        ];
        refs.iter()
            .filter(|(r, _)| covers(r, f))
            .map(|(_, p)| (*p).to_owned())
            .collect()
    }

    fn sel(files: &[&str]) -> Selection {
        let files: Vec<String> = files.iter().map(|s| (*s).to_owned()).collect();
        select(&ws(), &readers, &files)
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    const PARTS: &[(&str, &[&str])] = &[
        ("test-a", &["cancel"]),
        ("test-b", &["thread_mill"]),
        ("test-c", &[]),
    ];

    #[test]
    fn a_strategy_change_selects_it_its_dependents_and_the_golden_gates() {
        let s = sel(&["crates/strategy/src/pocket.rs"]);
        assert_eq!(s.all, None);
        assert_eq!(
            s.packages,
            set(&[
                "pathcraft-strategy",
                "pathcraft-engine",
                "pathcraft-mcp",
                "pathcraft-ui-egui",
                "pathcraft-cli"
            ])
        );
        assert!(s.output && !s.docs_only);
        let j = jobs(&s, &ws(), PARTS, &[]);
        assert!(j["golden"] && j["corpus"] && j["test-c"] && j["checks"]);
        // The oracle's long tests are not the strategy's.
        assert!(!j["test-a"] && !j["test-b"] && !j["deny"]);
    }

    /// A part that runs a share of a library's unit tests is needed when that library is
    /// selected, though none of its integration tests is.
    #[test]
    fn a_part_with_a_share_of_a_librarys_unit_tests_runs_for_that_library() {
        const SHARES: &[(&str, &str, &[&str])] = &[("test-b", "pathcraft-engine", &["m::"])];
        let s = sel(&["crates/engine/src/lib.rs"]);
        assert!(s.packages.contains("pathcraft-engine"));
        let j = jobs(&s, &ws(), PARTS, SHARES);
        assert!(j["test-b"] && j["test-c"] && !j["test-a"]);
        assert!(!jobs(&s, &ws(), PARTS, &[])["test-b"]);
        // A selection without the library leaves the part out.
        let s = sel(&["crates/geom/src/lib.rs"]);
        let s = Selection {
            packages: set(&["pathcraft-geom"]),
            ..s
        };
        assert!(!jobs(&s, &ws(), PARTS, SHARES)["test-b"]);
    }

    #[test]
    fn a_docs_change_selects_nothing_but_the_checks() {
        for files in [
            &["README.md"][..],
            &["ROADMAP.md", "AGENTS.md", "LICENSE-MIT", "NOTICE"],
            &[".claude/settings.json", ".gitignore"],
            &["docs/workflow.md", "docs/roadmap.md"],
        ] {
            let s = sel(files);
            let j = jobs(&s, &ws(), PARTS, &[]);
            assert!(
                s.docs_only && s.packages.is_empty() && !s.output,
                "{files:?}"
            );
            assert_eq!(
                j.iter()
                    .filter(|(_, v)| **v)
                    .map(|(k, _)| k.as_str())
                    .collect::<Vec<_>>(),
                ["checks"],
                "{files:?}"
            );
        }
        // Documentation a test reads selects that test's package.
        for f in ["docs/guide/start.md", "docs/agent-tutorial.md"] {
            let s = sel(&[f]);
            assert_eq!(s.packages, set(&["pathcraft-cli"]), "{f}");
            assert!(!s.docs_only && !s.output, "{f}");
            let j = jobs(&s, &ws(), PARTS, &[]);
            assert!(j["test-c"] && !j["golden"], "{f}");
        }
    }

    #[test]
    fn the_lockfile_and_any_manifest_select_everything() {
        for f in [
            "Cargo.lock",
            "Cargo.toml",
            "crates/geom/Cargo.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "clippy.toml",
            "rustfmt.toml",
            "deny.toml",
        ] {
            let s = sel(&["README.md", f]);
            assert!(s.all.is_some(), "{f}");
            let j = jobs(&s, &ws(), PARTS, &[]);
            assert!(j.values().all(|v| *v), "{f}");
            let v: Value = serde_json::from_str(&to_json(&s, &j)).unwrap();
            assert_eq!(v["packages"], "", "{f}");
            assert_eq!(v["all"], true);
        }
    }

    #[test]
    fn ci_and_xtask_select_everything() {
        for f in [
            ".github/workflows/queue.yml",
            ".github/queue/recreate-merge.sh",
            "xtask/src/main.rs",
            "scripts/x.sh",
            "shell.nix",
        ] {
            assert!(sel(&[f]).all.is_some(), "{f}");
        }
    }

    #[test]
    fn an_unknown_path_selects_everything() {
        for f in [
            "newdir/file.rs",
            "apps/newapp/src/main.rs",
            "Makefile",
            "build.rs",
        ] {
            let s = sel(&["crates/geom/src/lib.rs", f]);
            assert!(s.all.is_some(), "{f}");
        }
    }

    #[test]
    fn hostile_names_and_lists_select_everything() {
        for f in [
            "",
            "/etc/passwd",
            "crates/geom/../../x",
            "crates//geom",
            "crates\\geom",
            "crates/geom/\n",
            "./README.md",
        ] {
            assert!(sel(&[f]).all.is_some(), "{f:?}");
        }
        assert!(sel(&[]).all.is_some());
        let long = "a/".repeat(MAX_PATH);
        assert!(sel(&[long.as_str()]).all.is_some());
        let many: Vec<String> = (0..=MAX_FILES).map(|i| format!("README{i}.md")).collect();
        assert!(select(&ws(), &readers, &many).all.is_some());
    }

    #[test]
    fn a_crate_file_selects_the_deepest_package() {
        let s = sel(&["oracle/tests/cancel.rs"]);
        assert!(s.packages.contains("pathcraft-oracle"));
        let j = jobs(&s, &ws(), PARTS, &[]);
        assert!(j["test-a"] && j["test-b"] && j["test-c"]);
        // A package's Markdown is the package's own (a test may include it).
        assert!(
            sel(&["crates/geom/README.md"])
                .packages
                .contains("pathcraft-geom")
        );
    }

    #[test]
    fn output_data_selects_its_readers_and_the_golden_gates() {
        for f in [
            "corpus/01-block/job.json",
            "machines/x.json",
            "tests/golden/01-block/expected.nc",
        ] {
            let s = sel(&[f]);
            assert!(s.output && s.all.is_none(), "{f}");
            assert!(s.packages.contains("pathcraft-engine"), "{f}");
            let j = jobs(&s, &ws(), PARTS, &[]);
            assert!(j["golden"] && j["corpus"], "{f}");
        }
    }

    #[test]
    fn data_selects_its_readers_and_unread_data_fails_closed() {
        // Data no package reads here: every package's tests (fail closed), no output.
        let s = sel(&["schemas/job.json"]);
        assert_eq!(s.packages.len(), ws().len());
        assert!(!s.output && !s.docs_only && s.all.is_none());
        let j = jobs(&s, &ws(), PARTS, &[]);
        assert!(j["test-a"] && j["test-b"] && j["test-c"] && !j["golden"]);
        // Unread Markdown in a data directory stays documentation.
        assert!(sel(&["docs/roadmap.md"]).docs_only);
        // Read data selects its readers and their dependents.
        let s = sel(&["corpus/07-pocket/job.json"]);
        assert_eq!(
            s.packages,
            set(&[
                "pathcraft-engine",
                "pathcraft-mcp",
                "pathcraft-ui-egui",
                "pathcraft-cli"
            ])
        );
        assert!(s.output);
        // A top-level file under a data name is no data directory.
        assert!(sel(&["corpus"]).all.is_some());
        // Output data earlier in the list does not excuse later unread data.
        let s = sel(&["corpus/01-block/job.json", "fuzz/x/y.bin"]);
        assert_eq!(s.packages.len(), ws().len());
        assert!(s.output);
    }

    #[test]
    fn a_ui_change_does_not_select_the_golden_gates() {
        let s = sel(&["crates/ui-egui/src/lib.rs"]);
        assert_eq!(s.packages, set(&["pathcraft-ui-egui"]));
        let j = jobs(&s, &ws(), PARTS, &[]);
        assert!(!j["golden"] && !j["corpus"] && j["test-c"] && !j["test-a"]);
    }

    #[test]
    fn the_output_packages_are_the_engine_closure_and_the_corpus_runners() {
        assert_eq!(
            output_packages(&ws()),
            set(&[
                "pathcraft-engine",
                "pathcraft-strategy",
                "pathcraft-oracle",
                "pathcraft-nest",
                "pathcraft-geom",
                "pathcraft-cli",
                "pathcraft-mcp"
            ])
        );
        // Cargo takes `pathcraft-nest/nest` only for nest or a direct dependent of it, not for
        // a package that reaches it further down.
        let names = |n: &[&str]| names_feature_of(&ws(), &set(n), "pathcraft-nest");
        assert!(closure(&ws(), "pathcraft-cli").contains("pathcraft-nest"));
        assert!(!names(&["pathcraft-cli"]));
        assert!(names(&["pathcraft-engine"]));
        assert!(names(&["pathcraft-nest"]));
        assert!(!names(&["pathcraft-geom"]));
    }

    #[test]
    fn path_references_are_found_in_string_literals_only() {
        for (text, want) in [
            (
                r#"include_bytes!("../../../corpus/01-block/part.stl")"#,
                &["corpus/01-block/part.stl"][..],
            ),
            (r#"Path::new(m).join("../../corpus")"#, &["corpus"]),
            (r#"root().join("corpus").join(name)"#, &["corpus"]),
            (
                r#"concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus")"#,
                &["corpus"],
            ),
            (
                r#"concat!(env!("CARGO_MANIFEST_DIR"), "/../../machines/a.json")"#,
                &["machines/a.json"],
            ),
            (r#"Path::new("schemas")"#, &["schemas"]),
            (r#"const D: &str = "fuzz"; root.join(D)"#, &["fuzz"]),
            (r#"let g = "tests/golden/x.nc";"#, &["tests/golden/x.nc"]),
            (r#"workspace().join("docs/guide")"#, &["docs/guide"]),
            (r#"format!("docs/guide/{page}:{}", l)"#, &["docs/guide/"]),
            // Another package's files.
            (r#"    "crates/mcp/src","#, &["crates/mcp/src"]),
            (
                r#"workspace().join("apps/pathcraft/src")"#,
                &["apps/pathcraft/src"],
            ),
            (
                r#"#[path = "../../../oracle/tests/common/mod.rs"]"#,
                &["oracle/tests/common/mod.rs"],
            ),
            (
                r#"include_str!("../../../oracle/src/report.rs")"#,
                &["oracle/src/report.rs"],
            ),
            // A directory below another is no top-level reference of it.
            (
                r#"root().join("crates/post/tests/golden/a.nc")"#,
                &["crates/post/tests/golden/a.nc"],
            ),
            (r#"// see corpus/01-block"#, &[]),
            (r#"json!({"docs": e.docs})"#, &[]),
            (r#"let corpus = 3;"#, &[]),
            (r#""corpusx/""#, &[]),
            (r#"label("oracle")"#, &[]),
            (r#""../src/worker.rs""#, &[]),
            // A bare `docs` counts only where it is used as a path.
            (r#"Path::new("docs").join(page)"#, &["docs"]),
            (r#"root.join("docs")"#, &["docs"]),
            (r#"x("docs").join(y)"#, &["docs"]),
            (r#"section("docs")"#, &[]),
        ] {
            assert_eq!(path_refs(text), want, "{text}");
        }
        // Sibling paths resolve against the file's and the package's directory.
        let bases = ["crates/engine/tests", "crates/engine"];
        assert_eq!(
            relative_refs(r#"read("../../mcp/src")"#, &bases),
            ["crates/mcp/src", "mcp/src"]
        );
        assert_eq!(
            relative_refs(r#"include_str!("../src/lib.rs")"#, &bases),
            ["crates/engine/src/lib.rs", "crates/src/lib.rs"]
        );
        assert!(relative_refs(r#""../../../../../x""#, &bases).is_empty());
        assert!(relative_refs(r#"p.join("../..")"#, &bases).is_empty());
        assert!(relative_refs(r#"format!("../{x}")"#, &bases).is_empty());
        assert!(relative_refs(r#"// ../x"#, &bases).is_empty());
        assert!(covers("docs/guide", "docs/guide/start.md"));
        assert!(covers("docs/guide/", "docs/guide/start.md"));
        assert!(covers("docs", "docs/workflow.md"));
        assert!(covers("docs/agent-tutorial.md", "docs/agent-tutorial.md"));
        assert!(!covers("docs/guide", "docs/workflow.md"));
        assert!(!covers(
            "docs/agent-tutorial.md",
            "docs/agent-tutorial.md.bak"
        ));
        assert!(!covers("docs/guide", "docs/guidebook.md"));
    }

    /// D115: verify-corpus (the `corpus` job) checks the committed verify reports, which only
    /// the `golden` job proves current, so every selection runs both or neither.
    #[test]
    fn golden_and_corpus_are_always_selected_together() {
        let changes: &[&[&str]] = &[
            &[],
            &["crates/strategy/src/pocket.rs"],
            &["crates/ui-egui/src/lib.rs"],
            &["corpus/01-block/job.json"],
            &["corpus/01-block/expect.json"],
            &["tests/golden/01-block/expected.verify.json"],
            &["tests/golden/01-block/fluidnc/expected.nc"],
            &["machines/generic-grbl-300x300.json"],
            &["oracle/src/lib.rs"],
            &["apps/pathcraft-cli/src/main.rs"],
            &["xtask/src/main.rs"],
            &["docs/oracle.md"],
            &["README.md"],
            &["Cargo.lock"],
            &[".github/workflows/queue.yml"],
            &["corpus"],
        ];
        let mut seen = BTreeSet::new();
        for files in changes {
            let s = sel(files);
            let j = jobs(&s, &ws(), PARTS, &[]);
            assert_eq!(j["golden"], j["corpus"], "{files:?}");
            seen.insert(j["golden"]);
        }
        // Both cases occur, so the check is not vacuous.
        assert_eq!(seen, BTreeSet::from([false, true]));
        let mut all = sel(&[]);
        all.all = Some("everything".to_owned());
        let j = jobs(&all, &ws(), PARTS, &[]);
        assert!(j["golden"] && j["corpus"]);
    }

    #[test]
    fn the_report_reads_the_selection_back_strictly() {
        let s = sel(&["crates/ui-egui/src/lib.rs"]);
        let j = jobs(&s, &ws(), PARTS, &[]);
        let v: Value = serde_json::from_str(&to_json(&s, &j)).unwrap();
        let keys = [
            "checks", "test-a", "test-b", "test-c", "golden", "corpus", "deny",
        ];
        let n = needed_from_json(&v, &keys).unwrap();
        assert_eq!(n.jobs, j);
        assert!(!n.all);
        assert_eq!(n.packages, s.packages);
        assert!(needed_from_json(&v, &keys[..6]).is_err());
        for (key, bad) in [
            ("jobs", json!({"checks": "no"})),
            ("all", json!("yes")),
            ("packages", json!(3)),
            ("packages", json!("a,b;rm")),
        ] {
            let mut b = v.clone();
            b[key] = bad;
            assert!(needed_from_json(&b, &keys).is_err(), "{key}");
        }
        assert!(needed_from_json(&json!({}), &keys).is_err());
        assert!(needed_from_json(&json!(null), &keys).is_err());
    }
}
