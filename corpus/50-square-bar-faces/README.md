# 50-square-bar-faces

A 24 mm square bar 48 mm long on the A axis of the library's 4-axis LinuxCNC mill, with a
16 × 10 mm pocket 3 mm deep and 4 mm corner radii on each of its four long faces, from stock
the size of the bar. Each face's pocket is cut at its index position (A = 0, 90, 180 and 270)
with a 6 mm end mill from one drawing, `part.dxf`, which every operation reads in its own
operation frame (D65); `part.stl`, the bar with its four pockets, is the setup's `verify_part`.
Both are generated in code (`featured_bar` and `featured_bar_dxf` in
`crates/engine/src/corpus_rotary.rs`).

It is the corpus part of 2D operations on the faces of a rotary setup. Each pocket is cut in
one level, and the holes the roadmap names on the faces are not there yet: on the tri-dexel
stock the oracle blocks a re-entry rapid tangent to a pocket's wall and a drill's rapid
retract out of a hole the size of the tool (oracle issue #140); both come with its fix.
