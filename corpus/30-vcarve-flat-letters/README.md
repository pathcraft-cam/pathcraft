# 30-vcarve-flat-letters

V-carving with a flat bottom (M5.8): the block letters P and C, 24 mm high with 6 mm strokes
(the P's counter is an island), carved 2 mm deep into a 46 × 34 × 8 mm plate. Three
operations, the pairing `vcarve.flat_bottom` documents:

- `clear`: a pocket with a 3 mm end mill down to the floor, with `allowance_xy` of
  2 · tan 30° = 1.1547 mm, which keeps it off the sloped walls;
- `corners`: a `rest` pocket with a 1 mm end mill, for the floor's corners the 3 mm tool left;
- `carve`: `vcarve` with `flat_bottom` and a 60° V-bit: along the outline's offset curve with
  its tip on the floor, and up the centre line into every corner.

- `part.dxf`: the drawing.
- `part.stl`: the plate with the carving, the setup's `verify_part`: min(2, d / tan 30°) below
  the top where the outline is d away, built by `carved_plate` in
  `crates/engine/src/corpus_tests.rs` from the regions' medial axes, not from the strategy;
  `the_flat_and_sharp_models_are_the_analytic_v` checks it against the distance to the outline
  measured directly.

What it checks: three tools on one model: no gouge in the walls or the floor, the walls at
the analytic V depth, and what stays in the floor's corners (a 0.5 mm fillet under the walls'
slope, less than the smallest piece a plan reports) as the oracle's leftover.
