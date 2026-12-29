# 44-star-plate

M2j.12's star plate, after the measured shape of the owner's tealight star: five tips at r 65,
the inner corners at r 36 rounded R5, 18 mm thick, a 4 mm 45° chamfer round the outline, and an
R30 pocket 15 mm deep with a 1 mm chamfer at its edge. `part.step` is written in code
(`STAR_PLATE` in `crates/engine/src/corpus_tests.rs`, by `pathcraft_import::step::star_plate_file`)
on exact surfaces: planes, a cylinder at each inner corner and the pocket's wall, a cone round
each inner corner and at the pocket's edge (35 faces).

Every operation is picked from the part's faces (`select: faces`, a STEP face by its index,
with the file's `faces_sha256`), and none has a drawing or a `heights.bottom`. Each tool cuts
once, the end mill first:

- `pocket` on the pocket's floor (face 34) with an 8 mm end mill: the floor gives the region
  and the depth, 15 mm;
- `profile` on the outline's ten walls and five corner cylinders, outside, down to the walls'
  lowest point (the plate's underside), with five tabs 10 mm wide and 3 mm high;
- `chamfer` on the pocket's edge cone (32), inside, 1 mm, with a 12 mm 90° chamfer mill;
- `chamfer` on the outline's band (its ten planar strips and five corner cones), outside, 4 mm,
  after the profile, so that nothing stands within the cone's reach (M2j.7): the 8 mm slot is
  wider than the chamfer mill reaches beyond the outline at the stock top (7.5 mm).

The stock is 150 × 150 mm with its top at the part's top. The setup is judged against the part
itself: the tabs are leftover the oracle excuses (`ignored_leftover`). The frame of stock round
the slot, which the tabs hold the star to, is left on purpose and declared in the setup's
`verify_ignore` (D141): four polygons, each a quarter of the square 1 mm outside the stock, in to
4 mm beyond the star's outline (the middle of the 8 mm slot), the outline taken from the tips and
the corner fillets of `part.step`. The oracle excuses the frame and reports it as
`ignored_leftover`; leftover on the part itself is judged as anywhere else.

The outline chamfer places the tool by the facet each stretch of its band runs along, so the
strips and the corner cones are both cut to their bevel; the few µm the cones' facets still
leave are `unreachable` warnings of the plan.

Its `max_warnings` floor is 194 (D180): with the outline chamfer cut per facet, the warnings
are 193 single 0.0025 mm² cells at the pocket's rim, each reported 14.01 mm above the pocket
floor, plus the grid notice. They are cells the oracle's achievable-surface check skips at its
work cap (`achievable_skipped_cells`, D72's `PROFILE_WORK_CAP`) and judges against the target
(D173), so their number moves with the programs, not with the part. The floors follow-up
brings the number down again.
