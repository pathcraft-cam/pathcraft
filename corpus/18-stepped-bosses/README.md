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

The 0.3 mm the job leaves beside the bosses' walls is part of the target: the allowance, a whole
number of cells, is dilated in whole cells, so the cells exactly 0.3 mm from a part cell's centre
belong to it (D84). The floors hold the run at no leftover and full coverage.
