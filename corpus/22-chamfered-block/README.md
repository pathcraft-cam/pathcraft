# 22-chamfered-block

A 60 × 40 × 12 mm block whose four top edges are bevelled 2 mm wide at 45°. Both files are
generated in code (`ENTRIES_CONE` in `crates/engine/src/corpus_tests.rs`): `part.dxf` is the
block's outline, the contour the operation follows; `part.stl` is the finished shape with
mitred bevel corners (`chamfered_block`), which the setup names as its `verify_part`, since a
part derived from a drawing has no bevel.

`chamfer` with a 12 mm, 90° chamfer mill (2 mm tip flat): the bevel in two passes of 1 mm, the
tip 0.5 mm below the bevel's lower end, so the tool centre runs 1.5 mm outside the walls and
the flank cuts the edge. The stock is the block itself; the tool comes down beside it.

It is the corpus part of the cone cutters: the oracle sweeps the chamfer mill's cone and judges
the bevel on its 0.01 mm cells (oracle.md §3).
