# 55-ruler

A ruler milled from a bar (M2m.14): 120 × 30 × 6 mm of beech whose two long sides slope from
2 mm at the edges up to the flat top over 8 mm, 26.57° (1 in 2). The bar (`part.stl`, a prism
whose two slopes and top are one plane each) and the drawing of its tick marks (`part.dxf`) are
generated in code (`ENTRIES_RULER` in `crates/engine/src/corpus_tests.rs`). The job has five
setups on the GRBL router with a spindle and a laser module; this part runs `mill`,
[`56-ruler-marks`](../56-ruler-marks/README.md) runs `marks`,
[`57-ruler-slopes`](../57-ruler-slopes/README.md) runs `slopes`,
[`58-ruler-cut-out`](../58-ruler-cut-out/README.md) runs `cut-out` and
[`59-ruler-faces`](../59-ruler-faces/README.md) runs `faces`.

- `rough`: `zlevel` with a 6 mm flat end mill clears the two wedges above the slopes in 1 mm
  levels, leaving 0.3 mm. The lowest level's strip is narrower than the tool and is left to the
  finish; the strategy says so in a warning (`unreachable`), the run's only one.
- `finish`: `dropcutter` with a 6 mm ball at a 0.5 mm stepover finishes the whole bar, the
  slopes and the top.

The stock is the bar's own box, so nothing stands beside the part. Verified against the bar
(`verify_part`).
