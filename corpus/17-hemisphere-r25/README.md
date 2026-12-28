# 17-hemisphere-r25

A hemisphere R25 on a 54 × 54 × 10 mm block, centred on the origin, generated in code as lat-long
quads (`hemisphere_r25` in `crates/engine/src/corpus_tests.rs`): 66 rings at equal polar steps
of 264 points each, every edge at most 0.6 mm long, so that the mesh lies within about
0.002 mm of the sphere.

The corpus job roughs the part from 36 mm stock and then finishes it with the steep-and-shallow
job of D53. The rough (`zlevel` with adaptive passes) takes an 8 mm three-flute end mill level by
level at step-down 2 mm and stepover 0.3, leaving 0.4 mm, and reaches into the 2 mm gap between
the dome and the stock's sides from outside the stock; offset passes stay inside it and leave
there what the ball cannot reach. A 6 mm ball then finishes by raster (`dropcutter`) at stepover
1.0 mm where the part is shallower than 45° and waterline at step-down 0.8 mm where it is
steeper, down to the block top, so that it removes the allowance and the rough's terraces (at
most 2.4 mm normal to the dome, near its top) instead of the 26 mm of stock. Between them the
8 mm end mill finishes the dome's foot by waterline (`foot`, step-down 0.15 mm, from the block
top to 2.7 mm above it): in the corner between the dome and the block top the ball leaves its
own fillet, up to 2 mm high, which the end mill's flat bottom and straight side reach, and at
that step its terraces stand less than 0.02 mm off the sphere. The foot and both finishing
operations link with keep-down moves (`retract: keep_down`, D77): the raster stays down across
the steep ring it leaves out, and each waterline from one level to the next. Its floors hold the
coverage within scallop_max + tol and the leftover as measured.

The M3 exit criteria are tested on this part (`crates/engine/src/corpus_3d_tests.rs`):

- `waterline_loop_radii_on_the_hemisphere_match_the_analytic_circles_at_ten_levels`: the
  job's waterline (generated only).
- `the_d53_job_on_the_hemisphere_r25_leaves_the_analytic_scallop_and_covers_99_percent`: the
  job's finishing from fresh stock (without the rough) judged by the oracle, the scallop near
  the top held to the closed form.
- `zlevel_roughing_leaves_0_3_mm_allowance_with_no_gouge`: Z-level roughing of this part, a
  job the tests build from this one (`hemisphere_rough_job`: a 6 mm end mill at step-down
  2 mm, leaving 0.3 mm), judged by the oracle and its allowance measured exactly against the
  mesh. The corpus jobs of `18-stepped-bosses`, `19-thin-wall` and `20-freeform` are Z-level
  roughing with goldens and floors.

M2g's exit criterion on keep-down links is tested on the finishing file of its golden program
(`expected.T2.nc`, `crates/engine/src/corpus_hemisphere_tests.rs`): no retract before a cut
closer than the keep-down budget, and none between waterline levels.
