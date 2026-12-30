# Reference corpus

The parts that every PathCraft change is checked against: each job runs through engine, post
and oracle, and must meet its floors. The rules are in
[oracle.md §5](../docs/oracle.md#5-reference-corpus-corpus).

## What lives here, and what does not

| Here, in `corpus/` | In [`pathcraft-cam/pathcraft-corpus`](https://github.com/pathcraft-cam/pathcraft-corpus) |
|---|---|
| Small parts **generated in code** and the jobs that machine them | Real CAD files that cannot be generated (the 33 NIST STEP files and the owner's Advent wreath body) |
| Changes with the code, in the same commit | Files only added, never changed; used at a pinned commit, checked against its `SHA256SUMS` |
| Licence: PathCraft's own (`ATTRIBUTION.md`, "Assets") | Licence per source in that repository's `ATTRIBUTION.md` |

Both stay where they are on purpose
([workflow.md, "Corpus files (D50)"](../docs/workflow.md#corpus-files-d50)): the generator, its
parts, their floors and the goldens in [`tests/golden`](../tests/golden) change together, and
the floor check reads the floors' history from this repository's git. A real-world file (a
user's part, another CAD program's export) never goes here: it goes to the companion
repository, with its source and licence (golden rule 8).

## Numbers

A part's number is a claim: the work package that plans the part takes it. A number with no
directory is held for a package that has not added its part yet, or whose part went elsewhere;
it stays reserved and is not given to another part. Parts are never renumbered: the goldens, the
floors' history and the docs name them by their directory.

## A part directory

- `part.stl`, `part.dxf`, `part.svg` or `part.step` (a sheet of several parts, such as the nested
  `21-nest-sheet`, one of each): written by the generator in
  [`crates/engine/src/corpus_tests.rs`](../crates/engine/src/corpus_tests.rs), never by hand.
- `job.json`: the job (setups, tools, operations).
- `expect.json`: the operations that apply and the **floors** (`min_coverage_pct`,
  `max_gouge_mm`, `max_leftover_mm`, `max_warnings`; a laser part, whose report measures the
  drawing it burns, `min_laser_coverage_pct`, `max_laser_off_track_mm` and `max_warnings`; a
  rotary part, whose report gives the coverage of each face of the part (`coverage_by_face`),
  also `min_face_coverage_pct`, the lowest of them as the report gives it; a part whose ignore
  regions (tabs, declared `verify_ignore` regions) excuse leftover, also
  `max_ignored_leftover_area_mm2`, a ceiling on the report's `ignored_leftover_area_mm2`, oracle.md
  §5) on
  the job's machine's own dialect, and in
  `dialects`, for every other dialect of the build, either the floors of the same job on the
  same machine with that controller (`{ "floors": { ... } }`) or why it does not apply there
  (`{ "skip": "<reason>" }`). A floors entry may add `"golden": false`: the job still runs on
  that dialect, but its golden directory (`tests/golden/<part>/<dialect>/`) holds only the verify
  report, which `cargo xtask verify-corpus` checks its floors against (D115), and no program,
  where the dialect's programs on other parts already test what it writes (stock Smoothieware
  keeps programs on five parts, D128). An optional
  `lowered` list records each floor lowering the owner approved (D86), for example
  `{ "floor": "dialects.grbl.floors.max_warnings", "from": 1, "to": 4, "by": "D84" }`: the floor's
  path as the floor check names it (`floors.<key>` or `dialects.<id>.floors.<key>`), its old and
  new value, and the decision. Each entry holds exactly these four fields; the list holds at most
  64. The entries stay in the file as the record.
- `README.md`: what the part tests.

A job of several setups runs one setup per part: `expect.json`'s `setup` names it, and the
part that runs another setup of the same job names that job in `job` as
`../<part>/job.json` and has no `job.json` of its own (the inlay pair `47-inlay-pocket` and
`48-inlay-plug`, one job holding both boards, D79).

The posted G-code and verify report of each job are its golden in `tests/golden/<part>/`, and
on each other dialect it runs on in `tests/golden/<part>/<dialect>/`.

## Commands

```sh
cargo xtask verify-corpus     # every job on every dialect: no error, every metric meets its floor, no floor lowered
cargo xtask golden            # the goldens match byte for byte (1 and 8 threads)
cargo xtask golden --bless    # rewrite generated parts and goldens; review the diff before committing
cargo xtask floors --raise    # raise each floor to its measured value where that is stricter; set missing ones
```

## Adding a part

Add its generator entry in `corpus_tests.rs`, write `job.json`, `expect.json` and `README.md`
in a new `corpus/NN-name/`, run `cargo xtask golden --bless`, review the generated part and
golden, and raise its floors to what it measures. Floors only ever rise; lowering one needs the
owner's approval (AGENTS.md, "Parallel agents"), recorded as a `lowered` entry in the same pull
request. `cargo xtask floors --check` accepts a floor weaker than on `main` or `HEAD` only when an
entry names that floor with exactly its value there and its new value; a removed floor is always
an error (D86).

## Adding a dialect

A dialect in `post::dialects::all()` joins the corpus by itself: the engine's
`every_part_names_every_other_dialect` then names every `expect.json` without an entry for it.
Give each part `"<id>": { "floors": {} }` (or a skip with its reason), run `cargo xtask golden
--bless` and `cargo xtask floors --raise`, and review the new goldens and floors.
