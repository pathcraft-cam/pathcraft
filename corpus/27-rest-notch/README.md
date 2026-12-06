# 27-rest-notch

Rest machining (M4's exit criterion): a 36 × 24 mm pocket with sharp corners and, in its far
side, a notch 4 mm wide and 8 mm long, 4 mm deep. A 6 mm end mill roughs it (offset rings, two
levels): it leaves the four corners and the notch, into whose mouth it reaches by a circular
segment only. A 2 mm end mill then cuts a pocket with `rest: true` in four levels, which machines
only what the rough left; one file per tool.

What the rest pass has to remove is known in closed form (the corner fillets of the two tools,
the notch, the segment), and `corpus_m4_tests` holds the oracle's removed volume to it within 2 %
and the coverage to at least 99.5 %.
