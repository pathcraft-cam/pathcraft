# 36-engrave-text

A line of text, `TEXT`, engraved into a 40 × 20 × 5 mm plate (`engrave` with `geometry.text`,
M5.4, D78): capitals 6 mm tall, 0.6 mm apart, centred on (20, 7), 0.2 mm deep with a sharp 90°
V-bit, so each line is 0.4 mm wide at the surface.

The font, `pathcraft-corpus-lines`, is PathCraft's own: four glyphs of straight strokes in an
SVG 1.1 font, generated in code (`crates/engine/src/test_font.rs`). Fonts are never committed
(golden rule 8): the corpus tests and `cargo xtask verify-corpus` write it to
`target/corpus-fonts/` before they run the part and set `PATHCRAFT_FONTS_DIR` there.

`part.stl` is a 3D model of the engraved plate, generated in code without the strategy and
without the engine's text layout, and the setup's `verify_part`: the reference derives no part
for an engraving. The generator places every stroke by its own arithmetic on the font's data
(scale, advances, spacing, centring), and models each V-groove as a stair of 20 steps of
0.01 mm that holds the true groove, as `29-engrave-plate` does.
`c36_engrave_text_faults_are_gouges` (`crates/engine/src/corpus_tests.rs`) checks that the model
catches the text laid out 0.05 mm off, scaled, spaced, aligned or worded otherwise, and a line
cut too deep.
