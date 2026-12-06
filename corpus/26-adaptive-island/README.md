# 26-adaptive-island

A 50 × 40 mm pocket (5 mm corner radii) around a round island of 14 mm diameter, 3 mm deep in two
levels, cleared by `adaptive` with a 6 mm end mill at its defaults. The island is the second
closed curve; even-odd regions make it a hole of the pocket. The passes run around the island and
along the walls; the first cut of each level is a groove.

The operation declares its target (90°) and the oracle measures every level move against it:
the floor `max_warnings` holds `engagement_over_target` (D71) at none.
