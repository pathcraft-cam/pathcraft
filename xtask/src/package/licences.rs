//! The licence texts every package carries (M5.29), under `licences/`: the repository's
//! (LICENSE-MIT, LICENSE-APACHE, NOTICE, ATTRIBUTION.md), the licences of egui's bundled fonts
//! (D45), the licences of the engraving fonts PathCraft carries (D153, D163), and for jagua-rs,
//! the one MPL-2.0 crate in the executables, its licence text and a note naming where its source
//! is (AGENTS.md rule 5; ATTRIBUTION.md, "Nesting").

use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;

/// The repository's licence files.
const REPOSITORY: &[&str] = &["LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "ATTRIBUTION.md"];

/// The licence texts of egui's bundled fonts, in `epaint_default_fonts`'s `fonts/` (ATTRIBUTION.md,
/// "egui's bundled fonts are used (D45)").
const FONT_LICENCES: &[&str] = &[
    "UFL.txt",
    "OFL.txt",
    "Hack-Regular.txt",
    "emoji-icon-font-mit-license.txt",
    "egui-icons.txt",
];

/// The licences of the bundled fonts, in the repository and under `licences/`: the Hershey
/// fonts' notice (D153) and the EMS fonts' OFL with their upstream copyright notices (D163).
const BUNDLED_FONT_LICENCES: &[(&str, &str)] = &[
    (
        "crates/engine/fonts/hershey/HERSHEY-NOTICE.txt",
        "hershey-fonts/HERSHEY-NOTICE.txt",
    ),
    ("crates/engine/fonts/ems/OFL.txt", "ems-fonts/OFL.txt"),
];

/// Every path under `licences/` a package must hold.
pub fn required() -> Vec<String> {
    let mut out: Vec<String> = REPOSITORY.iter().map(|f| (*f).to_owned()).collect();
    out.extend(FONT_LICENCES.iter().map(|f| format!("egui-fonts/{f}")));
    out.extend(BUNDLED_FONT_LICENCES.iter().map(|(_, to)| (*to).to_owned()));
    out.push("jagua-rs/LICENSE".to_owned());
    out.push("jagua-rs/SOURCE.txt".to_owned());
    out
}

/// The required licence paths missing from a package's file list: a path counts when a listed
/// file ends in `licences/<path>` (`\` read as `/`).
pub fn missing<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let files: Vec<String> = files.into_iter().map(|f| f.replace('\\', "/")).collect();
    required()
        .into_iter()
        .filter(|r| {
            let want = format!("licences/{r}");
            !files
                .iter()
                .any(|f| f == &want || f.ends_with(&format!("/{want}")))
        })
        .collect()
}

/// The directory of the one package named `name` in the dependency graph.
fn package_dir(meta: &Value, name: &str) -> Result<PathBuf, String> {
    let found: Vec<&str> = meta["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?
        .iter()
        .filter(|p| p["name"] == name)
        .filter_map(|p| p["manifest_path"].as_str())
        .collect();
    match found.as_slice() {
        [one] => Path::new(one)
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| format!("{one}: no directory")),
        [] => Err(format!("cargo metadata: {name} is not in the graph")),
        more => Err(format!(
            "cargo metadata: {} versions of {name}; ATTRIBUTION.md names one",
            more.len()
        )),
    }
}

/// The note on jagua-rs's source (MPL-2.0 3.2(a): the recipient is told how to get the source
/// of the files in the executable form), from the crate's version and the commit and directory
/// its `.cargo_vcs_info.json` records.
pub fn jagua_note(version: &str, commit: &str, dir: &str) -> String {
    format!(
        "jagua-rs {version} in PathCraft's executables\n\
         =========================================\n\
         \n\
         PathCraft's executables (pathcraft and pathcraft-cli) contain jagua-rs {version}, a\n\
         collision detection engine for nesting, under the Mozilla Public License 2.0 (its text\n\
         is LICENSE beside this file). PathCraft uses it unmodified, as published on crates.io.\n\
         \n\
         Its source code is available at:\n\
         \n\
         - https://crates.io/crates/jagua-rs/{version} (the published crate), and\n\
         - https://github.com/JeroenGar/jagua-rs, commit {commit}, directory {dir}.\n\
         \n\
         The rest of PathCraft is under MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE); the MPL\n\
         covers the files of jagua-rs only. ATTRIBUTION.md lists every dependency and its licence.\n"
    )
}

/// The licence files of a package: (path under `licences/`, bytes).
pub fn files(root: &Path, meta: &Value) -> Result<Vec<(String, Vec<u8>)>, String> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let mut out = Vec::new();
    for f in REPOSITORY {
        out.push(((*f).to_owned(), read(&root.join(f))?));
    }
    let fonts = package_dir(meta, "epaint_default_fonts")?.join("fonts");
    for f in FONT_LICENCES {
        out.push((format!("egui-fonts/{f}"), read(&fonts.join(f))?));
    }
    for (from, to) in BUNDLED_FONT_LICENCES {
        out.push(((*to).to_owned(), read(&root.join(from))?));
    }
    let jagua = package_dir(meta, "jagua-rs")?;
    out.push(("jagua-rs/LICENSE".to_owned(), read(&jagua.join("LICENSE"))?));
    let version = meta["packages"]
        .as_array()
        .and_then(|ps| ps.iter().find(|p| p["name"] == "jagua-rs"))
        .and_then(|p| p["version"].as_str())
        .ok_or("cargo metadata: no version of jagua-rs")?;
    let vcs_path = jagua.join(".cargo_vcs_info.json");
    let vcs: Value = serde_json::from_slice(&read(&vcs_path)?)
        .map_err(|e| format!("{}: {e}", vcs_path.display()))?;
    let commit = vcs["git"]["sha1"]
        .as_str()
        .ok_or_else(|| format!("{}: no git.sha1", vcs_path.display()))?;
    let dir = vcs["path_in_vcs"].as_str().unwrap_or(".");
    out.push((
        "jagua-rs/SOURCE.txt".to_owned(),
        jagua_note(version, commit, dir).into_bytes(),
    ));
    let names: Vec<String> = out.iter().map(|(n, _)| format!("licences/{n}")).collect();
    let left = missing(names.iter().map(String::as_str));
    if !left.is_empty() {
        return Err(format!("licences: not gathered: {}", left.join(", ")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_names_every_absent_licence_wherever_the_folder_is() {
        let all: Vec<String> = required()
            .iter()
            .map(|r| format!("usr/lib/pathcraft/licences/{r}"))
            .collect();
        assert!(missing(all.iter().map(String::as_str)).is_empty());
        let windows: Vec<String> = required()
            .iter()
            .map(|r| format!("licences\\{}", r.replace('/', "\\")))
            .collect();
        assert!(missing(windows.iter().map(String::as_str)).is_empty());
        let without: Vec<&str> = all
            .iter()
            .map(String::as_str)
            .filter(|f| !f.ends_with("SOURCE.txt") && !f.ends_with("OFL.txt"))
            .collect();
        assert_eq!(
            missing(without),
            [
                "egui-fonts/OFL.txt",
                "ems-fonts/OFL.txt",
                "jagua-rs/SOURCE.txt"
            ]
        );
        // A file of the same name outside licences/ does not count.
        assert_eq!(missing(["LICENSE-MIT"]).len(), required().len());
    }

    #[test]
    fn the_jagua_note_names_the_licence_and_the_source() {
        let n = jagua_note("2.0.0", "783a1f2", "jagua-rs");
        for want in [
            "Mozilla Public License 2.0",
            "unmodified",
            "https://crates.io/crates/jagua-rs/2.0.0",
            "https://github.com/JeroenGar/jagua-rs, commit 783a1f2, directory jagua-rs",
        ] {
            assert!(n.contains(want), "{want}");
        }
    }
}
