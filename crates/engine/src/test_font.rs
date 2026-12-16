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
    let tmp = dir.join(format!(
        "{CORPUS_FONT_STEM}.svg.{}.{:?}.tmp",
        writer_tag(),
        std::thread::current().id()
    ));
    std::fs::write(&tmp, font)?;
    std::fs::rename(&tmp, &path)?;
    Ok(dir)
}

/// What tells this process's temporary file from another's. `std::process::id` panics on WASI
/// (the golden run under wasmtime, `cargo xtask golden --wasi`), so there the time stands in.
#[cfg(not(target_family = "wasm"))]
fn writer_tag() -> u128 {
    u128::from(std::process::id())
}

/// What tells this process's temporary file from another's. `std::process::id` panics on WASI
/// (the golden run under wasmtime, `cargo xtask golden --wasi`), so there the time stands in.
#[cfg(target_family = "wasm")]
fn writer_tag() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}
