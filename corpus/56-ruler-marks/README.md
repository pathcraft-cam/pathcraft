# 56-ruler-marks

The tick marks of the ruler burnt with a laser (M2m.14): the `marks` setup of
[`55-ruler`](../55-ruler/README.md)'s job, so this part has no job and no file of its own
(`expect.json` names the job and the setup).

- `ticks`: `laser_line` with `onto` burns the eleven ticks of the drawing with a 5 W diode
  laser (0.2 mm spot, 20 mm focus distance) at 50 % power, projected along Z onto the ruler:
  each tick runs up the front slope, and the three long ones (x = 10, 60, 110) go on over the
  slope's top edge 3 mm onto the flat top. The focus follows the surface with a tolerance of
  0.3 mm; at the 1200 mm/min beam feed the slope needs 600 mm/min along Z, within the Z axis's
  800 mm/min.

Judged by the oracle's laser checks (oracle.md §2b) against the drawing. It does not run on
FluidNC, LinuxCNC or Smoothieware, whose dialects have no laser output.
