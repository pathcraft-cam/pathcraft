# 45-chamfer-edges

A 60 × 40 × 12 mm block, its vertical edges rounded to 6 mm, with a 16 mm hole through it at
(30, 20). `part.step` is generated in code (`ENTRIES_EDGES` in
`crates/engine/src/corpus_tests.rs`, `pathcraft_import::step::block_file`): planar faces,
quarter-cylinder corners and the hole's cylinder, bounded by lines and circles.

Two chamfers pick their edges on the solid (D137, `select: edges` with the faces' hash):
`outline` the eight edges of the top outline, bevelled outside; `hole` the hole's top edge,
bevelled inside. Each is 1.5 mm wide at 45° with a 12 mm, 90° chamfer mill (2 mm tip flat), in
two passes of 1 mm, the tip 0.5 mm below the bevel's lower end. The stock is the block itself.

The setup's `verify_part` is the block: the reference bevels its picked edges as the job says
(M2j.15) and the oracle judges the cut against that shape.
