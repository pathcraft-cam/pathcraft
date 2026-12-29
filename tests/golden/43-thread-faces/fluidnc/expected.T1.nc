(PathCraft job: 43-thread-faces)
(Tool T1: 4.92 mm flat _the bore_)
(Load this tool, then set Z zero for it before running)
(Controller config: arc_tolerance_mm 0.002 or smaller)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
G4 P3
G0 X15 Y15
G0 Z2
G1 Z-3 F300
G0 Z5
G0 Z-2
G1 Z-6
G0 Z5
G0 Z-5
G1 Z-9
G0 Z5
G0 Z-8
G1 Z-12
G0 Z5
M5
M9
M30
