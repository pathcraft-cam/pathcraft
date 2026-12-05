# 33-engrave-barrel

Two lines of a drawing engraved into a curved surface (`engrave` with `onto`, M5.14): a block of
40 × 30 mm whose top is a cylinder of radius 30 mm about a line along X (its crown 12 mm high,
30° steep at its long edges).

- `finish`: a 6 mm ball raster (`dropcutter`, 0.4 mm stepover) shapes the barrel from the stock
  box.
- `lines`: a 1 mm ball engraves the drawing (`part.dxf`) 0.2 mm deep into the barrel
  (`barrel.stl`), projected along Z: a line along the barrel on its 12° slope (y = 9) and a line
  across it from slope to slope over the crown (x = 16). The tool rides on the barrel's
  drop-cutter surface lowered by the depth, so it never cuts deeper than 0.2 mm below the
  surface along Z, uphill as downhill.

`part.stl` is a 3D model of the engraved barrel, generated in code without the strategy and
without the tool crate (`engraved_barrel` in `crates/engine/src/corpus_tests.rs`), and the
setup's `verify_part`: the barrel's top lowered to where the ball's sphere reaches with its
centre on the analytic offset of the cylinder, on a grid fine across the lines.
`c23_engrave_barrel_faults_are_gouges` checks that the model catches a line cut too deep or
beside its curve.
