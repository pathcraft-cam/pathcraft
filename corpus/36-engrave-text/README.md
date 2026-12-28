# 36-engrave-text

A line of text, `TEXT`, engraved into a 40 × 20 × 5 mm plate (`engrave` with `geometry.text`,
M5.4, D78): size 6, 0.6 mm apart, centred on (20, 7), 0.2 mm deep with a sharp 90° V-bit, so
each line is 0.4 mm wide at the surface.

The font is `HersheySans1`, one of the nine Hershey fonts built into PathCraft (D153,
`crates/engine/fonts/hershey/`), so the part runs without `PATHCRAFT_FONTS_DIR`. The font states a cap
height of 500 units and draws its capitals 662 units tall; the size is the stated cap height, so
the capitals come out 6 × 662 / 500 ≈ 7.9 mm tall.

`part.stl` is a 3D model of the engraved plate, generated in code without the strategy and
without the engine's text layout, and the setup's `verify_part`: the reference derives no part
for an engraving. The generator reads the font file by plain string scanning, not the engine's SVG font reader,
and places every stroke by its own arithmetic on that data (scale, advances, spacing, centring), and models each V-groove as a stair of 20 steps of
0.01 mm that holds the true groove, as `29-engrave-plate` does.
`c36_engrave_text_faults_are_gouges` (`crates/engine/src/corpus_tests.rs`) checks that the model
catches the text laid out 0.05 mm off, scaled, spaced, aligned or worded otherwise, and a line
cut too deep.
