(PathCraft job: laser-raster)
(Laser: diode)
(Laser mode: set $32=1 and $30=12000 before running)
(Fit the laser, then set Z zero at its focus before running)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M4 S0
G0 X-2 Y0
G0 Z0
G1 X0 F2000
G1 X20 S5400
G1 X22 S0
G1 Y1
G1 X20
G1 X0 S5400
G1 X-2 S0
G1 Y2
G1 X0
G1 X20 S5400
G1 X22 S0
G1 Y3
G1 X20
G1 X0 S5400
G1 X-2 S0
G1 Y4
G1 X0
G1 X20 S5400
G1 X22 S0
G1 Y5
G1 X20
G1 X0 S5400
G1 X-2 S0
G0 Z5
M5
M5
G0 Z5
M30
