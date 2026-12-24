# 49-hex-bar

A hex bar 6 mm across flats and 8 mm long, faced from round stock 8 mm in diameter on the A
axis of the library's 4-axis LinuxCNC mill (`machines/generic-linuxcnc-4axis-400x300.json`),
with a 6 mm end mill: one facing at each of six index positions 60° apart, each down to the
part's face in its operation frame (no `heights.bottom`: the part's top there, from its
vertices turned into the frame). `part.stl` is generated in code (`crate::corpus_rotary`,
`ENTRIES_ROTARY` in `crates/engine/src/corpus_tests.rs`) and is the setup's `verify_part`.

It is M6's exit criterion part: the oracle judges it on the tri-dexel stock with its own
kinematics and the clearance cylinder, and reports the coverage of every face
(`coverage_by_face`), whose lowest value has its floor (`min_face_coverage_pct`). Its program
with a fault put in, an index rotation below the clearance cylinder and an A word past a
limited range, is caught at the fault's line (`crates/engine/src/corpus_rotary_tests.rs`).
The bar is small because a facing at an angle that is not a quarter turn sweeps the tri-dexel
stock along a tilted axis, the oracle's slowest case (D111).
