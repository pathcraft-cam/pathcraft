(PathCraft job: simultaneous-wrapped-slots)
(Tool T1: flat6)
(Load this tool, then set Z zero for it before running)
(Origin on the A axis: zero Y and Z on its centreline)
(Controller config: [AXIS_A] WRAPPED_ROTARY = 0)
G21
G17 G90 G91.1 G94
G40 G80 G49
G61
G54
G0 Z30
G0 A0
M3 S18000
G0 X10 Y0
G1 Z24 F800
G1 X40
G0 Z30
G0 X20 A90
G1 Z24
G1 X35
G3 X40 Y-5 I5 J0 F600
G3 X45 Y0 I0 J5
G0 Z30
G0 X15 A450
G0 A480
G1 Z24 F800
G1 X45
G0 Z30
G0 A360
M5
M9
M30
