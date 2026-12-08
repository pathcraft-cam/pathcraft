(PathCraft job: 15-plate-two-tools)
(Tool T3: 7 mm flat _drill size_)
(Load this tool, then set Z zero for it before running)
(Controller config: arc_tolerance_mm 0.002 or smaller)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
G4 P3
G0 X92 Y62
G0 Z2
G1 Z-8 F300
G0 Z5
G0 Y18
G0 Z2
G1 Z-8
G0 Z5
G0 X18
G0 Z2
G1 Z-8
G0 Z5
G0 Y62
G0 Z2
G1 Z-8
G0 Z5
M5
M9
M30
