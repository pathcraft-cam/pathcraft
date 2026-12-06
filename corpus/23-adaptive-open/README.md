# 23-adaptive-open

A pocket open on one side: 24 mm wide, drawn from 8 mm outside the stock's edge to 38 mm inside
it, its two inner corners rounded with 4 mm. `adaptive` clears it 3 mm deep in two levels with a
6 mm end mill at its defaults (target 90°, stepover 20 %, feed modulation), entering each level
from beside the stock, so it plunges nowhere.

The operation declares its target (90°) and the oracle measures every level move against it:
the floor `max_warnings` holds `engagement_over_target` (D71) at none.
