# 25-adaptive-sharp

A triangular pocket with sharp corners of about 32°, 39° and 109°, 3 mm deep in two levels, where
an offset pass would turn into the corner at far more than its straight engagement: `adaptive`
loops there instead.

A round tool cannot reach into a sharp corner (`unreachable`), and the pass along the walls keeps
a corner radius of its own, which leaves a sliver inside the tool's reach in each corner. The
strategy reports each (`engagement_limited`) and the oracle finds them as `unexpected_leftover`:
the floors `max_warnings` and `max_leftover_mm` hold them at what they are, so neither may grow,
and an `engagement_over_target` would be one warning more.
