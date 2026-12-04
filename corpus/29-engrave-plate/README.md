# 29-engrave-plate

A drawing of open and closed curves engraved on a 60 × 40 × 6 mm plate (`engrave`, M5.3):

- `lines`: an open zigzag, an open quarter arc running on into a line, and a circle, 0.2 mm
  deep with a sharp 90° V-bit. Each line is 0.4 mm wide at the surface, which the run reports
  (`cut_width`). The V-bit leaves each line at feed, straight up to the stock top: the oracle
  sweeps a rapid with the cylinder of the cutter's body.
- `frame`: a closed frame with 2 mm corners, 0.5 mm deep in two passes with a 1 mm flat end
  mill.

Open curves are followed as they are drawn, closed ones as loops, arcs as arcs.

`part.stl` is a 3D model of the engraved plate, generated in code without the strategy and
without the tool crate's profile function, and the setup's `verify_part`: the reference derives
no part for an engraving from a drawing. Its V-grooves are stairs of 20 steps of 0.01 mm that
hold the true groove. `c22_engrave_plate_faults_are_gouges` (`crates/engine/src/corpus_tests.rs`)
checks that the model catches a line cut too deep, beside its curve or with a bit of another
angle.
