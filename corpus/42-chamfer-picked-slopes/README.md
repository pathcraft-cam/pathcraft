# 42-chamfer-picked-slopes

The finished block of `28-chamfered-block` (60 × 40 × 12 mm, its four top edges bevelled 2 mm
wide at 45°, generated in code: `chamfered_block` in `crates/engine/src/corpus_tests.rs`) as a
3D part, with its four bevel faces picked (`select: faces`, each named by its first triangle).

`chamfer` reads the edge, the width and the side from the picked faces (M2j.6): the band of
bevel faces runs round the block, its lower loop is the edge at 10 mm, 2 mm wide, outside.
The 12 mm, 90° chamfer mill (2 mm tip flat) cuts it in two passes of 1 mm, the tip 0.5 mm below
the bevel's lower end, with no drawing. The job's values agree with the faces, so it plans
without warnings; the setup is judged against the part itself.
