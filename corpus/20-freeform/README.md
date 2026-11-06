# 20-freeform

A smooth freeform surface on a 60 × 40 mm base, generated in code (`freeform` and
`height_field` in `crates/engine/src/corpus_tests.rs`): a 4 mm plate with an elliptical bump
9 mm high and a round bump 6 mm high, `h·(1 − q)²` inside each ellipse `q < 1`, which meet in a
saddle; sampled on a 2 mm grid, with side walls and a bottom.

Z-level roughing (`zlevel`) from 16 mm stock with a 6 mm end mill at step-down 2 mm, leaving
0.3 mm. On the bumps the levels leave terraces up to the step-down above the allowance, which
the oracle reports as leftover (roughing declares no scallop); the floors hold the coverage and
leftover as measured. Where a bump meets the plate tangentially the material at the last level
is narrower than the tool, which the strategy reports (`unreachable`). The M3 exit criterion's
test `zlevel_roughing_leaves_0_3_mm_allowance_on_every_corpus_3d_part_with_no_gouge`
(`crates/engine/src/corpus_3d_tests.rs`) measures the allowance exactly against the mesh.
