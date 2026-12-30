# 59-ruler-faces

The ruler's two slopes finished as picked faces (M2m.14, M2m.5): the `faces` setup of
[`55-ruler`](../55-ruler/README.md)'s job, so this part has no job and no file of its own
(`expect.json` names the job and the setup).

The stock and the rough are [`57-ruler-slopes`](../57-ruler-slopes/README.md)'s: 6 mm wider
than the bar on either long side, cleared down to the height of the bar's edges, the strips
beside the bar declared as left on purpose (`verify_ignore`).

- `picked`: `dropcutter` with a 6 mm ball at a 0.25 mm stepover and `select: faces`, the two
  sloped faces of `part.stl`, each named by one of its triangles
  (`RULER_SLOPES` in `crates/engine/src/corpus_tests.rs`).

A raster on picked faces keeps a pass only where the ball touches a picked face, and a contact
on an edge counts only when every face there is picked. So the ball neither goes down beside the
bar nor rolls off the slopes' ends: where `57-ruler-slopes`, by its slope range, lets every pass
end roll down beside the bar's end faces over air (D166), this program stays over the bar from
end to end. `crates/engine/src/corpus_ruler_tests.rs` reads the golden program for both.
