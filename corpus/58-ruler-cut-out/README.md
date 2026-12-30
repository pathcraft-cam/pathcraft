# 58-ruler-cut-out

The ruler made from a board: roughed, its slopes finished, and cut out along its outline, held by
tabs (M2m.14, D162). The `cut-out` setup of [`55-ruler`](../55-ruler/README.md)'s job, so this
part has no job and no file of its own (`expect.json` names the job and the setup).

The stock is 9 mm wider than the bar on every side: the 6 mm end mill's cut round the bar
leaves a frame 3 mm wide.

- `rough-frame` and `slopes-frame`: as [`57-ruler-slopes`](../57-ruler-slopes/README.md)'s two
  operations, the rough down to the height of the bar's edges and the slope-limited raster on
  the two sloped faces.
- `cut-out`: `profile` with `select: all` on the bar (its silhouette along Z), `outside`, with
  the 6 mm flat end mill down to the bar's bottom in 2 mm levels, with four tabs 8 mm wide and
  1.5 mm high, below the bar's 2 mm edges.

The cut goes through the stock, so the frame outside it is no longer part of the work: the
oracle reports it as `scrap` with its area and leaves it out of the coverage (D162); the tabs
are excused as intended leftover (`ignored_leftover`), and the bar held by them is checked as
`part_not_held`. `crates/engine/src/corpus_ruler_tests.rs` reads the golden report for the
frame's area and the four tabs.
