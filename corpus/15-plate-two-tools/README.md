# 15-plate-two-tools

One setup, three tools, one file each, on a 110 × 80 × 12 mm stock with the 90 × 60 mm plate
10 mm in from every side: a 10 mm end mill faces the stock 0.5 mm down to the drawing's plane;
a 7 mm tool that matches the four 7 mm corner holes drills them (D48); a 6 mm end mill cuts a
50 × 30 mm pocket 3.5 mm deeper and the outline 7.5 mm deep with two tabs 12 mm wide and 2 mm
high.

The tabs hold the plate to the stock around it: the outline's cut is the tool's width, so a
frame 7 mm wide stands outside it, and the tabs bridge the cut at the middles of the plate's
short sides (architecture §3's placement rule). A tab is the slot over its span less the tool at
the ends of the cuts beside it, so it is 12 − 6 = 6 mm long at the slot's centre line; a tab as
wide as the tool would be cut to a point and hold nothing. The run has no `tab_not_bridged`
warning (`corpus_15_tabs_hold_the_plate_to_its_frame`).

- `part.dxf`: the drawing.
- `part.stl`: the finished plate with its frame and tabs, the setup's `verify_part`, built by
  `tabbed_plate` in `crates/engine/src/corpus_tests.rs` from the job's numbers (the cuts' depths,
  the tool's radius, the tabs' width, height and places), not from the strategy. A part derived
  from the drawing (D36) takes an outside profile to remove all stock around the plate, so it
  would read the frame as leftover. Against the model, the oracle checks the tabs like any other
  surface: tabs too narrow, or none, are gouges.

The default step-down puts levels on thirds of a millimetre (−6.667 and so on), which the
oracle's stock heights hold only to f32 precision: the rapid checks allow `height_noise_mm`
for that (issue #12).
