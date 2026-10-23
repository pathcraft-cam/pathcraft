//! `cargo xtask assets`: golden rule 8 (AGENTS.md).
//!
//! - No font files in the repository; fonts are a build input (`PATHCRAFT_FONTS_DIR`).
//! - Every asset (images, icons, part and CAD files, machine definitions) has a row in the
//!   "Assets" table of `ATTRIBUTION.md`. A row names a file or, ending in `/`, a directory.
//! - Every row matches at least one file, names a licence, and that licence allows
//!   redistribution and changes (no NC or ND terms).

/// Font files are never committed (Hershey `.jhf` data included).
const FONT_EXTENSIONS: &[&str] = &[
    "ttf", "otf", "ttc", "otc", "woff", "woff2", "eot", "pfa", "pfb", "fon", "fnt", "bdf", "pcf",
    "jhf",
];

const ASSET_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "icns", "svg", "tif", "tiff", "stl", "step",
    "stp", "iges", "igs", "dxf", "3mf", "obj", "ply",
];

/// Machine and tool data count as assets (golden rule 8).
const DATA_DIRS: &[&str] = &["machines/"];

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (_, ext) = name.rsplit_once('.')?;
    Some(ext.to_ascii_lowercase())
}

pub fn is_font(path: &str) -> bool {
    extension(path).is_some_and(|e| FONT_EXTENSIONS.contains(&e.as_str()))
}

pub fn is_asset(path: &str) -> bool {
    extension(path).is_some_and(|e| ASSET_EXTENSIONS.contains(&e.as_str()))
        || DATA_DIRS.iter().any(|d| path.starts_with(d))
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub path: String,
    pub licence: String,
}

/// Rows of the table under the `## Assets` heading: `| path | author | source | licence |`.
pub fn asset_rows(attribution: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut in_section = false;
    for (i, line) in attribution.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            in_section = h.trim() == "Assets";
            continue;
        }
        let t = line.trim();
        if !in_section || !t.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = t.trim_matches('|').split('|').map(str::trim).collect();
        let (Some(path), Some(licence)) = (cells.first(), cells.get(3)) else {
            continue;
        };
        if path.eq_ignore_ascii_case("path") || path.starts_with("---") {
            continue; // header and separator rows
        }
        rows.push(Row {
            line: i + 1,
            path: path.trim_matches('`').to_owned(),
            licence: (*licence).to_owned(),
        });
    }
    rows
}

fn covers(row: &str, file: &str) -> bool {
    if row.ends_with('/') {
        file.starts_with(row)
    } else {
        file == row
    }
}

/// A licence with a non-commercial or no-derivatives term, such as `CC-BY-NC-4.0`.
fn restricts_use(licence: &str) -> bool {
    licence
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == "NC" || tok == "ND")
}

pub fn check(files: &[String], attribution: &str) -> Vec<String> {
    let rows = asset_rows(attribution);
    let mut errs = Vec::new();
    for f in files {
        if is_font(f) {
            errs.push(format!(
                "{f}: font files are never committed; supply fonts via PATHCRAFT_FONTS_DIR"
            ));
        } else if is_asset(f) && !rows.iter().any(|r| covers(&r.path, f)) {
            errs.push(format!(
                "{f}: asset without a row in the ATTRIBUTION.md \"Assets\" table"
            ));
        }
    }
    for r in &rows {
        if !files.iter().any(|f| covers(&r.path, f)) {
            errs.push(format!(
                "ATTRIBUTION.md:{}: row for {} matches no file in the repository",
                r.line, r.path
            ));
        }
        if r.licence.is_empty() {
            errs.push(format!(
                "ATTRIBUTION.md:{}: row for {} names no licence",
                r.line, r.path
            ));
        } else if restricts_use(&r.licence) {
            errs.push(format!(
                "ATTRIBUTION.md:{}: {} is under {}, which forbids commercial use or changes",
                r.line, r.path, r.licence
            ));
        }
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATTR: &str = "\
# Attribution

## Dependencies

| Crate | Licence |
|---|---|
| `serde_json` | MIT OR Apache-2.0 |

## Assets

| Path | Author | Source | Licence |
|---|---|---|---|
| `corpus/01-block/part.stl` | PathCraft contributors | generated | MIT OR Apache-2.0 |
| `machines/` | PathCraft contributors | original | MIT OR Apache-2.0 |
";

    fn files(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn covered_assets_pass() {
        let f = files(&[
            "corpus/01-block/part.stl",
            "corpus/01-block/expect.json",
            "machines/generic-router.json",
            "src/lib.rs",
        ]);
        assert_eq!(check(&f, ATTR), Vec::<String>::new());
    }

    #[test]
    fn rows_come_only_from_the_assets_table() {
        let rows = asset_rows(ATTR);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].path, "corpus/01-block/part.stl");
        assert_eq!(rows[0].line, 13);
    }

    #[test]
    fn rejects_unattributed_assets_and_fonts() {
        let f = files(&[
            "corpus/01-block/part.stl",
            "machines/a.json",
            "docs/icon.PNG",
            "assets/Font.TTF",
        ]);
        let e = check(&f, ATTR);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(
            e[0].starts_with("docs/icon.PNG: asset without a row"),
            "{e:?}"
        );
        assert!(e[1].starts_with("assets/Font.TTF: font files"), "{e:?}");
    }

    #[test]
    fn rejects_stale_rows_and_restricted_licences() {
        let attr = "## Assets\n| Path | Author | Source | Licence |\n|---|---|---|---|\n\
            | `a.png` | x | y | CC-BY-NC-4.0 |\n| `b.png` | x | y |  |\n| `gone.svg` | x | y | CC0-1.0 |\n";
        let e = check(&files(&["a.png", "b.png"]), attr);
        assert_eq!(e.len(), 3, "{e:?}");
        assert!(e[0].contains("CC-BY-NC-4.0"), "{e:?}");
        assert!(e[1].contains("names no licence"), "{e:?}");
        assert!(e[2].contains("gone.svg matches no file"), "{e:?}");
    }

    #[test]
    fn licence_tokens_are_matched_whole() {
        assert!(restricts_use("CC-BY-ND-4.0"));
        assert!(!restricts_use("CC-BY-4.0"));
        assert!(!restricts_use("BSD-3-Clause AND Unicode-3.0"));
    }
}
