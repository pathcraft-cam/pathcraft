# 45-chamfer-edges

A 60 × 40 × 12 mm block, its vertical edges rounded to 6 mm, with a 16 mm hole through it at
(30, 20). Both files are generated in code (`ENTRIES_EDGES` in
`crates/engine/src/corpus_tests.rs`): `part.step` is the solid
(`pathcraft_import::step::block_file`: planar faces, quarter-cylinder corners and the hole's
cylinder, bounded by lines and circles); `part.dxf` is its outline and its hole, drawn at the
top.

`walls` and `bore` cut the block from the box stock with a 6 mm end mill along the drawing: the
outline outside and the hole as a pocket, through in passes of 3 mm. Two chamfers then pick
their edges on the solid (D137, `select: edges` with the faces' hash): `outline` the eight
edges of the top outline, bevelled outside; `hole` the hole's top edge, bevelled inside. Each
is 1.5 mm wide at 45° with a 12 mm, 90° chamfer mill (2 mm tip flat), in two passes of 1 mm,
the tip 0.5 mm below the bevel's lower end.

The setup's `verify_part` is the block: the reference bevels its picked edges as the job says
(M2j.15) and the oracle judges the cut against that shape.
