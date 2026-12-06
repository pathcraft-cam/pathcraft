# 34-pcb-isolation

The copper of a 50 × 30 × 1.6 mm board isolated and the board cut out (the PCB workflow, M5.9):

- `isolate`: a `profile` with `isolation` passes around the copper. There are two square pads,
  a trace between them 2 mm from each, a trace 0.0937 mm above the first pad, and a round pad. The
  cut is 0.1 mm deep with a 30° V-bit that has a 0.1 mm tip, so it is 0.154 mm wide at the
  surface, which the run reports (`cut_width`). There are two passes, overlapping by 40 %. The
  0.0937 mm gap between the trace and the pad is narrower than the cut, so it is not cut: the run
  warns of it with its place (`unreachable`), and the oracle reports what stays there. The
  V-bit leaves each loop at feed, straight up to the board's top.
- `outline`: a `profile` outside the 48 × 28 mm rectangle, cut through the board with a 2 mm
  flat end mill.

`part.stl` is a 3D model of the isolated board and the setup's `verify_part`. It is generated in
code, without the strategy and without the tool crate's profile function; the reference does not
model isolation bands. Its V-grooves are stairs of 10 steps of 0.01 mm around each copper shape
for each pass. Each stair holds the true groove: where the two close shapes' grooves meet in
the gap, the model removes the gap the tool cannot pass, which is the leftover the run reports.
