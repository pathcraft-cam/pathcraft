//! The single-line fonts built into PathCraft (D153): the nine Hershey fonts in Evil Mad
//! Scientist's SVG 1.1 conversion, committed unmodified in `crates/engine/fonts/hershey/` with their
//! notice (`HERSHEY-NOTICE.txt`; `ATTRIBUTION.md`, "Assets"), and compiled into every front end,
//! wasm included, so engraved text needs no font directory.
//!
//! Source: the font files' own metadata (the Hershey Fonts notice); they are read by the SVG
//! font reader (`pathcraft_import::font::svg_font`, SVG 1.1 §20). A font of the same stem in
//! `PATHCRAFT_FONTS_DIR` is used in their place ([`crate::text::load`]).

/// The prefix of a built-in font's path, as a plan's key and messages name it.
pub const BUILTIN_FONTS: &str = "builtin:fonts/";

/// The built-in fonts: (file stem, the SVG font file's bytes), in name order.
pub const FONTS: &[(&str, &[u8])] = &[
    (
        "HersheyGothEnglish",
        include_bytes!("../fonts/hershey/HersheyGothEnglish.svg"),
    ),
    (
        "HersheySans1",
        include_bytes!("../fonts/hershey/HersheySans1.svg"),
    ),
    (
        "HersheySansMed",
        include_bytes!("../fonts/hershey/HersheySansMed.svg"),
    ),
    (
        "HersheyScript1",
        include_bytes!("../fonts/hershey/HersheyScript1.svg"),
    ),
    (
        "HersheyScriptMed",
        include_bytes!("../fonts/hershey/HersheyScriptMed.svg"),
    ),
    (
        "HersheySerifBold",
        include_bytes!("../fonts/hershey/HersheySerifBold.svg"),
    ),
    (
        "HersheySerifBoldItalic",
        include_bytes!("../fonts/hershey/HersheySerifBoldItalic.svg"),
    ),
    (
        "HersheySerifMed",
        include_bytes!("../fonts/hershey/HersheySerifMed.svg"),
    ),
    (
        "HersheySerifMedItalic",
        include_bytes!("../fonts/hershey/HersheySerifMedItalic.svg"),
    ),
];

/// The Hershey Fonts notice that ships with the font data, for the packages and the front ends.
pub const HERSHEY_NOTICE: &str = include_str!("../fonts/hershey/HERSHEY-NOTICE.txt");

/// The built-in font of `stem`, if there is one.
pub fn font(stem: &str) -> Option<&'static [u8]> {
    FONTS.iter().find(|(s, _)| *s == stem).map(|(_, b)| *b)
}

/// The stems of the built-in fonts, for messages.
pub fn stems() -> Vec<&'static str> {
    FONTS.iter().map(|(s, _)| *s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_font_reads_and_draws_the_alphabet() {
        let mut names: Vec<&str> = stems();
        names.sort_unstable();
        assert_eq!(names, stems(), "in name order");
        assert_eq!(FONTS.len(), 9);
        for (stem, bytes) in FONTS {
            let f = pathcraft_import::font::svg_font::read(bytes)
                .unwrap_or_else(|e| panic!("{stem}: {e}"));
            for c in ('A'..='Z').chain('a'..='z').chain('0'..='9') {
                assert!(f.has(c), "{stem}: {c}");
            }
            // The notice ships inside each file, as its licence asks.
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(
                text.contains("James Hurt") && text.contains("NTIS"),
                "{stem}"
            );
        }
        assert!(HERSHEY_NOTICE.contains("Dr.\n                A. V. Hershey"));
        assert!(font("HersheySans1").is_some() && font("nope").is_none());
    }
}
