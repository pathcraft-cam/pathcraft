# 37-laser-dome

A drawing burnt on a curved surface with a laser (`laser_line` with `onto`, M5.15): a block of
60 × 40 mm, 4 mm high, whose top rises within 25 mm of (30, 20) as a paraboloid to 10 mm at its
centre (25.6° steep at its rim). The dome (`dome.stl`) and the drawing (`part.dxf`) are
generated in code (`ENTRIES_LASER_PROJECTED` in `crates/engine/src/corpus_tests.rs`); the job
burns with a 5 W diode laser (0.2 mm spot, 20 mm focus distance) on the GRBL router with a
laser module.

- `wave`: `laser_line` burns an open wave of four half arcs across the dome, from the flat top
  on one side over the dome's centre to the other, once at 40 % power.
- `ring`: `laser_line` burns a circle of radius 12 about the dome's centre in two passes at
  60 %, the focus lowered 0.2 mm below the surface after the first, joined by a focus step with
  the beam off.

Both are projected along Z onto the dome: the focus follows its surface under the curves, with
a focus tolerance of 0.3 mm. At the 1500 mm/min beam feed the steepest slope needs about
650 mm/min along Z, within the Z axis's 800 mm/min, so the focus stays on the surface and the
run has no warning. The program is posted in GRBL's laser mode and judged by the oracle's laser
checks (oracle.md §2b) against the drawing: a move along Z changes the focus height, which may
follow a surface, the head stays above the stock, and every burn lies on the drawing. It does
not run on FluidNC or LinuxCNC, whose dialects have no laser output.
