//! `cargo xtask attribution`: golden rule 5 (AGENTS.md).
//!
//! Every third-party crate in the dependency graph has a row in the "Dependencies" tables of
//! `ATTRIBUTION.md`, and every row names a version that `Cargo.lock` holds.
//!
//! - The graph is what `cargo metadata` resolves for each release target ([`RELEASE_TARGETS`])
//!   with the gated features on, for the workspace and for the `fuzz/` crate (its own lock file).
//!   `cargo metadata` unifies features across targets and dev-dependencies, so its graph also
//!   holds a few optional crates that no build compiles (`cargo tree` and `cargo deny` leave
//!   them out). They get rows too: the gate errs towards more rows.
//! - A crate of the graph without a row, a row whose version is not the locked one, a row for a
//!   crate in no lock file and a row written twice are errors.
//! - A row for a locked crate that no release target reaches (Android, iOS, Redox, WASI and
//!   other platforms' crates) is reported as a note, not an error: `cargo deny` checks every
//!   target (`deny.toml` names none), so those crates keep their rows.

use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// The targets PathCraft is released for (architecture §11, "Platforms and toolchain": tiers 1
/// and 2), plus `wasm32-unknown-unknown` for L0–L5 and the oracle.
pub const RELEASE_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "wasm32-unknown-unknown",
];

/// A crate name and its version.
pub type Crate = (String, String);

#[derive(Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub name: String,
    pub version: String,
}

/// Rows of every table under the `## Dependencies` heading whose first column is `Crate`:
/// `| crate | version read | ... |`. The version is the cell's first word (`0.3.0 at <rev>`).
pub fn rows(attribution: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut in_section = false;
    for (i, line) in attribution.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            in_section = h.trim() == "Dependencies";
            continue;
        }
        let t = line.trim();
        if !in_section || !t.starts_with('|') {
            continue;
        }
        let mut cells = t.trim_matches('|').split('|').map(str::trim);
        let (Some(name), Some(version)) = (cells.next(), cells.next()) else {
            continue;
        };
        if name.eq_ignore_ascii_case("crate") || name.starts_with("---") {
            continue; // header and separator rows
        }
        rows.push(Row {
            line: i + 1,
            name: name.trim_matches('`').to_owned(),
            version: version
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_matches('`')
                .to_owned(),
        });
    }
    rows
}

/// The third-party crates of one `cargo metadata` result: the packages its `resolve` reaches
/// that come from a registry or a git repository (workspace and path crates have no `source`).
pub fn graph_crates(meta: &Value) -> Result<BTreeSet<Crate>, String> {
    let nodes = meta["resolve"]["nodes"]
        .as_array()
        .ok_or("cargo metadata: no resolve.nodes")?;
    let reached: BTreeSet<&str> = nodes.iter().filter_map(|n| n["id"].as_str()).collect();
    let packages = meta["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?;
    let mut crates = BTreeSet::new();
    for p in packages {
        let id = p["id"]
            .as_str()
            .ok_or("cargo metadata: package without id")?;
        if p["source"].is_null() || !reached.contains(id) {
            continue;
        }
        let (Some(name), Some(version)) = (p["name"].as_str(), p["version"].as_str()) else {
            return Err(format!("cargo metadata: {id} has no name or version"));
        };
        crates.insert((name.to_owned(), version.to_owned()));
    }
    Ok(crates)
}

/// Every `[[package]]` of a `Cargo.lock`, the workspace's own crates included.
pub fn locked_crates(lock: &str) -> BTreeSet<Crate> {
    fn value(line: &str, key: &str) -> Option<String> {
        let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?;
        Some(rest.trim().trim_matches('"').to_owned())
    }
    let mut crates = BTreeSet::new();
    let mut name: Option<String> = None;
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            name = None;
        } else if let Some(n) = value(line, "name") {
            name = Some(n);
        } else if let Some(v) = value(line, "version")
            && let Some(n) = name.take()
        {
            crates.insert((n, v));
        }
    }
    crates
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub errors: Vec<String>,
    /// Rows for locked crates outside the release targets' graph.
    pub notes: Vec<String>,
}

fn versions<'a>(set: impl Iterator<Item = &'a Crate>, name: &str) -> Vec<&'a str> {
    set.filter(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
        .collect()
}

/// Compares the rows with the graph (each crate with the targets that reach it) and with the
/// lock files' crates.
pub fn check(
    graph: &BTreeMap<Crate, BTreeSet<String>>,
    locked: &BTreeSet<Crate>,
    rows: &[Row],
) -> Report {
    let mut report = Report::default();
    let mut by_crate: BTreeMap<Crate, Vec<usize>> = BTreeMap::new();
    for r in rows {
        by_crate
            .entry((r.name.clone(), r.version.clone()))
            .or_default()
            .push(r.line);
    }
    let mut disagreeing = BTreeSet::new();
    for (krate, targets) in graph {
        if by_crate.contains_key(krate) {
            continue;
        }
        let (name, version) = krate;
        let on: Vec<&str> = targets.iter().map(String::as_str).collect();
        let read = versions(by_crate.keys(), name);
        if read.is_empty() {
            report.errors.push(format!(
                "{name} {version}: in the dependency graph ({}) without a row in ATTRIBUTION.md",
                on.join(", ")
            ));
        } else {
            disagreeing.insert(name.as_str());
            report.errors.push(format!(
                "{name} {version}: in the dependency graph ({}), but its rows read {}",
                on.join(", "),
                read.join(" and ")
            ));
        }
    }
    for (krate, lines) in &by_crate {
        let (name, version) = krate;
        let line = lines.first().copied().unwrap_or_default();
        if let Some(again) = lines.get(1) {
            report.errors.push(format!(
                "ATTRIBUTION.md:{again}: a second row for {name} {version} (the first is on line {line})"
            ));
        }
        if graph.contains_key(krate) {
            continue;
        }
        if locked.contains(krate) {
            report.notes.push(format!(
                "ATTRIBUTION.md:{line}: {name} {version} is locked but no release target reaches it"
            ));
            continue;
        }
        let has = versions(locked.iter(), name);
        if has.is_empty() {
            report.errors.push(format!(
                "ATTRIBUTION.md:{line}: row for {name} {version}, which no Cargo.lock holds"
            ));
        } else if !disagreeing.contains(name.as_str()) {
            report.errors.push(format!(
                "ATTRIBUTION.md:{line}: row for {name} reads {version}, but Cargo.lock holds {}",
                has.join(" and ")
            ));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATTR: &str = "\
# Attribution

## Dependencies

| Crate | Version read | Licence |
|---|---|---|
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 |
| `objc2` | 0.5.3 | MIT |
| `objc2` | 0.6.5 | MIT |

### Nesting

| Crate | Version read | Licence |
|---|---|---|
| `sparrow` | 0.3.0 at `b8ef033120` | MIT |
| `ndk-sys` | 0.6.0+11769913 | MIT OR Apache-2.0 |

## Assets

| Path | Author | Source | Licence |
|---|---|---|---|
| `machines/` | PathCraft contributors | original | MIT OR Apache-2.0 |
";

    fn krate(name: &str, version: &str) -> Crate {
        (name.to_owned(), version.to_owned())
    }

    fn graph(crates: &[(&str, &str, &[&str])]) -> BTreeMap<Crate, BTreeSet<String>> {
        crates
            .iter()
            .map(|(n, v, t)| (krate(n, v), t.iter().map(|t| (*t).to_owned()).collect()))
            .collect()
    }

    fn base_graph() -> BTreeMap<Crate, BTreeSet<String>> {
        graph(&[
            ("serde_json", "1.0.154", &["linux", "macos"]),
            ("objc2", "0.5.3", &["macos"]),
            ("objc2", "0.6.5", &["macos"]),
            ("sparrow", "0.3.0", &["linux", "macos"]),
        ])
    }

    fn locked(graph: &BTreeMap<Crate, BTreeSet<String>>, more: &[(&str, &str)]) -> BTreeSet<Crate> {
        graph
            .keys()
            .cloned()
            .chain(more.iter().map(|(n, v)| krate(n, v)))
            .collect()
    }

    #[test]
    fn rows_come_from_every_dependency_table_and_no_other() {
        let rows = rows(ATTR);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["serde_json", "objc2", "objc2", "sparrow", "ndk-sys"]
        );
        assert_eq!(rows[0].line, 7);
        assert_eq!(
            rows[3].version, "0.3.0",
            "the git revision is not a version"
        );
        assert_eq!(rows[4].version, "0.6.0+11769913");
    }

    #[test]
    fn graph_holds_resolved_third_party_crates_only() {
        let meta: Value = serde_json::from_str(
            r#"{
            "packages": [
                {"id": "path+file:///w/crates/geom#pathcraft-geom@0.0.0", "name": "pathcraft-geom",
                 "version": "0.0.0", "source": null},
                {"id": "registry+https://x#libm@0.2.16", "name": "libm", "version": "0.2.16",
                 "source": "registry+https://x"},
                {"id": "git+https://y#sparrow@0.3.0", "name": "sparrow", "version": "0.3.0",
                 "source": "git+https://y"},
                {"id": "registry+https://x#ndk@0.9.0", "name": "ndk", "version": "0.9.0",
                 "source": "registry+https://x"}
            ],
            "resolve": {"nodes": [
                {"id": "path+file:///w/crates/geom#pathcraft-geom@0.0.0"},
                {"id": "registry+https://x#libm@0.2.16"},
                {"id": "git+https://y#sparrow@0.3.0"}
            ]}
        }"#,
        )
        .unwrap();
        let crates = graph_crates(&meta).unwrap();
        assert_eq!(
            crates.into_iter().collect::<Vec<_>>(),
            [krate("libm", "0.2.16"), krate("sparrow", "0.3.0")]
        );
        assert!(graph_crates(&serde_json::json!({"packages": []})).is_err());
    }

    #[test]
    fn lock_file_crates_are_read() {
        let lock = "version = 4\n\n[[package]]\nname = \"libm\"\nversion = \"0.2.16\"\n\
            source = \"registry+https://x\"\n\n[[package]]\nname = \"pathcraft-geom\"\n\
            version = \"0.0.0\"\ndependencies = [\n \"libm\",\n]\n";
        assert_eq!(
            locked_crates(lock).into_iter().collect::<Vec<_>>(),
            [krate("libm", "0.2.16"), krate("pathcraft-geom", "0.0.0")]
        );
    }

    #[test]
    fn matching_table_passes_and_notes_rows_outside_the_release_targets() {
        let g = base_graph();
        let report = check(
            &g,
            &locked(&g, &[("ndk-sys", "0.6.0+11769913")]),
            &rows(ATTR),
        );
        assert_eq!(report.errors, Vec::<String>::new());
        assert_eq!(report.notes.len(), 1, "{report:?}");
        assert!(
            report.notes[0].starts_with("ATTRIBUTION.md:16: ndk-sys"),
            "{report:?}"
        );
    }

    #[test]
    fn rejects_a_crate_without_a_row() {
        let mut g = base_graph();
        g.extend(graph(&[("windows-sys", "0.61.2", &["windows"])]));
        let report = check(
            &g,
            &locked(&g, &[("ndk-sys", "0.6.0+11769913")]),
            &rows(ATTR),
        );
        assert_eq!(report.errors.len(), 1, "{report:?}");
        assert!(
            report.errors[0].starts_with("windows-sys 0.61.2: in the dependency graph (windows)"),
            "{report:?}"
        );
    }

    #[test]
    fn rejects_a_version_that_is_not_the_locked_one() {
        // serde_json moved on, and a second objc2 version lost its place in the graph.
        let g = graph(&[
            ("serde_json", "1.0.155", &["linux"]),
            ("objc2", "0.6.5", &["macos"]),
            ("sparrow", "0.3.0", &["linux"]),
        ]);
        let report = check(
            &g,
            &locked(&g, &[("ndk-sys", "0.6.0+11769913")]),
            &rows(ATTR),
        );
        assert_eq!(report.errors.len(), 2, "{report:?}");
        assert!(
            report.errors[0].contains("serde_json 1.0.155")
                && report.errors[0].ends_with("1.0.154"),
            "one line for the moved crate: {report:?}"
        );
        assert!(
            report.errors[1].contains("objc2 reads 0.5.3, but Cargo.lock holds 0.6.5"),
            "{report:?}"
        );
    }

    #[test]
    fn rejects_rows_for_crates_in_no_lock_file_and_rows_written_twice() {
        let g = base_graph();
        let attr = format!("{ATTR}\n## Dependencies\n| `sparrow` | 0.3.0 | MIT |\n");
        let report = check(&g, &locked(&g, &[]), &rows(&attr));
        assert_eq!(report.errors.len(), 2, "{report:?}");
        assert!(
            report.errors[0].contains("ndk-sys 0.6.0+11769913, which no Cargo.lock holds"),
            "{report:?}"
        );
        assert!(
            report.errors[1].contains("a second row for sparrow 0.3.0"),
            "{report:?}"
        );
        assert_eq!(report.notes, Vec::<String>::new());
    }
}
