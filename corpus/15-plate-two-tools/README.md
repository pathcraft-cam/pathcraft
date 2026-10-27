# 15-plate-two-tools

One setup, two tools, one file each: a 10 mm end mill faces the stock 0.5 mm down to the drawing's plane; a 6 mm end mill cuts a 50 × 30 mm pocket 3.5 mm deeper, four 7 mm corner holes and the 90 × 60 mm outline 7.5 mm deep with two tabs 2 mm high. The tabs are material the derived part counts as removed: leftover warnings.

The default step-down puts levels on thirds of a millimetre (−6.667 and so on), which the
oracle's stock heights hold only to f32 precision: the rapid checks allow `height_noise_mm`
for that (issue #12).
