(PathCraft job: 29-engrave-plate)
(Tool T2: 1 mm flat end mill)
(Load this tool, then set Z zero for it before running)
(Controller config: arc_tolerance_mm 0.002 or smaller)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
G4 P3
G0 X26 Y26
G0 Z1
G1 Z-0.25 F100
G1 X52 F300
G3 X54 Y28 I0 J2
G1 Y33
G3 X52 Y35 I-2 J0
G1 X26
G3 X24 Y33 I0 J-2
G1 Y28
G3 X26 Y26 I2 J0
G0 Z5
G0 Z0.75
G1 Z-0.5 F100
G1 X52 F300
G3 X54 Y28 I0 J2
G1 Y33
G3 X52 Y35 I-2 J0
G1 X26
G3 X24 Y33 I0 J-2
G1 Y28
G3 X26 Y26 I2 J0
G0 Z5
M5
M9
M30
