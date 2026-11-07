# 19-thin-wall

A wall 0.8 mm thin, 28 mm long and 16 mm high on a 60 × 40 × 4 mm plate, generated in code as a
closed mesh of rectangular columns (`columns` in `crates/engine/src/corpus_tests.rs`).

Z-level roughing (`zlevel`) from 21 mm stock with a 6 mm end mill at step-down 2 mm, leaving
0.3 mm on every side: the wall stands 1.4 mm thick after roughing, and nothing is cut from it.
The M3 exit criterion's test
`zlevel_roughing_leaves_0_3_mm_allowance_on_every_corpus_3d_part_with_no_gouge`
(`crates/engine/src/corpus_3d_tests.rs`) measures the allowance exactly against the mesh.

As on `18-stepped-bosses`, the oracle reports the outermost 0.05 mm strip of the allowance
beside the wall as leftover up to the wall's height (the target's half-cell blind spot); the
floors hold these warnings as measured.
