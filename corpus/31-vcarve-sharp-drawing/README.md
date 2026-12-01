# 31-vcarve-sharp-drawing

A drawing with sharp corners V-carved with a 90° V-bit (M5.8): a four-pointed star (points
of 41°) and an arrow (64° at its tip, 58° at its barbs, two reflex corners where the shaft
meets the head), on a 70 × 36 × 10 mm plate. The tool follows the medial axes at the depth
where the bit is as wide as the region, up to the top in every sharp corner and 6.06 mm deep
in the arrow's head, in passes 2 mm apart.

- `part.dxf`: the drawing.
- `part.stl`: the plate with the drawing carved into it, the setup's `verify_part`, built by
  `carved_plate` in `crates/engine/src/corpus_tests.rs` from the regions' medial axes, not from
  the strategy; `the_flat_and_sharp_models_are_the_analytic_v` checks it against the distance
  to the outline measured directly.

What it checks: acute corners stay sharp (no gouge beside them, nothing left in them), the
curved centre lines around the reflex corners, and the passes of `heights.step_down`.
`32-vcarve-flat-drawing` carves the same drawing with a flat bottom.
