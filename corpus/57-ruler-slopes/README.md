# 57-ruler-slopes

The ruler's two slopes finished by a slope-limited raster, in a stock wider than the bar
(M2m.14, D160): the `slopes` setup of [`55-ruler`](../55-ruler/README.md)'s job, so this part has
no job and no file of its own (`expect.json` names the job and the setup).

The stock is 6 mm wider than the bar on either long side and ends with it.

- `rough-wide`: `zlevel` with a 6 mm flat end mill clears the wedges above the slopes and the
  stock beside the bar down to the height of the bar's edges (z = 2), leaving 0.3 mm on the bar.
- `slopes`: `dropcutter` with a 6 mm ball at a 0.25 mm stepover, limited to slopes of 5° to 45°:
  it keeps the passes whose ball touches one of the two sloped faces (26.57°), and nothing on
  the flat top, which is the stock's.

The strips left beside the bar are declared as left on purpose (`verify_ignore`), so the report
counts them as `ignored_leftover` and the bar itself is judged alone. What this part is for:
beside the bar the ball touches no face in the range, and a pass kept there would ride down to
the stock's bottom and cut a slot along the bar. `crates/engine/src/corpus_ruler_tests.rs` reads
the golden program and finds the ball's tip nowhere over the stock below where it touches the
foot of a slope. Beyond the bar's two ends the ball rolls off over air (D166). The passes
beside the bar that are not cut are the strategy's one warning (`off_part`).
