# 53-profile-silhouette-tabs

A 60 × 40 × 10 mm plate, generated in code (`ENTRIES_FACES` in
`crates/engine/src/corpus_tests.rs`), on stock 1.5 mm larger on every side, so the 6 mm end mill
clears all the stock round it.

`profile` with `select: all` on the STL (M2j.19): the profile runs round the part's silhouette
along Z, `outside`, down to the part's lowest point (the job sets no `heights.bottom`), in 2.5 mm
levels, with two tabs 10 mm wide and 3 mm high. The tabs stand their height above the
silhouette's bottom and hold the plate to the stock's edge beyond the cut.

The verification reference rebuilds the tabs on its own silhouette of the part
(`reference::silhouette`, M2j.18) and the oracle excuses them as intended leftover
(`ignored_leftover`), so a tab placed or cut wrongly shows as leftover outside a tab or as a
gouge; the plate held by its tabs is checked as `part_not_held`.
