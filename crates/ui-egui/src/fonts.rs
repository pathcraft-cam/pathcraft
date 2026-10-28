//! The UI's fonts, supplied by the front end at run time.
//!
//! PathCraft commits no fonts and does not use egui's bundled ones (their OFL-1.1 and Ubuntu
//! Font Licence are outside the licence allow-list; AGENTS.md rules 5 and 8). The desktop app
//! reads font files from `PATHCRAFT_FONTS_DIR` or the system; this module checks each file
//! before egui sees it, because egui panics on a font it cannot parse (AGENTS.md rule 3).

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

/// The font definitions for egui: `proportional` for UI text, `monospace` for G-code and
/// commands, each family falling back to the other's fonts. A file that does not parse is left
/// out and reported in the returned problems. With no usable font, egui draws no text, and the
/// problems say so.
pub fn definitions(
    proportional: Vec<FontFile>,
    monospace: Vec<FontFile>,
) -> (FontDefinitions, Vec<String>) {
    let mut defs = FontDefinitions::empty();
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
    if prop.is_empty() && mono.is_empty() {
        problems.push(
            "no usable font found: the UI shows no text; set PATHCRAFT_FONTS_DIR to a directory \
             of TrueType or OpenType fonts"
                .to_owned(),
        );
    }
    let chain = |first: &[String], then: &[String]| {
        let mut v = first.to_vec();
        v.extend(then.iter().filter(|n| !first.contains(n)).cloned());
        v
    };
    defs.families
        .insert(FontFamily::Proportional, chain(&prop, &mono));
    defs.families
        .insert(FontFamily::Monospace, chain(&mono, &prop));
    (defs, problems)
}
