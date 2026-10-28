//! The UI's fonts: egui's bundled fonts, with the front end's own fonts in front of them.
//!
//! PathCraft commits no fonts (AGENTS.md rule 8). egui's bundled fonts (Ubuntu Light, Hack and
//! two emoji fonts; OFL-1.1 and the Ubuntu Font Licence allowed for them, D45) are always there,
//! so the UI always has text. The desktop app may add font files from `PATHCRAFT_FONTS_DIR`;
//! this module checks each one before egui sees it, because egui panics on a font it cannot
//! parse (AGENTS.md rule 3).

use egui::FontData;
use egui::FontDefinitions;
use egui::FontFamily;
use std::sync::Arc;

/// A font file's name (for messages) and contents.
#[derive(Debug, Clone)]
pub struct FontFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Whether egui can load `bytes` as a font: the same parse egui runs (`skrifa`, face 0).
pub fn check(bytes: &[u8]) -> Result<(), String> {
    skrifa::FontRef::from_index(bytes, 0)
        .map(|_| ())
        .map_err(|e| format!("not a TrueType or OpenType font: {e}"))
}

/// The font definitions for egui: `proportional` fonts first for UI text, `monospace` fonts
/// first for G-code and commands, each followed by egui's bundled fonts for that family. A file
/// that does not parse is left out and reported in the returned problems.
pub fn definitions(
    proportional: Vec<FontFile>,
    monospace: Vec<FontFile>,
) -> (FontDefinitions, Vec<String>) {
    let mut defs = FontDefinitions::default();
    let mut problems = Vec::new();
    let mut add = |files: Vec<FontFile>, defs: &mut FontDefinitions| -> Vec<String> {
        let mut names = Vec::new();
        for f in files {
            match check(&f.bytes) {
                Ok(()) => {
                    if !defs.font_data.contains_key(&f.name) {
                        defs.font_data
                            .insert(f.name.clone(), Arc::new(FontData::from_owned(f.bytes)));
                        names.push(f.name);
                    }
                }
                Err(e) => problems.push(format!("font {}: {e}; not used", f.name)),
            }
        }
        names
    };
    let prop = add(proportional, &mut defs);
    let mono = add(monospace, &mut defs);
    for (family, first) in [
        (FontFamily::Proportional, prop),
        (FontFamily::Monospace, mono),
    ] {
        let names = defs.families.entry(family).or_default();
        names.retain(|n| !first.contains(n));
        names.splice(0..0, first);
    }
    (defs, problems)
}
