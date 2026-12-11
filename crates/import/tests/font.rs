//! The font fuzz target's seed (`fuzz/seeds/font`). Fonts are never committed (golden rule 8),
//! so the seed is an SVG document without a font: the fuzzer grows fonts from it and from the
//! SVG and Hershey structure it finds.

use pathcraft_import::font;

#[test]
fn the_fuzz_seeds_are_current() {
    let seed = "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"><defs/></svg>\n";
    assert!(matches!(
        font::svg_font::read(seed.as_bytes()),
        Err(font::FontError::NoFont { .. })
    ));
    assert!(font::hershey::read(seed.as_bytes()).is_err());
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/font/no-font.svg");
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, seed).unwrap();
    }
    assert!(
        std::fs::read(&path).is_ok_and(|b| b == seed.as_bytes()),
        "{} is out of date; regenerate it with PATHCRAFT_BLESS=1",
        path.display()
    );
}
