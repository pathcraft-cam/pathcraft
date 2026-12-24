# 48-inlay-plug

The plug (male) half of the V-carved inlay of [`47-inlay-pocket`](../47-inlay-pocket/README.md)
(M5.41, D79). It has no job or part file of its own: its `expect.json` runs the setup
`plug-board` of `../47-inlay-pocket/job.json`, the one job that holds both boards.

- `plug`: a `vcarve` with `inlay: { of: "pocket", glue_gap: 0.5, depth: 2.5, margin: 4.5 }`.
  The engine resolves it (`engine::inlay`) into a flat-bottom carving with the pocket's V-bit,
  the start depth S = 2 − 0.5 = 1.5 mm and its floor 2.5 mm deep, of the mirrored design
  inverted within the 4.5 mm margin: the letter and the star stand, the A's counter is a hole
  for the pocket's island. The margin is 4.5 mm because the reference cannot derive the plug's
  part at some other margins, among them 4, 5 and 6 mm (#143).
- `plug-clear` and `plug-corners`: a 3 mm and a 1 mm (`rest`) end mill clear the plug's floor,
  each a `pocket` with `clears: "plug"`, the wall allowance (2.5 − 1.5) mm · tan 30°.

The oracle judges the program against the part the reference derives from the resolved carving
(D113). The plan reports the fit check's `inlay_fit`: with the sharp bit the walls meet with a
smallest gap of 0 mm.

What it checks: the plug's carving above its start depth, its inverted regions and the fit.
`the_inlay_plug_fits_its_pocket` (engine) turns the derived plug over into the derived pocket
and finds no overlap beyond the oracle's gouge tolerance, the walls meeting within it depth by
depth and the glue gap on the floor.
