//! Finding the UI's own font files at run time (AGENTS.md rule 8: fonts are never committed;
//! egui's bundled fonts are always there behind them, see `pathcraft_ui_egui::fonts`).
//!
//! `PATHCRAFT_FONTS_DIR`, when set, is a directory of font files: every `.ttf`, `.otf` and
//! `.ttc` in it is used, names containing "mono" for monospace text, in name order. Every file
//! is checked before egui sees it; a problem is reported, never skipped silently.

use pathcraft_mcp::host::read_capped;
use pathcraft_ui_egui::fonts::FontFile;
use std::path::Path;
use std::path::PathBuf;

/// The most font files taken from `PATHCRAFT_FONTS_DIR`.
pub const MAX_FONT_FILES: usize = 32;

fn is_font(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// The fonts of `dir`: (proportional, monospace, problems).
pub fn from_dir(dir: &Path) -> (Vec<FontFile>, Vec<FontFile>, Vec<String>) {
    let mut problems = Vec::new();
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| is_font(p))
            .collect(),
        Err(e) => {
            problems.push(format!("PATHCRAFT_FONTS_DIR {}: {e}", dir.display()));
            Vec::new()
        }
    };
    paths.sort();
    if paths.len() > MAX_FONT_FILES {
        problems.push(format!(
            "PATHCRAFT_FONTS_DIR {} holds {} font files; the first {MAX_FONT_FILES} by name are used",
            dir.display(),
            paths.len()
        ));
        paths.truncate(MAX_FONT_FILES);
    }
    let (mut prop, mut mono) = (Vec::new(), Vec::new());
    for p in paths {
        let name = file_name(&p);
        match read_capped(&p) {
            Ok(bytes) => {
                let f = FontFile {
                    name: name.clone(),
                    bytes,
                };
                if name.to_ascii_lowercase().contains("mono") {
                    mono.push(f);
                } else {
                    prop.push(f);
                }
            }
            Err(e) => problems.push(format!("font {name}: {e}")),
        }
    }
    if prop.is_empty() && mono.is_empty() && problems.is_empty() {
        problems.push(format!(
            "PATHCRAFT_FONTS_DIR {} holds no .ttf, .otf or .ttc file",
            dir.display()
        ));
    }
    (prop, mono, problems)
}

/// The UI's own fonts from `PATHCRAFT_FONTS_DIR`, when set; egui's bundled fonts follow them.
pub fn find() -> (Vec<FontFile>, Vec<FontFile>, Vec<String>) {
    match std::env::var_os("PATHCRAFT_FONTS_DIR") {
        Some(dir) => from_dir(Path::new(&dir)),
        None => (Vec::new(), Vec::new(), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fonts_dir_is_split_by_name_and_reported() {
        let dir = std::env::temp_dir().join(format!("pathcraft-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b-Sans.ttf"), b"x").unwrap();
        std::fs::write(dir.join("a-Mono.OTF"), b"y").unwrap();
        std::fs::write(dir.join("readme.txt"), b"z").unwrap();
        let (prop, mono, problems) = from_dir(&dir);
        assert_eq!(prop.len(), 1);
        assert_eq!(prop[0].name, "b-Sans.ttf");
        assert_eq!(mono[0].name, "a-Mono.OTF");
        assert!(problems.is_empty());
        // Neither file is a font: both are reported, none reaches egui.
        let (defs, problems) = pathcraft_ui_egui::fonts::definitions(prop, mono);
        assert!(!defs.font_data.contains_key("b-Sans.ttf"));
        assert!(!defs.font_data.contains_key("a-Mono.OTF"));
        assert_eq!(problems.len(), 2, "{problems:?}");
        std::fs::remove_dir_all(&dir).unwrap();

        let (p, m, problems) = from_dir(&dir);
        assert!(p.is_empty() && m.is_empty());
        assert!(
            problems[0].starts_with("PATHCRAFT_FONTS_DIR"),
            "{problems:?}"
        );
    }
}
