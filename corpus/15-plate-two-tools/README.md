# 15-plate-two-tools

One setup, two tools, one file each: a 10 mm end mill faces the stock 0.5 mm down to the drawing's plane; a 6 mm end mill cuts a 50 × 30 mm pocket 3.5 mm deeper, four 7 mm corner holes and the 90 × 60 mm outline 7.5 mm deep with two tabs 2 mm high. The tabs are material the derived part counts as removed: leftover warnings.

The step-downs put every level on a binary fraction of a millimetre (−2, −4, …): the M0 oracle keeps stock heights in f32, and at levels like −6.667 its rapid checks see a retract from the floor touch the stock by 2·10⁻⁷ mm (an `oracle` issue).
