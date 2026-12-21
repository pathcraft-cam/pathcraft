# 40-profile-walls

A 60 × 40 × 10 mm plate with a 20 × 20 mm pocket 4 mm deep in its middle, generated in code
(`ENTRIES_PICKED` in `crates/engine/src/corpus_tests.rs`, `profile_walls_plate`), on stock
1.5 mm larger on every side, so the 6 mm end mill clears all of it.

`profile` on picked faces (M2j.5, D134): the job picks the plate's four outer walls on the STL,
each by one of its triangles (36, 46, 52 and 62). The walls close into one loop, which gives the
side (`outside`) and the bottom (their lowest point, the plate's underside), so the job sets no
`heights.bottom`. The cut runs round the loop in 2.5 mm levels.

The oracle's target is the picked walls (D135): the pocket, which the profile does not cut, is
`unselected_leftover`. The job has no tabs: on a 3D part the frame of stock that tabs hold to
would be leftover beside the part. Tabs on picked walls are tested in `strategy::profile`
(`walls_tests`, the walls planned as the drawing of their outline) and by the reference
(`reference::tabs`).
