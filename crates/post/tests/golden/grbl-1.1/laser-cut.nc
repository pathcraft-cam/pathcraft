(PathCraft job: laser-cut)
(Laser: diode)
(Laser mode: set $32=1 and $30=24000 before running)
(Fit the laser, then set Z zero at its focus before running)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M4 S0
G0 X0 Y0
G0 Z0
G1 X30 F300 S24000
G1 Y20
G1 X0
G1 Y0
G1 Z-1 S0
G1 X30 S24000
G1 Y20
G1 X0
G1 Y0
G1 Z-2 S0
G1 X30 S24000
G1 Y20
G1 X0
G1 Y0
S0
G0 Z5
M5
M5
G0 Z5
M30
