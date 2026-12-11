# 39-thread-stud

A 10 mm stud 5 mm tall on a 12 × 12 × 3 mm base, generated in code (`stud_on_base` in
`crates/engine/src/corpus_tests.rs`, a circumscribed 256-gon). The drawing holds the base's
outline and the stud's circle.

The stud is profiled from a 12 × 12 × 8 mm block with a 6 mm end mill (two steps of 2.5 mm),
then threaded M10 × 1.5 right-hand, climb (an external, coarse thread), from its top 4.5 mm
down (about 2.7 helix turns) with a single-form thread mill (pitch 1.5, crest flat P/4 (the bolt's root flat), Ø 8 head
on a Ø 4 neck), leading in and out beyond the stud.

The setup's `verify_part` is the stud; the verifier is given the ISO 68-1 thread that
`pathcraft-reference` derives from the job (D33) and checks the cut flanks against that
profile. The thread's runout below its lowest full groove, inside the stud, is excused (D103).
Its internal counterpart is `38-thread-block`.
