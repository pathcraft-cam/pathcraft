(PathCraft job: 38-thread-block)
(Tool T2: 6.9 mm flat _M8 x 1 minor diameter_)
(Load this tool, then set Z zero for it before running)
(Controller config: arc_tolerance_mm 0.002 or smaller)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S15000
G4 P3
G0 X24 Y8
G0 Z2
G1 Z-2 F300
G0 Z5
G0 Z-1
G1 Z-4
G0 Z5
G0 Z-3
G1 Z-4.5
G0 Z5
M5
M9
M30
