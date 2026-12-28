; PathCraft job: 15-plate-two-tools
; Tool T1: 10 mm flat
; Load this tool, then set Z zero for it before running
; Not accepted on hardware: written from Smoothieware's docs, D100
; Controller config: grbl_mode true
G21
G17 G90 G94
G54
G0 Z5
M3 S14000
G4 P3
G0 X-6 Y5
G0 Z1
G1 Z-0.5 F300
G1 X116 F1500
G1 Y10.833
G1 X-6
G1 Y16.667
G1 X116
G1 Y22.5
G1 X-6
G1 Y28.333
G1 X116
G1 Y34.167
G1 X-6
G1 Y40
G1 X116
G1 Y45.833
G1 X-6
G1 Y51.667
G1 X116
G1 Y57.5
G1 X-6
G1 Y63.333
G1 X116
G1 Y69.167
G1 X-6
G1 Y75
G1 X116
G0 Z5
M5
M9
