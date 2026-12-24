# 46-chamfer-below-stock-top

The finished block of `28-chamfered-block` and `42-chamfer-picked-slopes` (60 × 40 × 12 mm, its
four top edges bevelled 2 mm wide at 45°, generated in code: `chamfered_block` in
`crates/engine/src/corpus_tests.rs`) in a stock 2 mm higher, 14 mm.

`facing` with a 6 mm flat end mill takes the stock down to the block's top at 12 in two levels.
`chamfer` then bevels the four picked bevel faces (M2j.7, D136): their top lies 2 mm below the
stock top, and the chamfer reads the in-process material above them, which the facing removed,
before it cuts as `42` does. Without the facing it is an error naming the stock still standing.
