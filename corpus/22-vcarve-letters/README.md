# 22-vcarve-letters

A drawing V-carved with a 60° V-bit (M5.7): the block letters P and C, 14 mm high with 3 mm
strokes (the P's counter is an island), and a five-pointed star, on a 44 × 22 × 6 mm plate.
The tool follows the regions' medial axes at the depth where the bit is as wide as the region:
2.6 mm along the strokes, up to the top in every sharp corner, 4.2 mm at the star's centre.

- `part.dxf`: the drawing.
- `part.stl`: the plate with the drawing carved into it, the setup's `verify_part`. Its carved
  surface is d / tan 30° below the top where the outline is d away, built by `carved_plate` in
  `crates/engine/src/corpus_tests.rs` from the regions' medial axes, not from the strategy;
  `the_carved_letters_model_is_the_analytic_v` checks it against the distance to the outline
  measured directly.

What it checks: the oracle sweeps the V-bit along the program and finds no gouge in the model's
walls (on the 0.01 mm cells of the engraving region too) and nothing left on them; reflex
corners (the C, the P's counter, the star) make the path curve and change depth along a move.
A drawing has no derived part for V-carving, so the job names its `verify_part`.
