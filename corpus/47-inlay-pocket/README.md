# 47-inlay-pocket

The pocket (female) half of a V-carved inlay (M5.41, D79). One job holds both boards; this part
runs the setup `pocket-board`, and [`48-inlay-plug`](../48-inlay-plug/README.md) runs
`plug-board` from this same `job.json`.

- `part.dxf`: the design, a block letter A whose triangular counter stands as an island and a
  four-pointed star with points of 44°, every corner sharp, drawn in code (`inlay_design` in
  `crates/engine/src/corpus_tests.rs`, no font). It lies at (3.5, 2) on the 64 × 40 × 10 mm
  board (`design`) and, for the plug, mirrored about the board's middle (`design-mirrored`).
- `pocket-clear` and `pocket-corners`: a 3 mm and a 1 mm (`rest`) end mill clear the floor,
  each a `pocket` with `clears: "pocket"`, which takes the carving's drawing, floor and wall
  allowance (2 mm · tan 30°).
- `pocket`: a flat-bottom `vcarve` 2 mm deep (`Df`) with a sharp 60° V-bit, which carves the
  floor's acute corners with its tip.

There is no `verify_part`: the oracle judges the program against the part the reference derives
from the drawing and the operations (D113).

What it checks: the pocket an inlay's plug is fitted to, an island inside it, and corners no
round tool reaches. The fit of the two halves is `the_inlay_plug_fits_its_pocket` (engine).
