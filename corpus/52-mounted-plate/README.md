# 52-mounted-plate

The plate of `16-linuxcnc-plate` (an 80 × 50 mm outline with 6 mm corner radii and a 40 ×
20 mm pocket) on the table of the library's 4-axis LinuxCNC mill, whose A unit is fixed and
so always mounted (D44): a 3-axis job on a machine with a rotary axis. The pocket is entered
by a helix and the outline profiled from outside, as in part 16.

The unit's body is a keep-out in machine coordinates: linking keeps the rapids out of it and
the oracle checks the program against it as a machine-frame fixture; the program stays clear
of it. A stays at 0 and is never written. `part.dxf` is generated in code (`ENTRIES_ROTARY` in
`crates/engine/src/corpus_tests.rs`).
