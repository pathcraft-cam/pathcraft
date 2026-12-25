# 43-thread-faces

Thread milling on a 3D part's faces (M5.54, D139): an M6 × 1 internal thread in a bore and an
external one on a stud, each picked as the cylindrical faces of the STL block rather than as a
drawn circle.

- `part.stl`: the finished blank, `threaded_block` in `crates/engine/src/corpus_tests.rs`: a
  60 × 30 × 15 mm block with a blind Ø 4.92 bore 12 deep at (15, 15) and a Ø 5.9 stud (an M6
  6g blank) at (45, 15) in an annular groove 10 deep out to r = 12.95. It is the setup's
  `verify_part`; the threads are verified against the reference's own reading of the faces
  (M5.55).
- `part.dxf`: the two circles, from which `drill` (a 4.92 mm flat, the bore) and `stud` (an
  outside profile with a 10 mm end mill, the groove) make the blank.
- `nut` picks the bore's wall by one of its triangles (the whole smooth surface, D139) and
  threads it internally down to −10; `bolt` picks the stud's side and threads it externally
  down to −8 with a mill whose crest is the bolt's root flat. The faces give each thread its
  axis, diameter and top.
