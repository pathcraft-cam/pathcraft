# 35-laser-tag

An 80 × 50 × 3 mm plywood tag burnt with a 5 W diode laser (0.2 mm spot, 20 mm focus distance)
on the GRBL router with a laser module, at a fixed focus height on the sheet's top. The drawing
is generated in code (`ENTRIES_LASER` in `crates/engine/src/corpus_tests.rs`): the tag's outline
with 4 mm corners, a hanging hole of radius 3, a ring of radii 12 and 5, and an open wave of
two half arcs and a line.

- `wave`: `laser_line` engraves the wave once at 40 % power.
- `ring`: `laser_fill` fills the ring at 35 % with raster lines at 45° (the default spacing,
  half the spot), 1.5 mm of overscan at the beam off at both ends of each line.
- `cut`: `laser_line` cuts the hole and the outline through in three passes at 90 %, the focus
  lowered 1 mm after each, joined by focus steps with the beam off.

It is the corpus part of the laser: the program is posted in GRBL's laser mode and judged by the
oracle's laser checks (oracle.md §2b) against the drawing the operations select: the beam off on
every rapid and at the end, the power within the machine's range, the head against the stock,
no burn off the drawing, and how much of the drawing is burnt. It does not run on LinuxCNC,
whose dialect has no laser output.
