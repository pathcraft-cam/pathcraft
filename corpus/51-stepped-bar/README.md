# 51-stepped-bar

A bar 40 mm long and 20 mm across on the A axis of the library's 4-axis LinuxCNC mill: a body
12 mm thick with two ribs across its top (to 8 and 10 mm above the axis) and a long one across
its bottom (to 8 mm below it). From 20 mm square stock, a 6 mm end mill clears it by z-level
roughing at a step-down of 2 mm from A = 0 and again from A = 180, where the rib below stands
on top. Every rib and slot is 8 mm long and runs across the whole bar, and every level lies on
a step down from the stock's faces. `part.stl` is generated in code (`stepped_bar` in
`crates/engine/src/corpus_rotary.rs`).

It is the corpus part of a 3D part machined from two sides of a rotary setup: the oracle judges
both index positions on one tri-dexel stock against the part. Bosses narrower than the bar, with
corners of stock beside them that the tool leaves for small clean-up passes, wait on oracle
issue #140 (the retract from such a pass is judged over the tool's box).
