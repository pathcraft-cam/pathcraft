(PathCraft job: 29-engrave-plate)
(Tool T1: 90 degree V-bit, 6.35 mm)
(Load this tool, then set Z zero for it before running)
(Controller config: arc_tolerance_mm 0.002 or smaller)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
G4 P3
G0 X6 Y8
G0 Z1
G1 Z-0.2 F150
G1 X14 Y20 F600
G1 X22 Y8
G1 X30 Y20
G1 Z0 F150
G0 Z5
G0 X36 Y8
G0 Z1
G1 Z-0.2
G3 X48 Y20 I0 J12 F600
G1 X54
G1 Z0 F150
G0 Z5
G0 X16 Y30
G0 Z1
G1 Z-0.2
G3 X12 Y34 I-4 J0 F600
G3 X8 Y30 I0 J-4
G3 X12 Y26 I4 J0
G3 X16 Y30 I0 J4
G1 Z0 F150
G0 Z5
M5
M9
M30
