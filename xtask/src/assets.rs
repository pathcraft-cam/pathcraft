//! `cargo xtask assets`: golden rule 8 (AGENTS.md).
//!
//! - No font files in the repository; fonts are a build input (`PATHCRAFT_FONTS_DIR`). An SVG
//!   file holding a `<font` element is a font file too. The one exception is the fonts of
//!   D153 and D163, by name and by the SHA-256 of their bytes as committed ([`BUNDLED_FONTS`]), so a
//!   changed or added font fails the gate.
//! - Every asset (images, icons, part and CAD files, machine definitions) has a row in the
//!   "Assets" table of `ATTRIBUTION.md`. A row names a file or, ending in `/`, a directory.
//! - Every row matches at least one file, names a licence, and that licence allows
//!   redistribution and changes (no NC or ND terms).

/// Font files are never committed (Hershey `.jhf` data included).
const FONT_EXTENSIONS: &[&str] = &[
    "ttf", "otf", "ttc", "otc", "woff", "woff2", "eot", "pfa", "pfb", "fon", "fnt", "bdf", "pcf",
    "jhf",
];

/// The fonts PathCraft ships (D153, D163): the eight EMS fonts and the nine Hershey fonts in
/// Evil Mad Scientist's SVG conversion, unmodified: (path, SHA-256 of the committed bytes).
pub const BUNDLED_FONTS: &[(&str, &str)] = &[
    (
        "crates/engine/fonts/ems/EMSAllure.svg",
        "d9ef1032a2059d3b90189b9cacc26124812962503d6e7bdfe8b09b09904ce379",
    ),
    (
        "crates/engine/fonts/ems/EMSFelix.svg",
        "6bfa39a9d89ebd015b4319cff0b2aedaba40a5271fb4734c8295555c460de005",
    ),
    (
        "crates/engine/fonts/ems/EMSNixish.svg",
        "418b9986220ebce947396af4f918d20266cd42d22d4d141fdd52c8ea20980ec6",
    ),
    (
        "crates/engine/fonts/ems/EMSNixishItalic.svg",
        "52c7b1d7c8dbafa95ebf867f4973c8ffaa991b626adbcc9c3d31f4ca663c115a",
    ),
    (
        "crates/engine/fonts/ems/EMSOsmotron.svg",
        "f123a79e1aeac310be89b511ab2f224d1f2866ca0074018494c7a0b188f346fd",
    ),
    (
        "crates/engine/fonts/ems/EMSReadability.svg",
        "f922afa80fdab77ddc8f960d8ce32ebba907aa483c3d8c661676fe0bed942094",
    ),
    (
        "crates/engine/fonts/ems/EMSReadabilityItalic.svg",
        "359ba4fbc35a6ea709b2e4b46f2060bd4a024227d9988dfc3dc180178d582028",
    ),
    (
        "crates/engine/fonts/ems/EMSTech.svg",
        "6da30b0e44022a07043204f6936ba929a3cf756609921a48ce1a7309a5270775",
    ),
    (
        "crates/engine/fonts/hershey/HersheyGothEnglish.svg",
        "6b231e466926154d400ba18c272a4d47a35753be958266f929787a9876f59ff2",
    ),
    (
        "crates/engine/fonts/hershey/HersheySans1.svg",
        "998705d56cf5148e5b6ef8149801edda3e594ff778f65c84e97977e809db5ed3",
    ),
    (
        "crates/engine/fonts/hershey/HersheySansMed.svg",
        "09caef2942baa1fb7db349ff5b6cf01424001b909839276debac5a0937e371f1",
    ),
    (
        "crates/engine/fonts/hershey/HersheyScript1.svg",
        "42605d6d41c800d6d22fab4f0943123125728a61a37f4c13d3e3ddd246b2fe09",
    ),
    (
        "crates/engine/fonts/hershey/HersheyScriptMed.svg",
        "7286fce347f840ed139fa1e1eb0a36b8de8a423158f0921dd688cc54a666bd6b",
    ),
    (
        "crates/engine/fonts/hershey/HersheySerifBold.svg",
        "d99da2b18a7800637609d36daf689c68e5060573587519e7021981ad2778b7a0",
    ),
    (
        "crates/engine/fonts/hershey/HersheySerifBoldItalic.svg",
        "b8c822f61f747bcdd588fdd81467a379f30ade8ffe0a776c2523a7463cb58950",
    ),
    (
        "crates/engine/fonts/hershey/HersheySerifMed.svg",
        "5d1bbcfcac94806c6345737add65ed94fc16b40d4716c95c4502ab1c8474a01c",
    ),
    (
        "crates/engine/fonts/hershey/HersheySerifMedItalic.svg",
        "67b3597c7167e9bc7779b3788fba2c2f93b69807912fe44fef8b8dfe70542b26",
    ),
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

/// Whether the bytes of an `.svg` file are an SVG font (a `<font` element).
pub fn is_svg_font(bytes: &[u8]) -> bool {
    bytes
        .windows(6)
        .any(|w| w.starts_with(b"<font") && matches!(w[5], b' ' | b'>' | b'\n' | b'\r' | b'\t'))
}

/// The golden rule 8 check of the repository's `files`; `read` gives a file's bytes, for the
/// SVG files (whether one is a font) and the bundled fonts (their hashes).
pub fn check(
    files: &[String],
    attribution: &str,
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Vec<String> {
    let rows = asset_rows(attribution);
    let mut errs = Vec::new();
    for f in files {
        let bundled = BUNDLED_FONTS.iter().find(|(p, _)| p == f);
        let svg_font =
            || extension(f).as_deref() == Some("svg") && read(f).is_ok_and(|b| is_svg_font(&b));
        if let Some((_, want)) = bundled {
            match read(f) {
                Ok(bytes) if crate::sha256::hex(&bytes) == *want => {}
                Ok(_) => errs.push(format!(
                    "{f}: a bundled font (D153) differs from the file as committed; they are kept \
                     unmodified"
                )),
                Err(e) => errs.push(format!("{f}: {e}")),
            }
            if !rows.iter().any(|r| covers(&r.path, f)) {
                errs.push(format!(
                    "{f}: asset without a row in the ATTRIBUTION.md \"Assets\" table"
                ));
            }
        } else if is_font(f) || svg_font() {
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

    /// A repository whose files read as nothing in particular.
    fn none(_: &str) -> Result<Vec<u8>, String> {
        Ok(b"<svg/>".to_vec())
    }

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
        assert_eq!(check(&f, ATTR, &none), Vec::<String>::new());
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
        let e = check(&f, ATTR, &none);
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
        let e = check(&files(&["a.png", "b.png"]), attr, &none);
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

    /// An SVG font is a font file unless it is a bundled font of D153 with its committed bytes
    /// and its row; a bundled font changed by a byte fails.
    #[test]
    fn svg_fonts_are_fonts_but_the_bundled_ones_by_name_and_hash() {
        let (path, _) = BUNDLED_FONTS
            .iter()
            .find(|(p, _)| p.ends_with("HersheyGothEnglish.svg"))
            .unwrap();
        let real = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../crates/engine/fonts/hershey/HersheyGothEnglish.svg"
        ))
        .unwrap();
        assert!(path.ends_with("HersheyGothEnglish.svg"));
        assert!(is_svg_font(&real));
        assert!(!is_svg_font(b"<svg><font-face/></svg>"));
        let attr = "## Assets\n| Path | Author | Source | Licence |\n|---|---|---|---|\n\
             | `crates/engine/fonts/hershey/` | x | y | Hershey Fonts notice |\n| `a/icon.svg` | x | y | CC0-1.0 |\n";
        let f = files(&[path, "a/icon.svg", "a/Other.svg"]);
        let good = real.clone();
        let read = move |p: &str| -> Result<Vec<u8>, String> {
            Ok(match p {
                "a/icon.svg" => b"<svg><path d=\"M0 0\"/></svg>".to_vec(),
                "a/Other.svg" => b"<svg><defs><font id=\"x\"></font></defs></svg>".to_vec(),
                _ => good.clone(),
            })
        };
        let e = check(&f, attr, &read);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].starts_with("a/Other.svg: font files"), "{e:?}");
        let mut changed = real;
        changed.push(b'\n');
        let e = check(&files(&[path]), attr, &move |_: &str| Ok(changed.clone()));
        assert!(
            e.iter()
                .any(|e| e.contains("differs from the file as committed")),
            "{e:?}"
        );
    }
}
