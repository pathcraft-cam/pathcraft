# 33-engrave-barrel

Two lines of a drawing engraved into a curved surface (`engrave` with `onto`, M5.14): a block of
40 × 30 mm whose top is a cylinder of radius 30 mm about a line along X (its crown 12 mm high,
30° steep at its long edges).

- `finish`: a 6 mm ball raster (`dropcutter`, 0.4 mm stepover) shapes the barrel from the stock
  box.
- `lines`: a sharp 60° V-bit engraves the drawing (`part.dxf`, a closed rectangle from (8, 3)
  to (32, 27)) 0.2 mm deep into the barrel (`barrel.stl`), projected along Z: its long sides
  along the barrel on its 24° slopes, its short sides across it from slope to slope over the
  crown. The bit rides on the barrel's drop-cutter surface lowered by the depth, so it never
  cuts deeper than 0.2 mm below the surface along Z; the barrel is nowhere steeper than the
  bit's flank, so its tip touches the surface and the line is 0.231 mm wide (`cut_width`).

`part.stl` is a 3D model of the engraved barrel, generated in code without the strategy and
without the tool crate (`engraved_barrel` in `crates/engine/src/corpus_tests.rs`), and the
setup's `verify_part`: the barrel's top lowered to the cone swept along the rectangle with its
tip on the analytic cylinder less the depth, on a grid fine across the rectangle's sides, each
side on a grid line. The oracle judges the V-bit on its 0.01 mm cone cells.
`c23_engrave_barrel_faults_are_gouges` checks that the model catches a line cut too deep or
beside its curve, and `projected_tests` that no point of the bit cuts deeper than 0.2 mm (plus
the 0.002 mm chord tolerance) below the barrel along Z.
