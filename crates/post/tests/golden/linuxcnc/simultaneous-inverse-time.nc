(PathCraft job: simultaneous-inverse-time)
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
G1 Z10 F800
G93
G1 X15 A90 F18.199
G94
G1 X18 F800
G93
G1 A45 F25.465
G1 X12 A-90 F12.339
G0 Z30
G0 A0
G94
M5
M9
M30
