# 16-linuxcnc-plate

An 80 × 50 mm plate with 6 mm corner radii and a 40 × 20 mm pocket with 4 mm corner radii,
on a LinuxCNC mill (`machines/generic-linuxcnc-400x300.json`), with a 6 mm end mill: the
pocket is cut 3 mm deep, entered by a helix of 2 mm radius, then the outline is profiled from
outside 6 mm deep in three levels with arc leads of 2 mm radius in and out, on the waste side.
The stock is 1.5 mm larger on every side, so the cutter clears all of it.

It exercises the LinuxCNC post (M1.13): the preamble sets `G61` (exact path, D29), the helix
turns and the lead arcs are written as `G2`/`G3` quarters with incremental `I`/`J`, and the
oracle reads the program with the RS274NGC profile.
