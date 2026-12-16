//! The single-line font of the engraved-text corpus part (`corpus/36-engrave-text`), generated
//! in code: fonts are never committed (golden rule 8), so the tests and `cargo xtask` write it
//! under the build directory ([`CORPUS_FONTS_DIR`]) before they run the part, and point
//! `PATHCRAFT_FONTS_DIR` there. It is PathCraft's own: a few capitals of straight strokes, in
//! the units of an SVG 1.1 font (1000 to the em, y up, the baseline at 0, capitals 700 tall).
//!
//! Included by `xtask` through `#[path]`, so it uses nothing outside `std`.

/// The font's file stem, as the corpus job names it.
pub const CORPUS_FONT_STEM: &str = "pathcraft-corpus-lines";
/// Where the font is written, relative to the repository root, and the file there.
pub const CORPUS_FONTS_DIR: &str = "target/corpus-fonts";
/// The height of the font's capitals (font units).
pub const CAP: f64 = 700.0;

/// A glyph: its character, its advance and its strokes (open polylines), in font units.
pub type Glyph = (char, f64, &'static [&'static [(f64, f64)]]);

/// The font's glyphs.
pub const GLYPHS: &[Glyph] = &[
    (' ', 300.0, &[]),
    (
        'E',
        550.0,
        &[
            &[(450.0, 700.0), (100.0, 700.0), (100.0, 0.0), (450.0, 0.0)],
            &[(100.0, 350.0), (400.0, 350.0)],
        ],
    ),
    (
        'T',
        600.0,
        &[
            &[(50.0, 700.0), (550.0, 700.0)],
            &[(300.0, 700.0), (300.0, 0.0)],
        ],
    ),
    (
        'X',
        600.0,
        &[
            &[(50.0, 700.0), (550.0, 0.0)],
            &[(550.0, 700.0), (50.0, 0.0)],
        ],
    ),
];

/// The font as an SVG 1.1 font file.
pub fn corpus_font() -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\">\n<defs>\n\
         <font id=\"pathcraft-corpus-lines\" horiz-adv-x=\"500\">\n\
         <font-face font-family=\"PathCraft corpus lines\" units-per-em=\"1000\" \
         cap-height=\"700\" ascent=\"800\" descent=\"-200\"/>\n",
    );
    for (c, advance, strokes) in GLYPHS {
        let mut d = String::new();
        for stroke in strokes.iter() {
            for (k, (x, y)) in stroke.iter().enumerate() {
                d.push_str(&format!("{}{x} {y}", if k == 0 { "M" } else { "L" }));
            }
        }
        s.push_str(&format!(
            "<glyph unicode=\"{c}\" horiz-adv-x=\"{advance}\" d=\"{d}\"/>\n"
        ));
    }
    s.push_str("</font>\n</defs>\n</svg>\n");
    s
}

/// Writes the font to `<root>/`[`CORPUS_FONTS_DIR`] (through a temporary file, so concurrent
/// writers never leave a partial file) and returns the directory.
pub fn write_corpus_font(root: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let dir = root.join(CORPUS_FONTS_DIR);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{CORPUS_FONT_STEM}.svg"));
    let font = corpus_font();
    if std::fs::read(&path).is_ok_and(|b| b == font.as_bytes()) {
        return Ok(dir);
    }
    let (tmp, mut file) = claim_temporary(&dir)?;
    let filled = std::io::Write::write_all(&mut file, font.as_bytes());
    // Closed before the rename, which Windows refuses on an open file.
    drop(file);
    let written = filled.and_then(|()| std::fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map(|()| dir)
}

/// How many temporary names [`claim_temporary`] tries before it gives up.
const TEMPORARY_NAMES: u32 = 64;

/// Creates a temporary file beside the font that no other writer holds: the first of
/// [`TEMPORARY_NAMES`] numbered names that does not exist yet, created with `create_new`, so
/// the file system, not a process or thread id, keeps concurrent writers apart. It needs no
/// process id, which panics on WASI (the golden run under wasmtime, `cargo xtask golden --wasi`).
fn claim_temporary(dir: &std::path::Path) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    for n in 0..TEMPORARY_NAMES {
        let tmp = dir.join(format!("{CORPUS_FONT_STEM}.svg.{n}.tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!(
            "{} temporary font files {CORPUS_FONT_STEM}.svg.*.tmp exist in {}; remove them",
            TEMPORARY_NAMES,
            dir.display()
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer whose first temporary names are taken (another writer's, or left by a crash)
    /// still writes the font, and leaves the other names alone.
    #[test]
    fn a_taken_temporary_name_is_skipped() {
        let root = std::env::temp_dir().join(concat!(
            "pathcraft-test-font-taken-",
            env!("CARGO_CRATE_NAME")
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join(CORPUS_FONTS_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let taken = dir.join(format!("{CORPUS_FONT_STEM}.svg.0.tmp"));
        std::fs::write(&taken, "another writer").unwrap();
        assert_eq!(write_corpus_font(&root).unwrap(), dir);
        let font = std::fs::read_to_string(dir.join(format!("{CORPUS_FONT_STEM}.svg"))).unwrap();
        assert_eq!(font, corpus_font());
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "another writer");
        assert!(!dir.join(format!("{CORPUS_FONT_STEM}.svg.1.tmp")).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every name taken: an error that says what to remove, never a panic or a partial font.
    #[test]
    fn every_temporary_name_taken_is_an_error() {
        let root = std::env::temp_dir().join(concat!(
            "pathcraft-test-font-all-taken-",
            env!("CARGO_CRATE_NAME")
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join(CORPUS_FONTS_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..TEMPORARY_NAMES {
            std::fs::write(dir.join(format!("{CORPUS_FONT_STEM}.svg.{n}.tmp")), "x").unwrap();
        }
        let e = write_corpus_font(&root).unwrap_err();
        assert!(e.to_string().contains("remove them"), "{e}");
        assert!(!dir.join(format!("{CORPUS_FONT_STEM}.svg")).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
