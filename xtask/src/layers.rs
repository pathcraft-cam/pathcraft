//! `cargo xtask layers`: the crate layer rules of architecture §2.
//!
//! Every workspace crate declares `[package.metadata.pathcraft] layer = N` (`"dev"` for tools such
//! as xtask, which the rules exempt). The check fails when
//! - a normal or build dependency points to a workspace crate of equal or higher layer, to a dev
//!   tool, or outside the crate's `allow` list (crates named in `allow` may share its layer,
//!   as geom does for the other L0 crates);
//! - a crate under `crates/` is not in L0–L6, or a crate under `apps/` is not L7;
//! - an L0–L5 crate (or one with an `allow` list, such as the oracle) reaches a native-only crate
//!   through normal or build dependencies (architecture §11);
//! - an L4½ crate (the oracle and the verification reference, which judge the generators'
//!   output) has no `allow` list, or its list names a generator crate ([`GENERATORS`]);
//! - with the features the gates turn on (`GATED_FEATURES` in main.rs), a crate allowed in
//!   [`FEATURE_ALLOWANCES`] reaches, through its edges into that feature's optional dependencies,
//!   a native-only crate the allowance does not list; those edges are left out of the walk above;
//! - a feature named in a crate's `native_features` (a native-only feature; none at present,
//!   architecture §11) is on by default, enables a dependency that is not optional, or is
//!   enabled by a portable crate's feature that is not native itself; the native-only walk does
//!   not follow the optional dependencies such a feature enables, because the wasm build never
//!   turns it on (`cargo xtask wasm-check` builds without it);
//! - a crate whose metadata lists `deny_calls` calls one of those methods (a source grep),
//!   except in the files its `allow_calls` names for that method; an `allow_calls` entry for a
//!   missing file or a method not in `deny_calls` is an error too;
//! - a crate's licence is not `MIT OR Apache-2.0`, or its root source file lacks the lint header
//!   (AGENTS.md rules 3 and 5).

use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

/// Crates that L0–L5 and the oracle must not depend on, directly or transitively
/// (architecture §11: native-only crates, no C build dependencies, no `getrandom`).
pub const NATIVE_ONLY: &[&str] = &[
    "tokio",
    "wgpu",
    "eframe",
    "egui",
    "winit",
    "rfd",
    "clap",
    "serialport",
    "cc",
    "bindgen",
    "getrandom",
    // The clock and the JavaScript host on wasm32-unknown-unknown (§11: no wall-clock time).
    "web-time",
    "wasm-bindgen",
    "js-sys",
];

/// Native-only crates that one feature of one portable crate may reach, by the owner's decision.
/// Narrow on purpose: only paths that start at the crate's edges into that feature's optional
/// dependencies may reach them; every other path, the crate's own other dependencies included,
/// is checked against [`NATIVE_ONLY`] as usual, and below the feature only the listed crates are
/// allowed.
pub struct FeatureAllowance {
    pub krate: &'static str,
    pub feature: &'static str,
    pub allow: &'static [&'static str],
}

pub const FEATURE_ALLOWANCES: &[FeatureAllowance] = &[
    // Owner, 2026-11-23 ("Allow for nest"; architecture §11): sparrow links getrandom but never
    // calls it (its generator is seeded from the job), and jagua-rs reads the clock only to stamp
    // solutions (web-time, with wasm-bindgen and js-sys, in the browser). Nesting runs natively
    // and in the browser; a count budget bounds the search and G-code comes from the placements
    // stored in the job.
    FeatureAllowance {
        krate: "pathcraft-nest",
        feature: "nest",
        allow: &["getrandom", "web-time", "wasm-bindgen", "js-sys"],
    },
];

/// The crates that generate toolpaths and programs. The L4½ crates judge their output and may
/// never depend on them (docs/oracle.md, the oracle's independence; D36).
pub const GENERATORS: &[&str] = &["pathcraft-strategy", "pathcraft-linking", "pathcraft-post"];

/// The layer of the oracle and the verification reference.
pub const JUDGE_LAYER: f64 = 4.5;

/// The highest layer that must build for wasm32 and stay free of native-only crates.
pub const MAX_PORTABLE_LAYER: f64 = 5.0;

pub const LICENSE: &str = "MIT OR Apache-2.0";

/// Every crate root carries these (AGENTS.md rule 3).
pub const REQUIRED_LINTS: &[&str] = &[
    "clippy::unwrap_used",
    "clippy::expect_used",
    "clippy::panic",
    "clippy::unreachable",
    "clippy::todo",
    "clippy::unimplemented",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    Num(f64),
    Dev,
}

#[derive(Debug, Clone)]
pub struct Crate {
    pub id: String,
    pub name: String,
    pub manifest_dir: PathBuf,
    pub layer: Option<Layer>,
    pub allow: Option<Vec<String>>,
    pub deny_calls: Vec<String>,
    /// Per source file (relative to the manifest directory), the denied methods it may call.
    pub allow_calls: BTreeMap<String, Vec<String>>,
    pub license: Option<String>,
    /// Features that only native builds turn on (`native_features` in the metadata).
    pub native_features: Vec<String>,
    /// The crate's features, as `cargo metadata` lists them.
    pub features: BTreeMap<String, Vec<String>>,
    /// Names of its optional normal dependencies.
    pub optional_deps: BTreeSet<String>,
    /// Source files of the crate's lib and bin targets.
    pub roots: Vec<PathBuf>,
    /// Names of normal and build dependencies (as published, not renamed).
    pub deps: Vec<String>,
}

impl Crate {
    /// The features `feature` turns on, itself included (its own features, transitively).
    fn feature_closure(&self, feature: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut todo = vec![feature.to_owned()];
        while let Some(f) = todo.pop() {
            if !out.insert(f.clone()) {
                continue;
            }
            for e in self.features.get(&f).into_iter().flatten() {
                if self.features.contains_key(e) {
                    todo.push(e.clone());
                }
            }
        }
        out
    }

    /// The optional dependencies the native features turn on.
    pub fn native_deps(&self) -> BTreeSet<String> {
        self.native_features
            .iter()
            .flat_map(|f| self.feature_deps(f))
            .collect()
    }

    /// The optional dependencies `feature` turns on (`dep:x`, `x`, `x/f`, `x?/f`).
    pub fn feature_deps(&self, feature: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for g in self.feature_closure(feature) {
            for e in self.features.get(&g).into_iter().flatten() {
                let name = e.strip_prefix("dep:").unwrap_or(e);
                let name = name.split('/').next().unwrap_or(name).trim_end_matches('?');
                if self.optional_deps.contains(name) {
                    out.insert(name.to_owned());
                }
            }
        }
        out
    }

    /// L0–L5 crates and allow-listed crates (the oracle) must stay portable (architecture §11).
    pub fn is_portable(&self) -> bool {
        match self.layer {
            Some(Layer::Num(n)) => n <= MAX_PORTABLE_LAYER || self.allow.is_some(),
            _ => false,
        }
    }
}

fn str_list(v: Option<&Value>) -> Option<Vec<String>> {
    v.and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

/// Reads the workspace crates out of `cargo metadata --format-version 1` output.
pub fn workspace_crates(meta: &Value) -> Result<Vec<Crate>, String> {
    let members: BTreeSet<&str> = meta
        .get("workspace_members")
        .and_then(Value::as_array)
        .ok_or("cargo metadata: no workspace_members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let packages = meta
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("cargo metadata: no packages")?;
    let mut out = Vec::new();
    for p in packages {
        let id = p.get("id").and_then(Value::as_str).unwrap_or_default();
        if !members.contains(id) {
            continue;
        }
        let name = p.get("name").and_then(Value::as_str).unwrap_or_default();
        let manifest = p
            .get("manifest_path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let manifest_dir = Path::new(manifest)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let pc = p.get("metadata").and_then(|m| m.get("pathcraft"));
        let layer = match pc.and_then(|m| m.get("layer")) {
            Some(Value::String(s)) if s == "dev" => Some(Layer::Dev),
            Some(v) => v.as_f64().map(Layer::Num),
            None => None,
        };
        let roots = p
            .get("targets")
            .and_then(Value::as_array)
            .map(|ts| {
                ts.iter()
                    .filter(|t| {
                        t.get("kind").and_then(Value::as_array).is_some_and(|k| {
                            k.iter().any(|k| matches!(k.as_str(), Some("lib" | "bin")))
                        })
                    })
                    .filter_map(|t| t.get("src_path").and_then(Value::as_str))
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default();
        let deps = p
            .get("dependencies")
            .and_then(Value::as_array)
            .map(|ds| {
                ds.iter()
                    .filter(|d| matches!(d.get("kind"), None | Some(Value::Null)) || is_build(d))
                    .filter_map(|d| d.get("name").and_then(Value::as_str))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        out.push(Crate {
            id: id.to_owned(),
            name: name.to_owned(),
            manifest_dir,
            layer,
            allow: str_list(pc.and_then(|m| m.get("allow"))),
            deny_calls: str_list(pc.and_then(|m| m.get("deny_calls"))).unwrap_or_default(),
            allow_calls: pc
                .and_then(|m| m.get("allow_calls"))
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .map(|(f, v)| (f.clone(), str_list(Some(v)).unwrap_or_default()))
                        .collect()
                })
                .unwrap_or_default(),
            license: p.get("license").and_then(Value::as_str).map(str::to_owned),
            native_features: str_list(pc.and_then(|m| m.get("native_features")))
                .unwrap_or_default(),
            features: p
                .get("features")
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .map(|(f, v)| (f.clone(), str_list(Some(v)).unwrap_or_default()))
                        .collect()
                })
                .unwrap_or_default(),
            optional_deps: p
                .get("dependencies")
                .and_then(Value::as_array)
                .map(|ds| {
                    ds.iter()
                        .filter(|d| d.get("optional").and_then(Value::as_bool) == Some(true))
                        .filter_map(|d| d.get("name").and_then(Value::as_str))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            roots,
            deps,
        });
    }
    Ok(out)
}

fn is_build(d: &Value) -> bool {
    d.get("kind").and_then(Value::as_str) == Some("build")
}

fn layer_str(l: &Option<Layer>) -> String {
    match l {
        Some(Layer::Num(n)) => format!("L{n}"),
        Some(Layer::Dev) => "dev".to_owned(),
        None => "no layer".to_owned(),
    }
}

/// Checks the dependency rules on the metadata alone (no file access).
pub fn check_graph(meta: &Value, workspace_root: &Path) -> Result<Vec<String>, String> {
    let crates = workspace_crates(meta)?;
    let by_name: BTreeMap<&str, &Crate> = crates.iter().map(|c| (c.name.as_str(), c)).collect();
    let mut errs = Vec::new();

    for c in &crates {
        let Some(layer) = &c.layer else {
            errs.push(format!(
                "{}: no `[package.metadata.pathcraft] layer`; every workspace crate declares one",
                c.name
            ));
            continue;
        };
        let rel = c
            .manifest_dir
            .strip_prefix(workspace_root)
            .unwrap_or(&c.manifest_dir);
        match (
            rel.components().next().and_then(|s| s.as_os_str().to_str()),
            layer,
        ) {
            (Some("apps"), l) if *l != Layer::Num(7.0) => errs.push(format!(
                "{}: crates in apps/ are L7, this one is {}",
                c.name,
                layer_str(&c.layer)
            )),
            (Some("crates"), Layer::Num(n)) if !(0.0..=6.0).contains(n) => errs.push(format!(
                "{}: crates in crates/ are L0–L6, this one is L{n}",
                c.name
            )),
            (Some("crates"), Layer::Dev) => {
                errs.push(format!("{}: crates in crates/ cannot be dev tools", c.name))
            }
            _ => {}
        }
        let Layer::Num(own) = layer else { continue };
        if *own == JUDGE_LAYER {
            match &c.allow {
                None => errs.push(format!(
                    "{}: L4½ crates judge the generators' output and declare an `allow` list",
                    c.name
                )),
                Some(allow) => {
                    for g in allow.iter().filter(|a| GENERATORS.contains(&a.as_str())) {
                        errs.push(format!(
                            "{}: an L4½ crate may not allow the generator crate {g}",
                            c.name
                        ));
                    }
                }
            }
        }
        for dep in &c.deps {
            let Some(d) = by_name.get(dep.as_str()) else {
                continue; // third-party: covered by the native-only and deny checks
            };
            if let Some(allow) = &c.allow
                && !allow.iter().any(|a| a == dep)
            {
                errs.push(format!(
                    "{} ({}) depends on {dep}, which is not in its allow-list {allow:?}",
                    c.name,
                    layer_str(&c.layer)
                ));
                continue;
            }
            let listed = c.allow.as_ref().is_some_and(|a| a.contains(dep));
            match &d.layer {
                Some(Layer::Num(n)) if *n < *own || (*n == *own && listed) => {}
                other => errs.push(format!(
                    "{} ({}) depends on {dep} ({}); a crate may depend only on lower layers, or on its own layer through `allow`",
                    c.name,
                    layer_str(&c.layer),
                    layer_str(other)
                )),
            }
        }
    }

    errs.extend(check_native_features(&crates));
    errs.extend(check_native_only(meta, &crates)?);
    Ok(errs)
}

/// The `native_features` rules (see the module documentation).
fn check_native_features(crates: &[Crate]) -> Vec<String> {
    let by_name: BTreeMap<&str, &Crate> = crates.iter().map(|c| (c.name.as_str(), c)).collect();
    let mut errs = Vec::new();
    for c in crates {
        let default = c.feature_closure("default");
        for f in &c.native_features {
            if !c.features.contains_key(f) {
                errs.push(format!(
                    "{}: native_features names `{f}`, which is not a feature",
                    c.name
                ));
            }
            if default.contains(f) {
                errs.push(format!(
                    "{}: the native-only feature `{f}` is on by default",
                    c.name
                ));
            }
            for g in c.feature_closure(f) {
                for e in c.features.get(&g).into_iter().flatten() {
                    if let Some(d) = e.strip_prefix("dep:")
                        && !c.optional_deps.contains(d)
                    {
                        errs.push(format!(
                            "{}: the native-only feature `{f}` enables `{d}`, which is not optional",
                            c.name
                        ));
                    }
                }
            }
        }
        if !c.is_portable() {
            continue;
        }
        for (f, entries) in &c.features {
            for e in entries {
                let Some((dep, g)) = e.split_once('/') else {
                    continue;
                };
                let dep = dep.trim_end_matches('?');
                let native = by_name
                    .get(dep)
                    .is_some_and(|d| d.native_features.iter().any(|n| n == g));
                if native && !c.native_features.contains(f) {
                    errs.push(format!(
                        "{}: feature `{f}` turns on the native-only `{dep}/{g}`; list `{f}` in native_features",
                        c.name
                    ));
                }
            }
        }
    }
    errs
}

/// Walks the resolved graph (normal and build edges) from every portable crate. The edges of a
/// [`FEATURE_ALLOWANCES`] crate into its feature's optional dependencies are cut from that walk
/// and walked apart, where only the allowance's crates may be reached.
fn check_native_only(meta: &Value, crates: &[Crate]) -> Result<Vec<String>, String> {
    let names: BTreeMap<&str, &str> = meta
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("cargo metadata: no packages")?
        .iter()
        .filter_map(|p| Some((p.get("id")?.as_str()?, p.get("name")?.as_str()?)))
        .collect();
    let mut edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let nodes = meta
        .get("resolve")
        .and_then(|r| r.get("nodes"))
        .and_then(Value::as_array)
        .ok_or("cargo metadata: no resolve graph (run without --no-deps)")?;
    for n in nodes {
        let Some(id) = n.get("id").and_then(Value::as_str) else {
            continue;
        };
        let deps = n
            .get("deps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        let next = deps
            .filter(|d| {
                d.get("dep_kinds")
                    .and_then(Value::as_array)
                    .is_some_and(|ks| {
                        ks.iter().any(|k| {
                            matches!(k.get("kind"), None | Some(Value::Null)) || is_build(k)
                        })
                    })
            })
            .filter_map(|d| d.get("pkg").and_then(Value::as_str))
            .collect();
        edges.insert(id, next);
    }

    // Edges into the optional dependencies of native-only features are not followed; edges into
    // those of an allowed feature are followed apart, below.
    let mut skip: BTreeMap<&str, BTreeSet<String>> = crates
        .iter()
        .map(|c| (c.id.as_str(), c.native_deps()))
        .collect();
    let mut allowed_starts: Vec<(&Crate, &FeatureAllowance, Vec<&str>)> = Vec::new();
    for a in FEATURE_ALLOWANCES {
        let Some(c) = crates.iter().find(|c| c.name == a.krate) else {
            continue;
        };
        let gated = c.feature_deps(a.feature);
        let starts = edges
            .get(c.id.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|n| gated.contains(names.get(n).copied().unwrap_or(n)))
            .collect();
        skip.entry(c.id.as_str()).or_default().extend(gated);
        allowed_starts.push((c, a, starts));
    }

    let mut errs = Vec::new();
    for c in crates.iter().filter(|c| c.is_portable()) {
        let found = walk(&[c.id.as_str()], false, &edges, &names, &skip, &[]);
        for (name, path) in found {
            errs.push(format!(
                "{} ({}) reaches the native-only crate {name}: {}",
                c.name,
                layer_str(&c.layer),
                path.join(" -> ")
            ));
        }
    }
    for (c, a, starts) in allowed_starts {
        for (name, path) in walk(&starts, true, &edges, &names, &skip, a.allow) {
            errs.push(format!(
                "{} ({}) reaches the native-only crate {name} through its feature `{}`, which \
                 allows only {:?}: {} -> {}",
                c.name,
                layer_str(&c.layer),
                a.feature,
                a.allow,
                c.name,
                path.join(" -> ")
            ));
        }
    }
    Ok(errs)
}

/// Breadth-first from `starts`: each native-only crate not in `allowed` that is reached, with the
/// path to it (crates are not walked below a native-only crate, allowed or not). The starts
/// themselves are checked only with `check_starts`.
fn walk<'a>(
    starts: &[&'a str],
    check_starts: bool,
    edges: &BTreeMap<&'a str, Vec<&'a str>>,
    names: &BTreeMap<&'a str, &'a str>,
    skip: &BTreeMap<&str, BTreeSet<String>>,
    allowed: &[&str],
) -> Vec<(&'a str, Vec<&'a str>)> {
    let name_of = |id: &'a str| names.get(id).copied().unwrap_or(id);
    let mut found = Vec::new();
    let mut parent: BTreeMap<&str, &str> = BTreeMap::new();
    let mut queue: std::collections::VecDeque<&str> = starts.iter().copied().collect();
    let mut seen: BTreeSet<&str> = starts.iter().copied().collect();
    let roots: BTreeSet<&str> = if check_starts {
        BTreeSet::new()
    } else {
        seen.clone()
    };
    while let Some(id) = queue.pop_front() {
        let name = name_of(id);
        if !roots.contains(id) && NATIVE_ONLY.contains(&name) {
            if !allowed.contains(&name) {
                let mut path = vec![name];
                let mut at = id;
                while let Some(p) = parent.get(at) {
                    path.push(name_of(p));
                    at = p;
                }
                path.reverse();
                found.push((name, path));
            }
            continue;
        }
        let skipped = skip.get(id);
        for next in edges.get(id).into_iter().flatten() {
            if skipped.is_some_and(|s| s.contains(name_of(next))) {
                continue;
            }
            if seen.insert(next) {
                parent.insert(next, id);
                queue.push_back(next);
            }
        }
    }
    found
}

/// Checks licence fields, lint headers and `deny_calls` (reads source files).
pub fn check_sources(crates: &[Crate]) -> Vec<String> {
    let mut errs = Vec::new();
    for c in crates {
        if c.license.as_deref() != Some(LICENSE) {
            errs.push(format!(
                "{}: license is {:?}, must be {LICENSE:?}",
                c.name,
                c.license.as_deref().unwrap_or("missing")
            ));
        }
        for root in &c.roots {
            match std::fs::read_to_string(root) {
                Ok(src) => errs.extend(check_header(&c.name, root, &src)),
                Err(e) => errs.push(format!("{}: cannot read {}: {e}", c.name, root.display())),
            }
        }
        if !c.deny_calls.is_empty() {
            let mut files = Vec::new();
            collect_rs(&c.manifest_dir.join("src"), &mut files);
            for f in files {
                let Ok(src) = std::fs::read_to_string(&f) else {
                    errs.push(format!("{}: cannot read {}", c.name, f.display()));
                    continue;
                };
                let rel = f
                    .strip_prefix(&c.manifest_dir)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let deny = denied_in(&c.deny_calls, &c.allow_calls, &rel);
                errs.extend(check_calls(&c.name, &f, &src, &deny));
            }
        }
        errs.extend(check_allow_calls(c));
    }
    errs
}

pub fn check_header(name: &str, path: &Path, src: &str) -> Vec<String> {
    let mut errs = Vec::new();
    if !src.contains("#![forbid(unsafe_code)]") {
        errs.push(format!(
            "{name}: {} lacks #![forbid(unsafe_code)]",
            path.display()
        ));
    }
    let deny = src.find("#![deny(").and_then(|start| {
        let rest = src.get(start..)?;
        rest.find(')').and_then(|end| rest.get(..end))
    });
    let missing: Vec<&str> = REQUIRED_LINTS
        .iter()
        .copied()
        .filter(|l| !deny.is_some_and(|d| d.contains(l)))
        .collect();
    if !missing.is_empty() {
        errs.push(format!(
            "{name}: {} lacks {} in its #![deny(...)] header",
            path.display(),
            missing.join(", ")
        ));
    }
    errs
}

/// The denied methods a file (`rel`, relative to the manifest directory) must not call.
pub fn denied_in(deny: &[String], allow: &BTreeMap<String, Vec<String>>, rel: &str) -> Vec<String> {
    let allowed = allow.get(rel).map(Vec::as_slice).unwrap_or_default();
    deny.iter()
        .filter(|m| !allowed.contains(m))
        .cloned()
        .collect()
}

/// Every `allow_calls` entry names an existing source file and methods on `deny_calls`, so an
/// exception cannot outlive its file or widen the deny-list.
pub fn check_allow_calls(c: &Crate) -> Vec<String> {
    let mut errs = Vec::new();
    for (file, methods) in &c.allow_calls {
        if !c.manifest_dir.join(file).is_file() {
            errs.push(format!(
                "{}: allow_calls names {file}, which does not exist",
                c.name
            ));
        }
        for m in methods {
            if !c.deny_calls.contains(m) {
                errs.push(format!(
                    "{}: allow_calls lets {file} call `{m}`, which is not on deny_calls",
                    c.name
                ));
            }
        }
    }
    errs
}

/// A crude grep for calls of denied methods (`.name(` or `::name(`), skipping line comments.
pub fn check_calls(name: &str, path: &Path, src: &str, deny: &[String]) -> Vec<String> {
    let mut errs = Vec::new();
    for (i, line) in src.lines().enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        for m in deny {
            if code.contains(&format!(".{m}(")) || code.contains(&format!("::{m}(")) {
                errs.push(format!(
                    "{name}: {}:{}: calls `{m}`, which this crate must not use (deny_calls)",
                    path.display(),
                    i + 1
                ));
            }
        }
    }
    errs
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

pub fn run(meta: &Value, workspace_root: &Path) -> Result<(), String> {
    let mut errs = check_graph(meta, workspace_root)?;
    errs.extend(check_sources(&workspace_crates(meta)?));
    if errs.is_empty() {
        let n = workspace_crates(meta)?.len();
        println!("layers: {n} workspace crates, all rules hold");
        Ok(())
    } else {
        Err(format!(
            "layers: {} violation(s)\n  {}",
            errs.len(),
            errs.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A fake workspace crate: (name, layer, allow, normal deps, manifest dir).
    type Fake<'a> = (&'a str, Value, Option<Vec<&'a str>>, Vec<&'a str>, &'a str);

    /// A fake `cargo metadata` document; `extra` are third-party crates with their deps.
    fn meta(crates: &[Fake], extra: &[(&str, Vec<&str>)]) -> Value {
        let id = |n: &str| format!("{n} 0.0.0");
        let mut packages = Vec::new();
        let mut nodes = Vec::new();
        for (name, layer, allow, deps, dir) in crates {
            let mut pc = json!({ "layer": layer });
            if let Some(a) = allow {
                pc["allow"] = json!(a);
            }
            packages.push(json!({
                "id": id(name), "name": name, "license": LICENSE,
                "manifest_path": format!("/ws/{dir}/Cargo.toml"),
                "metadata": { "pathcraft": pc },
                "targets": [],
                "dependencies": deps.iter().map(|d| json!({"name": d, "kind": null})).collect::<Vec<_>>(),
            }));
            nodes.push(json!({
                "id": id(name),
                "deps": deps.iter().map(|d| json!({"pkg": id(d), "dep_kinds": [{"kind": null}]})).collect::<Vec<_>>(),
            }));
        }
        for (name, deps) in extra {
            packages.push(json!({"id": id(name), "name": name, "dependencies": []}));
            nodes.push(json!({
                "id": id(name),
                "deps": deps.iter().map(|d| json!({"pkg": id(d), "dep_kinds": [{"kind": null}]})).collect::<Vec<_>>(),
            }));
        }
        json!({
            "workspace_members": crates.iter().map(|c| id(c.0)).collect::<Vec<_>>(),
            "packages": packages,
            "resolve": { "nodes": nodes },
        })
    }

    fn errors(m: &Value) -> Vec<String> {
        check_graph(m, Path::new("/ws")).unwrap()
    }

    #[test]
    fn a_clean_graph_passes() {
        let m = meta(
            &[
                ("pathcraft-geom", json!(0), None, vec![], "crates/geom"),
                (
                    "pathcraft-mesh",
                    json!(0),
                    Some(vec!["pathcraft-geom"]),
                    vec!["pathcraft-geom"],
                    "crates/mesh",
                ),
                (
                    "pathcraft-gcode",
                    json!(4),
                    Some(vec!["pathcraft-geom"]),
                    vec!["pathcraft-geom"],
                    "crates/gcode",
                ),
                (
                    "pathcraft-oracle",
                    json!(4.5),
                    Some(vec!["pathcraft-geom", "pathcraft-gcode"]),
                    vec!["pathcraft-gcode"],
                    "oracle",
                ),
                (
                    "pathcraft-cli",
                    json!(7),
                    None,
                    vec!["pathcraft-geom", "clap"],
                    "apps/pathcraft-cli",
                ),
                ("xtask", json!("dev"), None, vec![], "xtask"),
            ],
            &[("clap", vec![])],
        );
        assert_eq!(errors(&m), Vec::<String>::new());
    }

    /// D36: the judges (oracle, verification reference) share no code with the generators.
    #[test]
    fn l4_5_crates_need_an_allow_list_without_generators() {
        let m = meta(
            &[
                ("pathcraft-geom", json!(0), None, vec![], "crates/geom"),
                (
                    "pathcraft-strategy",
                    json!(2),
                    None,
                    vec!["pathcraft-geom"],
                    "crates/strategy",
                ),
                (
                    "pathcraft-reference",
                    json!(4.5),
                    Some(vec!["pathcraft-geom", "pathcraft-strategy"]),
                    vec!["pathcraft-strategy"],
                    "crates/reference",
                ),
                (
                    "pathcraft-oracle",
                    json!(4.5),
                    None,
                    vec!["pathcraft-geom"],
                    "oracle",
                ),
            ],
            &[],
        );
        let e = errors(&m);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(
            e.iter()
                .any(|x| x.contains("pathcraft-reference: an L4½ crate may not allow the generator crate pathcraft-strategy")),
            "{e:?}"
        );
        assert!(
            e.iter()
                .any(|x| x.contains("pathcraft-oracle: L4½ crates judge")),
            "{e:?}"
        );
    }

    /// The M0 exit criterion: a deliberately bad dependency is rejected.
    #[test]
    fn rejects_a_dependency_on_a_higher_layer() {
        let m = meta(
            &[
                (
                    "pathcraft-geom",
                    json!(0),
                    None,
                    vec!["pathcraft-engine"],
                    "crates/geom",
                ),
                ("pathcraft-engine", json!(5), None, vec![], "crates/engine"),
            ],
            &[],
        );
        let e = errors(&m);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(
            e[0].contains("pathcraft-geom (L0) depends on pathcraft-engine (L5)"),
            "{e:?}"
        );
    }

    #[test]
    fn rejects_a_dependency_on_the_same_layer() {
        let m = meta(
            &[
                (
                    "pathcraft-mesh",
                    json!(0),
                    None,
                    vec!["pathcraft-geom"],
                    "crates/mesh",
                ),
                ("pathcraft-geom", json!(0), None, vec![], "crates/geom"),
            ],
            &[],
        );
        assert_eq!(errors(&m).len(), 1);
    }

    #[test]
    fn same_layer_needs_the_allow_list() {
        let geom = ("pathcraft-geom", json!(0), None, vec![], "crates/geom");
        let tool = |allow| {
            (
                "pathcraft-tool",
                json!(0),
                allow,
                vec!["pathcraft-geom"],
                "crates/tool",
            )
        };
        assert_eq!(
            errors(&meta(
                &[geom.clone(), tool(Some(vec!["pathcraft-geom"]))],
                &[]
            )),
            Vec::<String>::new()
        );
        assert_eq!(errors(&meta(&[geom, tool(None)], &[])).len(), 1);
    }

    #[test]
    fn rejects_a_dependency_outside_the_allow_list() {
        let m = meta(
            &[
                ("pathcraft-mesh", json!(0), None, vec![], "crates/mesh"),
                (
                    "pathcraft-gcode",
                    json!(4),
                    Some(vec!["pathcraft-geom"]),
                    vec!["pathcraft-mesh"],
                    "crates/gcode",
                ),
            ],
            &[],
        );
        let e = errors(&m);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("not in its allow-list"), "{e:?}");
    }

    #[test]
    fn rejects_a_transitive_native_only_crate_below_l6() {
        let m = meta(
            &[(
                "pathcraft-engine",
                json!(5),
                None,
                vec!["helper"],
                "crates/engine",
            )],
            &[("helper", vec!["tokio"]), ("tokio", vec![])],
        );
        let e = errors(&m);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(
            e[0].contains("pathcraft-engine -> helper -> tokio"),
            "{e:?}"
        );
    }

    #[test]
    fn native_only_crates_are_fine_in_l6_and_l7() {
        let m = meta(
            &[(
                "pathcraft-ui-egui",
                json!(6),
                None,
                vec!["eframe"],
                "crates/ui-egui",
            )],
            &[("eframe", vec![])],
        );
        assert_eq!(errors(&m), Vec::<String>::new());
    }

    #[test]
    fn rejects_missing_layers_and_misplaced_crates() {
        let m = meta(
            &[
                (
                    "pathcraft-app",
                    json!(5),
                    None,
                    vec![],
                    "apps/pathcraft-app",
                ),
                ("pathcraft-x", json!(7), None, vec![], "crates/x"),
                ("pathcraft-dev", json!("dev"), None, vec![], "crates/dev"),
            ],
            &[],
        );
        let mut m = m;
        m["packages"][0]["metadata"] = json!({});
        let e = errors(&m);
        assert_eq!(e.len(), 3, "{e:?}");
        assert!(
            e[0].contains("no `[package.metadata.pathcraft] layer`"),
            "{e:?}"
        );
    }

    #[test]
    fn header_check_finds_missing_lints() {
        let ok = "#![forbid(unsafe_code)]\n#![deny(\n clippy::unwrap_used,\n clippy::expect_used,\n clippy::panic,\n clippy::unreachable,\n clippy::todo,\n clippy::unimplemented\n)]\n";
        assert!(check_header("c", Path::new("lib.rs"), ok).is_empty());
        let bad = "#![deny(clippy::unwrap_used)]\nfn f() { let _ = clippy::panic; }";
        let e = check_header("c", Path::new("lib.rs"), bad);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[1].contains("clippy::expect_used"), "{e:?}");
        assert!(!e[1].contains("clippy::unwrap_used"), "{e:?}");
    }

    #[test]
    fn allow_calls_lifts_a_denied_method_for_its_file_only() {
        let deny = vec!["offset".to_owned(), "profile".to_owned()];
        let allow = BTreeMap::from([("src/tabs.rs".to_owned(), vec!["offset".to_owned()])]);
        assert_eq!(denied_in(&deny, &allow, "src/tabs.rs"), vec!["profile"]);
        assert_eq!(denied_in(&deny, &allow, "src/lib.rs"), deny);
        let src = "let g = r.offset(d, l);";
        assert!(
            check_calls(
                "r",
                Path::new("src/tabs.rs"),
                src,
                &denied_in(&deny, &allow, "src/tabs.rs")
            )
            .is_empty()
        );
        assert_eq!(
            check_calls(
                "r",
                Path::new("src/lib.rs"),
                src,
                &denied_in(&deny, &allow, "src/lib.rs")
            )
            .len(),
            1
        );

        let c = Crate {
            id: String::new(),
            name: "r".to_owned(),
            manifest_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            layer: None,
            allow: None,
            deny_calls: deny.clone(),
            allow_calls: BTreeMap::from([
                ("src/layers.rs".to_owned(), vec!["offset".to_owned()]),
                ("src/missing.rs".to_owned(), vec!["offset".to_owned()]),
                ("src/main.rs".to_owned(), vec!["unwrap".to_owned()]),
            ]),
            license: None,
            native_features: vec![],
            features: BTreeMap::new(),
            optional_deps: BTreeSet::new(),
            roots: vec![],
            deps: vec![],
        };
        let e = check_allow_calls(&c);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(
            e[0].contains("src/main.rs") && e[0].contains("not on deny_calls"),
            "{e:?}"
        );
        assert!(e[1].contains("src/missing.rs"), "{e:?}");
    }

    #[test]
    fn call_grep_finds_denied_methods_outside_comments() {
        let src = "let p = cutter.profile(r);\n// cutter.profile(r) in a comment\nkin::fk(c, j);\nlet profile = 1;";
        let e = check_calls(
            "o",
            Path::new("a.rs"),
            src,
            &["profile".to_owned(), "fk".to_owned()],
        );
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].contains("a.rs:1"), "{e:?}");
        assert!(e[1].contains("a.rs:3"), "{e:?}");
    }

    /// Gives a fake package features, optional dependencies and `native_features`.
    fn with_features(
        m: &mut Value,
        name: &str,
        features: Value,
        optional: &[&str],
        native: &[&str],
    ) {
        let packages = m["packages"].as_array_mut().unwrap();
        let p = packages.iter_mut().find(|p| p["name"] == name).unwrap();
        p["features"] = features;
        p["metadata"]["pathcraft"]["native_features"] = json!(native);
        for d in p["dependencies"].as_array_mut().unwrap() {
            if optional.contains(&d["name"].as_str().unwrap()) {
                d["optional"] = json!(true);
            }
        }
    }

    fn step_workspace() -> Value {
        meta(
            &[
                (
                    "pathcraft-import",
                    json!(1),
                    None,
                    vec!["truck"],
                    "crates/import",
                ),
                (
                    "pathcraft-engine",
                    json!(5),
                    None,
                    vec!["pathcraft-import"],
                    "crates/engine",
                ),
            ],
            &[("truck", vec!["getrandom"]), ("getrandom", vec![])],
        )
    }

    /// M3.5: a native-only feature may reach native-only crates; the wasm build never turns it
    /// on (wasm-check builds without it).
    #[test]
    fn native_features_may_reach_native_only_crates() {
        let mut m = step_workspace();
        assert_eq!(errors(&m).len(), 2, "{:?}", errors(&m));
        with_features(
            &mut m,
            "pathcraft-import",
            json!({ "step": ["dep:truck"] }),
            &["truck"],
            &["step"],
        );
        with_features(
            &mut m,
            "pathcraft-engine",
            json!({ "step": ["pathcraft-import/step"] }),
            &[],
            &["step"],
        );
        assert_eq!(errors(&m), Vec::<String>::new());
    }

    /// `pathcraft-nest` with sparrow and rand behind a feature, sparrow reaching the allowed
    /// crates as in the real graph; `nest_deps` are pathcraft-nest's dependencies, `other` a second
    /// L2 crate's.
    fn nest_workspace(nest_deps: Vec<&str>, other: Vec<&str>, sparrow: Vec<&str>) -> Value {
        meta(
            &[
                ("pathcraft-nest", json!(2), None, nest_deps, "crates/nest"),
                (
                    "pathcraft-strategy",
                    json!(2),
                    None,
                    other,
                    "crates/strategy",
                ),
            ],
            &[
                ("sparrow", sparrow),
                ("rand", vec!["getrandom"]),
                ("getrandom", vec!["wasm-bindgen", "js-sys"]),
                ("web-time", vec!["wasm-bindgen", "js-sys"]),
                ("wasm-bindgen", vec![]),
                ("js-sys", vec!["wasm-bindgen"]),
                ("tokio", vec![]),
            ],
        )
    }

    fn with_nest_feature(m: &mut Value, feature: &str) {
        with_features(
            m,
            "pathcraft-nest",
            json!({ feature: ["dep:sparrow", "dep:rand"] }),
            &["sparrow", "rand"],
            &[],
        );
    }

    /// Owner, 2026-11-23: `nest` may reach getrandom, web-time, wasm-bindgen and js-sys.
    #[test]
    fn the_nest_feature_may_reach_getrandom_and_the_clock() {
        let real_sparrow = vec!["getrandom", "web-time", "rand"];
        let mut m = nest_workspace(vec!["sparrow", "rand"], vec![], real_sparrow.clone());
        with_nest_feature(&mut m, "nest");
        assert_eq!(errors(&m), Vec::<String>::new());

        // Without the allowance the same graph fails.
        let m = nest_workspace(vec!["sparrow", "rand"], vec![], real_sparrow);
        let e = errors(&m);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(
            e[0].contains("pathcraft-nest (L2) reaches the native-only crate getrandom"),
            "{e:?}"
        );
        assert!(
            e[1].contains("pathcraft-nest (L2) reaches the native-only crate web-time"),
            "{e:?}"
        );
    }

    /// The allowance covers only `pathcraft-nest`'s edges into its `nest` dependencies.
    #[test]
    fn the_nest_allowance_is_narrow() {
        let real_sparrow = || vec!["getrandom", "web-time", "rand"];

        // Another crate reaching getrandom, even through the same rand, still fails.
        let mut m = nest_workspace(vec!["sparrow", "rand"], vec!["rand"], real_sparrow());
        with_nest_feature(&mut m, "nest");
        let e = errors(&m);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(
            e[0].contains("pathcraft-strategy (L2) reaches the native-only crate getrandom: pathcraft-strategy -> rand -> getrandom"),
            "{e:?}"
        );

        // Another feature of pathcraft-nest is not allowed.
        let mut m = nest_workspace(vec!["sparrow", "rand"], vec![], real_sparrow());
        with_nest_feature(&mut m, "other");
        let e = errors(&m);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(
            e[0].contains("pathcraft-nest (L2) reaches the native-only crate getrandom"),
            "{e:?}"
        );
        assert!(
            e[1].contains("pathcraft-nest (L2) reaches the native-only crate web-time"),
            "{e:?}"
        );

        // A dependency of pathcraft-nest outside the feature is checked as usual.
        let mut m = nest_workspace(vec!["sparrow", "rand"], vec![], real_sparrow());
        with_features(
            &mut m,
            "pathcraft-nest",
            json!({ "nest": ["dep:sparrow"] }),
            &["sparrow"],
            &[],
        );
        let e = errors(&m);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(
            e[0].contains("pathcraft-nest (L2) reaches the native-only crate getrandom: pathcraft-nest -> rand -> getrandom"),
            "{e:?}"
        );

        // Below the feature, only the listed crates are allowed.
        let mut m = nest_workspace(
            vec!["sparrow", "rand"],
            vec![],
            vec!["getrandom", "web-time", "tokio"],
        );
        with_nest_feature(&mut m, "nest");
        let e = errors(&m);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(
            e[0].contains("reaches the native-only crate tokio through its feature `nest`"),
            "{e:?}"
        );
        assert!(e[0].contains("pathcraft-nest -> sparrow -> tokio"), "{e:?}");
    }

    #[test]
    fn native_features_are_off_by_default_and_declared_by_their_users() {
        let mut m = step_workspace();
        with_features(
            &mut m,
            "pathcraft-import",
            json!({ "step": ["dep:truck"], "default": ["step"] }),
            &["truck"],
            &["step"],
        );
        with_features(
            &mut m,
            "pathcraft-engine",
            json!({ "files": ["pathcraft-import/step"] }),
            &[],
            &[],
        );
        let e = errors(&m);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].contains("`step` is on by default"), "{e:?}");
        assert!(
            e[1].contains("feature `files` turns on the native-only `pathcraft-import/step`"),
            "{e:?}"
        );
    }
}
