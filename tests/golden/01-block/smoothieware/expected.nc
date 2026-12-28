; PathCraft job: 01-block
; Tool T1: 6 mm flat
; Load this tool, then set Z zero for it before running
; Not accepted on hardware: written from Smoothieware's docs, D100
; Controller config: grbl_mode true
G21
G17 G90 G94
G54
G0 Z5
M3 S18000
G4 P3
G0 X-4 Y3
G0 Z1
G1 Z-1 F300
G1 X104 F1200
G1 Y6.6
G1 X-4
G1 Y10.2
G1 X104
G1 Y13.8
G1 X-4
G1 Y17.4
G1 X104
G1 Y21
G1 X-4
G1 Y24.6
G1 X104
G1 Y28.2
G1 X-4
G1 Y31.8
G1 X104
G1 Y35.4
G1 X-4
G1 Y39
G1 X104
G1 Y42.6
G1 X-4
G1 Y46.2
G1 X104
G1 Y49.8
G1 X-4
G1 Y53.4
G1 X104
G1 Y57
G1 X-4
G0 Z5
M5
M9
