# 41-pocket-on-faces

A 60 × 40 × 12 mm plate with a 30 × 20 mm pocket 6 mm deep (its floor at z 6), from stock the
size of the plate. `part.stl` is generated in code (`ENTRIES_FACES` in
`crates/engine/src/corpus_tests.rs`), and the setup machines it as the finished shape.

`pocket` on a picked face (M2j.4): the selection names the pocket's floor by one of its
triangles (`geometry.select.faces`, a mesh's planar face), with the file's `faces_sha256`. The
floor gives the pocket's region and its depth, so the operation has no drawing and no
`heights.bottom`; a 6 mm end mill clears it at a step-down of 2 mm. The square corners the round
tool cannot reach are `unreachable` warnings.

It is the corpus part of a pocket on picked faces (architecture §3, "Picked faces of 2.5D
operations"); the oracle judges the program against the part itself.
