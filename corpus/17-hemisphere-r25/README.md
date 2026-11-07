# 17-hemisphere-r25

A hemisphere R25 on a 54 × 54 × 10 mm block, centred on the origin, generated in code as lat-long
quads (`hemisphere_r25` in `crates/engine/src/corpus_tests.rs`): 66 rings at equal polar steps
of 264 points each, every edge at most 0.6 mm long, so that the mesh lies within about
0.002 mm of the sphere.

The corpus job roughs it level by level (`zlevel`) from 36 mm stock with a 6 mm end mill at
step-down 2 mm, leaving 0.3 mm; the terraces on the dome are leftover above the allowance
(roughing declares no scallop), which the floors hold as measured.

The M3 exit criteria are tested on this part (`crates/engine/src/corpus_3d_tests.rs`):

- `zlevel_roughing_leaves_0_3_mm_allowance_with_no_gouge`: the allowance of the corpus job,
  measured exactly against the mesh.
- The steep-and-shallow finishing job of D53, which the tests build from this job (`d53_job`):
  a 6 mm ball from fresh stock, raster finishing (`dropcutter`) at stepover 1.0 mm where the
  part is shallower than 45° and waterline at step-down 0.8 mm where it is steeper, down to the
  block top.
  - `waterline_loop_radii_on_the_hemisphere_match_the_analytic_circles_at_ten_levels`: its
    waterline (generated only).
  - `the_d53_job_on_the_hemisphere_r25_leaves_the_analytic_scallop_and_covers_99_percent`: the
    whole job judged by the oracle. It is ignored: the oracle's exact part check of a ball
    along its 40 000 moves against the 35 000 triangles takes about half an hour, which is also
    why the corpus job is the roughing and not this one.
