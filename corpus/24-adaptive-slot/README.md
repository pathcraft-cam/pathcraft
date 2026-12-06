# 24-adaptive-slot

A slot 11 mm wide and 41 mm long (two half circles 30 mm apart), 3 mm deep in two levels. The
6 mm end mill's centre has 5 mm of room across it: an offset pass would cut at full width, so
`adaptive` cuts the slot as a trochoidal groove whose circles reach across it, entered by two
plunges side by side.

The operation declares its target (90°) and the oracle measures every level move against it:
the floor `max_warnings` holds `engagement_over_target` (D71) at none.
