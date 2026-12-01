# 32-vcarve-flat-drawing

The sharp-cornered drawing of `31-vcarve-sharp-drawing` V-carved with a flat bottom 2 mm deep
(M5.8), on the same 70 × 36 × 10 mm plate:

- `clear`: a pocket with a 3 mm end mill down to the floor, `allowance_xy` 2 mm
  (2 · tan 45°);
- `corners`: a `rest` pocket with a 1 mm end mill for the floor's corners;
- `carve`: `vcarve` with `flat_bottom`, a 90° V-bit and a step-down of 1 mm: each level along
  its own offset curve, and up the centre lines into the corners.

- `part.dxf`, `part.stl`: the drawing and the model of the carved shape (the setup's
  `verify_part`), min(2, d) below the top where the outline is d away, built by `carved_plate`
  as for `30-vcarve-flat-letters`.

What it checks: the corner cleanup and its limits. The floor has the drawing's acute corners,
which no round tool enters: what the 1 mm end mill leaves in the star's four points and the
arrow's head is more than the smallest piece a plan reports, so `carve` names each place in an
`unreachable` warning with its location, and the oracle measures the material left there
against the model. `a_flat_carving_without_its_corner_cleanup_warns_where` (engine) takes the
cleanup out and finds the warnings of every corner the 3 mm tool left.
