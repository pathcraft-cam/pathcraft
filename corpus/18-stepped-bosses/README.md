# 18-stepped-bosses

A 70 × 50 × 5 mm plate with two stepped bosses, generated in code as a closed mesh of
rectangular columns (`columns` in `crates/engine/src/corpus_tests.rs`): around (20, 25) three
steps of 30 × 30 mm to z 10, 18 × 18 mm to z 15 and 8 × 8 mm to z 20; around (53, 25) two steps
of 16 × 24 mm to z 9 and 8 × 12 mm to z 13. Every wall is vertical and every top flat.

Z-level roughing (`zlevel`) from 21 mm stock with a 6 mm end mill at step-down 2 mm, leaving
0.3 mm (`allowance_xy` and `allowance_z`): a level sits 0.3 mm above every flat top, and the walls
keep 0.3 mm. The M3 exit criterion's test
`zlevel_roughing_leaves_0_3_mm_allowance_on_every_corpus_3d_part_with_no_gouge`
(`crates/engine/src/corpus_3d_tests.rs`) measures the allowance exactly against the mesh.

The oracle reports leftover along the bosses' walls up to their height: the 0.3 mm the job
leaves beside a wall is part of the target only where a cell centre lies within 0.3 mm of a
*part cell's centre*, and a wall on a cell boundary puts the outermost strip of the allowance
just past that (the target's half-cell blind spot, `blind_spot` in the report). The floors hold
these warnings as measured.
