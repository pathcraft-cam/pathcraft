# 12-nested-pockets

Two pockets of one drawing, picked by curve index: the 60 × 40 mm rectangle (5 mm radii) to 3 mm, then the 20 mm circle in its middle to 8 mm. The derived part has three levels.

The default step-down puts levels on thirds of a millimetre (−6.667 and so on), which the
oracle's stock heights hold only to f32 precision: the rapid checks allow `height_noise_mm`
for that (issue #12).
