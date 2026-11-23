# 21-nest-sheet

A nested sheet (M5.20): three parts of three formats, three instances of each, on a 160 × 110 ×
6 mm stock, placed by `job.nest` (seed 2026, gap 2 mm, so 8 mm apart with the 6 mm end mill) and
stored in `setups[0].nesting`:

- `plate` (`part.dxf`): a 36 × 24 mm plate with 4 mm corners and a hole of 9 mm;
- `tab` (`part.svg`): a 34 × 16 mm slot drawn with `A` arcs and a hole of 8 mm in one end;
- `block` (`part.stl`): a 22 × 14 mm block as high as the sheet.

The drawings are profiled 4 mm deep with the default `side: outside` (outlines outside, holes
inside). The blocks are not machined (`profile` reads drawings): they are solid neighbours the
oracle judges the program against with the plates and tabs.

Its floors are low on purpose: the part the oracle derives from a 2D job (D36) takes each
profile to remove everything outside its own part, the other part's instances and the sheet
between them included, so the uncut sheet and the tabs and plates count as leftover (10
warnings, 4 mm, 17 % coverage), and that part protects only the instances of the profiled part
itself. `corpus_nest_tests` therefore also verifies the program against the stock with every
instance of every part standing (the blocks too): no gouge there either.

What it checks (the M5 exit criterion on nesting, `corpus_nest_tests`): the oracle finds no gouge in
any instance, the stored placements keep every two instances at least the separation apart
(measured in `f64` on the parts' outlines), and the stored job's G-code is the golden on every
platform and the same with 1 and 8 threads.
