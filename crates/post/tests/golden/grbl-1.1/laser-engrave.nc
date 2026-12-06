(PathCraft job: laser-engrave)
(Laser: diode)
(Laser mode: set $32=1 and $30=12000 before running)
(Fit the laser, then set Z zero at its focus before running)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M4 S0
G0 X-20 Y-10
G0 Z0
G1 X-10 Y10 F1500 S3600
G1 X0 Y-10
G1 X10 Y10
S0
G0 Z5
G0 X30 Y0
G0 Z0
G3 X40 Y-10 I10 J0 S3600
G3 X50 Y0 I0 J10
G3 X40 Y10 I-10 J0
G3 X30 Y0 I0 J-10
S0
G0 Z5
M5
M5
G0 Z5
M30
