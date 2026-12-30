# 38-thread-block

A 32 × 16 × 6 mm block of two 16 mm square tiles, generated in code (`bored_tiles` in
`crates/engine/src/corpus_tests.rs`): a 4.9 mm hole drilled through at (8, 8) and a 6.9 mm hole
drilled 4.5 mm deep (blind) at (24, 8), each a circumscribed 256-gon. The drawing holds the
outline and the two circles at the threads' minor diameters (4.92 and 6.92 mm).

Thread milling (M5.44) with one single-form thread mill (pitch 1, crest flat P/8, Ø 3.2 head on
a Ø 2 neck), each thread 2.5 mm deep (about 2.6 helix turns):

- M6 × 1 right-hand, climb (a coarse thread), in the hole drilled through;
- M8 × 1 left-hand, climb (a fine thread), in the blind hole.

The setup's `verify_part` is the drilled block; the verifier is given the ISO 68-1 threads that
`pathcraft-reference` derives from the job (D33) and checks the cut flanks against that
profile. The thread's runout below its lowest full groove, inside the material, is excused
(D103). Its external counterpart is `39-thread-stud`.
