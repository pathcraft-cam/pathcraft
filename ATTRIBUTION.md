# Attribution

Every third-party dependency and every asset in PathCraft, with its licence (AGENTS.md rules 5
and 8). `cargo deny check licenses`, `cargo xtask attribution` and `cargo xtask assets` enforce
parts of this file; the licences below were verified from the licence files in each crate, not
from its `license` field alone. `cargo xtask attribution` holds the "Dependencies" tables to the
graph `cargo metadata` resolves for every release target (and for `fuzz/`): each crate has a row
at its locked version.

## Dependencies

"MIT terms" says whether the crate can be used under MIT (or a licence that binds no one beyond
MIT); a crate that is Apache-2.0 only binds everyone who receives PathCraft under MIT and is
marked **Apache-2.0 only**. "Output" records the transcendental audit (architecture §10) for
crates that influence output; dev-only crates are not audited.

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | job (file read/write), oracle (tolerances file, report JSON), xtask | audited: no std transcendental calls in code (one in a doc comment) |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | tool, job, oracle | data model only |
| `serde_core` | 1.0.230 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde, serde_json | audited: no std transcendental calls in code |
| `serde_derive` | 1.0.230 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde (build time, proc-macro) | build time only |
| `schemars` | 1.2.3 | MIT | `LICENSE` | yes | tool, job (JSON Schema generation) | schemas only, not G-code; audited: no std transcendental calls in code |
| `schemars_derive` | 1.2.3 | MIT | `LICENSE` | yes | via schemars (build time, proc-macro) | build time only |
| `serde_derive_internals` | 0.30.0 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via schemars_derive (build time) | build time only |
| `dyn-clone` | 1.0.20 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via schemars | schemas only |
| `ref-cast` | 1.0.27 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via schemars | schemas only |
| `ref-cast-impl` | 1.0.27 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via ref-cast (build time, proc-macro) | build time only |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | proc-macros (build time) | build time only |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | proc-macros (build time) | build time only |
| `syn` | 3.0.9 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | proc-macros (build time) | build time only |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | `LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-UNICODE` | yes, plus the Unicode notice (D24): the notice must accompany copies or their documentation | via proc-macro2 (build time) | build time only; not linked into binaries |
| `libm` | 0.2.16 | MIT | `LICENSE.txt` (MIT; contributions also under Apache-2.0) | yes | geom (`geom::m`) | the deterministic implementation itself (architecture §10); the default `arch` feature only uses exactly rounded hardware operations (sqrt, rounding, fma) |
| `itoa` | 1.0.18 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde_json | audited: no std transcendental calls in code |
| `memchr` | 2.8.3 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes (MIT) | via serde_json, roxmltree, pulldown-cmark (xtask) | audited: no std transcendental calls in code |
| `zmij` | 1.0.23 | MIT | `LICENSE-MIT` | yes | via serde_json (float formatting) | audited: no std transcendental calls in code |
| `png` | 0.18.1 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | engine (`sim.render_png`, PNG encoding; default features off) | PNG bytes, not G-code; audited: no std transcendental calls in code (f32 only in gAMA/cHRM value scaling, unused by the encoder here); fixed filter and compression, no ancillary chunks |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png, pulldown-cmark (xtask) | audited: no float code |
| `crc32fast` | 1.5.2 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png, flate2 (PNG chunk checksums) | audited: no float code; `build.rs` only runs `rustc --version` to enable stable SIMD intrinsics, no C. Held at 1.5.2: 1.5.3 was less than two weeks old |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via crc32fast | macro only |
| `fdeflate` | 0.3.7 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png (DEFLATE) | audited: no float code |
| `flate2` | 1.1.9 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png (DEFLATE, pure-Rust `miniz_oxide` backend; no zlib, no C); xtask (`cargo xtask dist`'s zip, a dev tool, not shipped) | audited: no std transcendental calls in code. Held at 1.1.9: 1.1.10 moves to miniz_oxide 0.9 and would duplicate it |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | `LICENSE`, `LICENSE-MIT.md`, `LICENSE-ZLIB.md`, `LICENSE-APACHE.md` | yes | import (3MF: inflating the ZIP container's Deflate entries; default features off, `with-alloc` on), mcp (the built-in machine library and examples, compressed by its `build.rs` and inflated when read, M5.28; the same features), via png, flate2 (DEFLATE) | audited: no float code at all (re-read for M3.4), `#![forbid(unsafe_code)]`; the 3MF reader bounds its output with `decompress_to_vec_with_limit` |
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | `LICENSE-0BSD`, `LICENSE-MIT`, `LICENSE-APACHE` | yes | via miniz_oxide (checksum) | audited: no float code |
| `roxmltree` | 0.21.2 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | import (SVG and 3MF: XML parsing; default features off, `std` and `positions` on) | audited: no float code, no hash maps, `#![forbid(unsafe_code)]`; DTDs refused (`allow_dtd: false`), node count capped. Its parser recurses per element level (about 300 levels overflow a 2 MiB debug stack), so `import::svg` and `import::threemf` reject deeper nesting with a linear pre-scan before parsing. Held at 0.21.1: 0.21.2 was less than two weeks old |
| `simd-adler32` | 0.3.10 | MIT | `LICENSE.md` | yes | via fdeflate, miniz_oxide (checksum) | audited: no float code |
| `rayon` | 1.12.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | strategy and oracle (their default `parallel` features, native targets only; `strategy::par`, `oracle::par`), engine and reference through them | audited: no float code outside its tests; the strategies use its order-preserving `par_iter().map().collect()`, the oracle `into_par_iter().with_min_len()`, `par_iter_mut().enumerate().for_each()` (each item writes only its own slot) and `current_num_threads()`; no parallel reductions, so results do not depend on the thread count (architecture §10) |
| `rayon-core` | 1.13.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon | the thread pool (native only); no float code outside its tests; `build.rs` only prints a rerun line (its `links` key keeps one copy), no C |
| `crossbeam-deque` | 0.8.8 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon-core | rayon's work queues; no float code |
| `crossbeam-epoch` | 0.9.21 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via crossbeam-deque | rayon's work queues; no float code |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon-core, crossbeam-deque, crossbeam-epoch; in the desktop UI graph through winit for other targets only (Android, iOS, web, Redox) | synchronisation primitives; no float code |
| `either` | 1.19.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon; the desktop UI through egui (L6/L7); the `step` feature through itertools | a sum type; no float code |
| `pulldown-cmark` | 0.13.6 | MIT | `LICENSE` | yes | xtask (`cargo xtask site`, the docs site: Markdown to HTML; default features off, `html` on; a dev tool, not shipped) | dev only: the site, not G-code or any command output; its `build.rs` is empty without the `gen-tests` feature, no C |
| `pulldown-cmark-escape` | 0.11.0 | MIT | `LICENSE` | yes | via pulldown-cmark (HTML escaping) | dev only |
| `unicase` | 2.10.0 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via pulldown-cmark (case-insensitive link labels) | dev only |

### Nesting (the `nest` feature of `pathcraft-nest`)

Nesting (M5) packs part outlines with sparrow (Gardeyn and Vanden Berghe, arXiv:2509.13329) on
jagua-rs, its collision detection engine. Both are used unmodified, only in `pathcraft-nest` (L2)
behind its `nest` feature, which is off by default and on in `pathcraft-engine`'s default `nest`
feature (so in the CLI, the MCP server and the app); `cargo xtask ci` builds, lints and tests the
crate with it, `cargo xtask wasm-check` builds it for wasm32-unknown-unknown, and `deny.toml`
checks its graph (`[graph] features`). Each row was read from the crate source in
`~/.cargo/registry/src` (sparrow from its checkout in `~/.cargo/git`); where a crate ships no
licence file, the files at the commit it was published from were read.

Notes:

* **sparrow comes from its repository, not crates.io.** The crates.io crate named `sparrow` is
  another program. The owner named the source (2026-11-23): `https://github.com/JeroenGar/sparrow`,
  pinned at `b8ef03312b7a195895f6c5332c6674dd78420ede` (2026-11-17; package version 0.3.0) and
  allowed in `deny.toml`'s `allow-git`. Its latest tag, `v0.3.0` (`c5e64b3b7a`, 2026-10-01),
  predates the split of its command-line program into a crate of its own, so there its library
  depends on clap, ctrlc, jiff, fern, num_cpus and test-case; it also uses jagua-rs 1.0.
* **jagua-rs is MPL-2.0.** Version 2.0.0, unmodified from crates.io
  (<https://crates.io/crates/jagua-rs/2.0.0>); its source is
  <https://github.com/JeroenGar/jagua-rs>, published from commit
  `783a1f27171c3ee64c0ac7282d961ff210bb97ee` (directory `jagua-rs`). MPL-2.0 is copyleft per
  file: no file of jagua-rs is changed in this repository, and a binary built with `nest` names
  where that source is (AGENTS.md rule 5; release packaging, M5.29). Its files carry no Exhibit B
  notice, so the MPL's secondary-licence compatibility applies. No other crate in this graph is
  MPL-2.0.
* **Apache-2.0 only**: `approx` 0.5.1, which `geo-types` uses for its float comparisons. A binary
  built with `nest` carries Apache-2.0's notice and attribution conditions for everyone who
  receives PathCraft under MIT as well.
* **Transcendentals (architecture §10).** jagua-rs works in `f32` and calls `std`'s `f32::sin_cos`
  for every rotation (`Transformation::from_rotation`) and `f32::atan2` when it decomposes one;
  sparrow's normal distribution (`rand_distr::Normal`, which picks a layout from its pool of
  infeasible ones) reaches `std`'s `f64::exp` and `f64::ln` in its tail and rejection steps
  (rand_distr and num-traits are built with `std` here); sparrow's failure-based shrink decay calls
  `f32::powi` with a variable exponent. These may differ in the last bit between platforms, so the
  same seed may give different placements on different platforms. The offsetting jagua-rs
  delegates to `geo`'s buffer runs through `i_overlay` and `i_float`, whose round joins call
  `libm`, not `std`. Without rotation (angle 0), `sin_cos` returns 0 and 1 exactly everywhere.
  Placements are therefore a command's result stored in the job (M5.17), never recomputed when
  G-code is made: G-code depends only on the stored placements.
* **Randomness.** sparrow takes its generator from the caller (`Xoshiro256PlusPlus`, seeded with
  `seed_from_u64`) and derives every worker's from it; its library calls no `rand::rng()`, no
  `from_os_rng` and no `getrandom`. But sparrow depends on `getrandom` 0.4 (feature `wasm_js`)
  directly and on rand's default features (`sys_rng`, `thread_rng`), so `getrandom` is linked
  though never called. The owner allowed it, with `web-time`, `wasm-bindgen` and `js-sys`, for
  the `nest` feature only (2026-11-23; architecture §11, "The `nest` exception");
  `cargo xtask layers` rejects any other path to them.
* **Threads.** sparrow's separator runs its workers (3 by default) with rayon: on native targets
  in a thread pool of its own with one thread per worker, on wasm32 on rayon's global pool, which
  runs on the calling thread where threads are unsupported. Each worker has its own generator and
  copy of the layout; the separator sums their integer counts and takes the first worker with the
  lowest loss in worker order, so the result does not depend on the thread count or scheduling,
  only on the number of workers. jagua-rs imports items with an order-preserving
  `into_par_iter().collect()`.
* **Time.** sparrow bounds its exploration and compression phases by wall-clock time through its
  `Terminator` trait (`BasicTerminator` compares `Instant::now()` with a deadline); the default
  compression decay (`ShrinkDecayStrategy::TimeBased`) computes its shrink step from the elapsed
  time. Both are replaceable: a `Terminator` that counts its `kill()` checks (the checks come in
  the same order on every run) and `ShrinkDecayStrategy::FailureBased` make a run depend only on
  the seed, the budget and the number of workers (`crates/nest/src/smoke_tests.rs`). The clock is
  still read, but decides nothing: jagua-rs stamps every saved solution with `Instant::now()`,
  and sparrow measures elapsed time for its log and its listener's reports. `jagua_rs::Instant`
  is `std::time::Instant` on native targets and wasm32-wasip1, and `web_time::Instant` on
  wasm32-unknown-unknown, which calls the browser's `performance.now()` through wasm-bindgen.
* **wasm32-unknown-unknown.** It builds; there the feature adds `web-time`, `wasm-bindgen`,
  `js-sys` and their helpers, so the module needs a JavaScript host (the browser) for the clock
  and for `getrandom`'s `wasm_js` backend.
* **Panics and files.** Both crates `unwrap`, `expect` and assert in library code, and sparrow
  creates its thread pool with `unwrap`. sparrow's `util::io` and `util::svg_exporter` use
  `std::fs`; nothing calls them.
* **How `job.nest` uses them** (`crates/nest/src/pack.rs`): only sparrow's placement search
  (`sample::search::search_placement` with `eval::lbf_evaluator::LBFEvaluator`, its
  left-bottom-fill construction) on a jagua-rs `Layout` whose container is the sheet with
  holes; not sparrow's optimiser, so no `Terminator`, no shrink decay, no worker threads and no
  `rand_distr`. The generator is seeded from the job per attempt; the search runs on the
  calling thread and is bounded by a count of attempts; nothing saves a solution, exports or
  reads the clock. Every input is validated before it reaches jagua-rs (finite coordinates
  within 100 m, at most 4096 vertices, simple polygons or their convex hull, no holes, sizes
  above 0.01 mm, counts capped), and the placements are checked with PathCraft's own `f64`
  geometry before they are stored, with a margin for jagua-rs's `f32`. jagua-rs still turns
  items with `f32::sin_cos`, so placements may differ between platforms; they are stored.
* **Also reached through the feature**, with rows in the tables above and below, their licences
  unchanged (through `nest` they reach L2, not only the UI): `bumpalo`, `cfg-if`,
  `crossbeam-deque`, `crossbeam-epoch`, `crossbeam-utils`, `document-features`, `either`,
  `futures-core`, `futures-task`, `futures-util`, `getrandom` 0.4.3, `itertools` 0.15.0, `itoa`,
  `js-sys`, `libc`, `libm`, `litrs`, `log`, `memchr`, `num-traits`, `once_cell`, `ordered-float`,
  `pin-project-lite`, `proc-macro2`, `quote`, `rayon`, `rayon-core`, `serde`, `serde_core`,
  `serde_derive`, `serde_json`, `slab`, `slotmap`, `smallvec`, `syn` 3, `thiserror` and
  `thiserror-impl` 2, `unicode-ident`, `wasm-bindgen` and its macro crates, `web-time`, `zmij`.
  `libm` keeps its features, so `geom::m` is unchanged with `nest` on.

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | jagua-rs, sparrow | error values; no float code |
| `approx` | 0.5.1 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | geo-types | approximate float comparison; no transcendentals |
| `byteorder` | 1.5.0 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes (MIT) | hash32 | through rstar's heapless; no transcendentals |
| `chacha20` | 0.10.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | rand (`std_rng`) | a generator sparrow does not use; no float code |
| `cpufeatures` | 0.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | chacha20; native targets only | CPU feature detection for chacha20; no float code |
| `dtoa` | 1.0.11 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | numfmt | number formatting for sparrow's log only |
| `float-cmp` | 0.10.0 | MIT | `LICENSE` | yes | jagua-rs, sparrow | approximate float comparison; no transcendentals |
| `float_next_after` | 2.0.0 | MIT | `LICENSE` | yes | geo | next representable float; no transcendentals |
| `geo` | 0.33.1 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `georust/geo@5ab50b072e` (its published commit) | yes | jagua-rs (default features off) | jagua-rs uses its buffer (through i_overlay) and polygon area, which call no `std` transcendentals; its geodesic, haversine, rhumb and affine algorithms do, and are not called |
| `geo-types` | 0.7.20 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | geo, jagua-rs | geometry types; `hypot` only in line-measure helpers jagua-rs does not call; `powi(2)` |
| `geographiclib-rs` | 0.2.7 | MIT | `LICENSE` | yes | geo | geodesics, not called; uses `libm` |
| `hash32` | 0.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | heapless | hashing; no float code |
| `heapless` | 0.8.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | rstar | fixed-capacity containers; no float code |
| `i_float` | 1.16.0 | MIT | `LICENSE` | yes | i_overlay, i_shape | fixed-point adapter of the buffer; every transcendental through `libm` |
| `i_key_sort` | 0.10.3 | MIT | none in the crate; `LICENSE` (MIT) at `iShape-Rust/iKeySort@10a9a72f0c` (its published commit) | yes | i_overlay | integer sorting; no float code |
| `i_overlay` | 4.5.2 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `iShape-Rust/iOverlay@9448d8da87` (its published commit) | yes | geo (buffer) | integer boolean operations and outlines; the round joins jagua-rs uses call `libm` through i_float; the miter join (`std` `f64::cos`, `tan`) and strokes are not used |
| `i_shape` | 1.18.0 | MIT | `LICENSE` | yes | i_overlay | shape types; no transcendentals |
| `i_tree` | 0.18.0 | MIT | `LICENSE` | yes | i_overlay | trees; no float code |
| `jagua-rs` | 2.0.0 | MPL-2.0 | `LICENSE` | **MPL-2.0**, unmodified (see the note above) | pathcraft-nest, sparrow (feature `spp`) | the collision detection engine, in `f32`: `std` `f32::sin_cos` and `atan2` for rotations (see the notes); `Instant::now()` stamps saved solutions |
| `numfmt` | 1.2.0 | MIT | `LICENSE` | yes | sparrow | number formatting for sparrow's log only (`std` `log10`, `powi`) |
| `rand` | 0.10.4 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | sparrow, geo, rand_distr, pathcraft-nest | `Xoshiro256PlusPlus`, uniform ranges, `choose`, `shuffle`: integer and float arithmetic, no transcendentals; `ln`/`exp` only in weighted sampling, which sparrow does not use |
| `rand_core` | 0.10.1 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | rand, rand_pcg, chacha20, getrandom | generator traits; no float code |
| `rand_distr` | 0.6.0 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | sparrow | `Normal` (ziggurat): `exp` and `ln` through num-traits, `std` in this graph (see the notes) |
| `rand_pcg` | 0.10.3 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | geo | a generator geo's buffer does not use; no float code |
| `robust` | 1.2.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | geo | Shewchuk's adaptive predicates; no transcendentals |
| `rstar` | 0.12.2 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `georust/rstar@c8c5bf9e41` (its published commit) | yes | geo, geo-types | R-tree; its bulk load and removal size the tree with `std` `f32::log` and `powf`; not on jagua-rs's paths |
| `sif-itree` | 0.4.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | geo | interval tree; no transcendentals |
| `sparrow` | 0.3.0 at `b8ef033120` | MIT | `LICENSE` | yes | pathcraft-nest (git, see the note above) | the search: seeded by the caller, `std` `f32::powi` in its overlap proxy (`powi(2)`) and failure-based decay; time and threads in the notes |
| `stable_deref_trait` | 1.2.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | heapless | a marker trait; no float code |
| `svg` | 0.18.0 | Apache-2.0 OR MIT | `LICENSE.md` (both licences and their notices) | yes | jagua-rs, sparrow | SVG export, not called |
| `tap` | 1.0.1 | MIT | `LICENSE.txt` | yes | sparrow | method-chaining helpers; no float code |

### Fuzzing (the `fuzz/` crate, a development tool)

The fuzz targets (`cargo xtask fuzz`; docs/workflow.md, "Fuzzing") link `libfuzzer-sys`. The
crate `fuzz/` is not a workspace member, has its own `Cargo.lock`, and is built only by
`cargo fuzz` on a nightly toolchain: nothing here reaches a PathCraft binary, a release or any
output, and `cargo deny` (which checks the workspace) does not see it. Each row was read from the
crate source in `~/.cargo/registry/src`.

Notes:

* **`libfuzzer-sys` bundles LLVM's libFuzzer** (its `libfuzzer/` directory, C++, compiled by its
  `build.rs` through `cc`). Every source file there carries the header "Part of the LLVM Project,
  under the Apache License v2.0 with LLVM Exceptions" and
  `SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception`; the crate ships no licence file for
  that directory. The crate's `license` field (`(MIT OR Apache-2.0) AND NCSA`) and its README
  ("All files in the `libfuzzer` directory are licensed NCSA") still name NCSA, the licence LLVM
  used before 2019; the files themselves do not. Apache-2.0 with the LLVM exception is Apache-2.0
  with added permissions; NCSA, should it apply, is a permissive notice licence that is not on
  the allow-list of AGENTS.md rule 5. The owner allowed both, Apache-2.0 WITH LLVM-exception
  and NCSA, for the `fuzz/` development crate only (2026-11-23): it is outside the workspace and
  never linked into a PathCraft binary, so the allow-list for shipped code is unchanged.
* **Also built for it**, with rows in the "Desktop UI" table (their licences unchanged): `cc`,
  `find-msvc-tools`, `jobserver`, `libc`, `shlex` (build time: compiling libFuzzer).

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `libfuzzer-sys` | 0.4.13 | wrapper: MIT OR Apache-2.0; bundled libFuzzer: Apache-2.0 WITH LLVM-exception (see the note) | `LICENSE-MIT`, `LICENSE-APACHE`; the headers of every file in `libfuzzer/` | wrapper yes; libFuzzer **Apache-2.0 only** (with the LLVM exception) | fuzz (dev only, not shipped) | dev only: never linked into a PathCraft binary |
| `arbitrary` | 1.5.0 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via libfuzzer-sys | dev only |

### Desktop UI (L6 and L7 only)

The desktop app and its UI crate (M2.1): egui 0.37.0, eframe 0.37.0 on wgpu 30.0.1, winit
0.30.13, egui_kittest 0.37.0 for the headless test harness, skrifa 0.44.0 (egui's font
parser, used directly to check font files), and rfd 0.18.0 for the native file dialogs (M2b.5,
`apps/pathcraft` only). Every crate below is reached only from
`crates/ui-egui` and `apps/pathcraft`; `cargo xtask layers` keeps them out of L0–L5 and the
oracle, so none of them can influence G-code, verification or any command output, and none is
audited for transcendental calls. Each row was generated from the lock file and the licence
files read in the crate source (`~/.cargo/registry/src`); where a crate ships no licence file,
the files at the repository commit it was published from (`.cargo_vcs_info.json`) were read.
"Used by" names the dependency that pulls the crate in and the Tier 1 desktops it is built for.
Some crates of the graph are compiled for no target with the features in use: optional
dependencies that `cargo metadata` resolves although their feature is off (eframe's `glow`
backend: egui_glow, glutin and its helpers; glifo, for vello_cpu's `text` feature; termcolor;
five objc2 framework crates). `cargo tree` and `cargo deny` leave them out; their rows say "not
compiled". Crates that are only in `Cargo.lock` and in no graph (objc2-ui-kit's optional iOS
frameworks, such as objc2-cloud-kit) are not listed.

Notes:

* **egui's bundled fonts are used (D45).** egui is built with `default_fonts` and
  `monochrome_emoji_fonts`, which embed the four fonts of `epaint_default_fonts` (read from `fonts/`
  in the crate): Ubuntu Light (Ubuntu Font Licence 1.0, `UFL.txt`), Noto Emoji (SIL OFL 1.1,
  `OFL.txt`), Hack (MIT, Source Foundry Authors, with the Bitstream Vera licence of the Vera glyphs
  it derives from, `Hack-Regular.txt`) and emoji-icon-font (MIT, John Slegers,
  `emoji-icon-font-mit-license.txt`), plus `egui-icons.ttf`, a five-glyph subset of emoji-icon-font
  under its licence (`egui-icons.txt`). The owner allowed OFL-1.1 and the Ubuntu Font Licence for
  this crate only (`deny.toml` exceptions). These licences cover the font files, not the program
  that embeds them or anything it outputs; a binary release must ship the four licence texts
  (`cargo xtask dist` packs them, with `egui-icons.txt`, under `licences/egui-fonts/`). Fonts from `PATHCRAFT_FONTS_DIR` come before them (rule 8).
* **eframe's built-in window icon** (egui's logo, `eframe/data/icon.png`, MIT OR Apache-2.0
  with eframe) is compiled in but never shown: the app sets its own icon, drawn in code
  (`apps/pathcraft/src/icon.rs`).
* **objc2 crates (macOS only)**: their repository's `LICENSE.md` names MIT (objc2, block2,
  objc2-foundation, objc2-encode) or Zlib OR Apache-2.0 OR MIT (the others), and adds that the
  framework crates are generated from Apple SDK headers, whose Xcode licence may bear on
  redistribution. Every Rust GUI on macOS uses them through winit; recorded for the owner
  before the first macOS release.
* **dispatch 0.2.0 (macOS only)** ships no licence file, and its repository has none; only its
  `license = "MIT"` field states the licence.
* **The file dialogs (rfd, M2b.5)** are built with only its `xdg-portal` feature (no default
  features, so neither `wayland` nor `gtk3`): on Linux it adds rfd itself (its pollster 1.0.1 is
  eframe's) and no C build dependency. It asks the XDG desktop portal over D-Bus through
  **libdbus**, which it loads at run time with `dlopen` (`libdbus-1.so.3`), like libwayland: a
  system library of every Linux desktop, under AFL-2.1 OR GPL-2.0-or-later, neither linked nor
  shipped. When no portal answers it runs the **zenity** program (GPL) if it is installed, as a
  separate process; nothing of it is linked or shipped either. rfd's GTK3 backend was not chosen:
  GTK is LGPL and `gtk-sys` links it at build time through pkg-config. rfd's `window_identifier`
  module carries its own MIT `LICENSE` (Bilal Elmoussaoui, from ashpd), read with rfd's. On
  Windows and macOS rfd uses the system dialogs through `windows-sys` and the objc2 crates already
  listed, and dispatch2 (macOS).
* **The clipboard on Wayland** (eframe's `clipboard` feature, through arboard's Wayland
  data-control backend, Linux only) adds wl-clipboard-rs and tree_magic_mini with its
  helpers (petgraph, fixedbitset, hashbrown 0.15.5, foldhash 0.1.5, nom 8.0.0, os_pipe).
  tree_magic_mini is built without `with-gpl-data`, so it embeds no MIME database; it reads
  the system's shared-mime-info files (GPL) at run time from the XDG data directories, if
  present, and neither links nor ships them.
* **Build-time C**: `wayland-backend` (Linux) compiles a small C file with `cc` in its build
  script; the app links libwayland at run time (`wayland-dlopen`), so no system library is
  needed to build. L0–L5 stay free of C build dependencies (§11).
* **Held back** to versions at least two weeks old: arboard 3.6.1, cc 1.8.0, combine 4.6.8,
  find-msvc-tools 0.1.14, libc 0.2.190, memmap2 0.9.11, ordered-float 5.5.0, redox_syscall 0.9.4,
  rustix 1.1.5, smallvec 1.16.3, tokio 1.53.3 (web target only), unicode-width 0.2.2, uuid 1.28.0,
  and with egui 0.37: accesskit 0.25.1, accesskit_consumer 0.39.1, unicode-properties 0.1.4,
  wl-clipboard-rs 0.9.4. **clipboard-win 5.4.3** (Windows clipboard) is five days old: every earlier
  version is yanked, which `cargo deny` refuses.
* tokio (1.53.3, features `rt` and `time`, no `net`) and getrandom reach the build only through
  wgpu's and winit's web support and ahash's hash seeds; no network crate is added.

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `accesskit` | 0.25.1 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `AccessKit/accesskit@ce8164ba92` (its published commit) | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `accesskit_consumer` | 0.39.1 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `AccessKit/accesskit@ce8164ba92` (its published commit) | yes | egui_kittest (tests and the `harness` feature only); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `ahash` | 0.8.12 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `allocator-api2` | 0.2.21 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `android-activity` | 0.6.1 | MIT OR Apache-2.0 | `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `android-properties` | 0.2.2 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `android_system_properties` | 0.1.6 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `arboard` | 3.6.1 | MIT OR Apache-2.0 | `LICENSE-APACHE.txt`, `LICENSE-MIT.txt` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `arrayref` | 0.3.9 | BSD-2-Clause | `LICENSE` | no MIT option: BSD-2-Clause (allowed; notice condition) | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `arrayvec` | 0.7.8 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `as-raw-xcb-connection` | 1.0.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `ash` | 0.38.0+1.3.281 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `atomic-waker` | 1.1.2 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-THIRD-PARTY` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `autocfg` | 1.5.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | build time only |
| `bit-set` | 0.10.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `bit-vec` | 0.9.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `bitflags` | 1.3.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `block2` | 0.5.1 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@4fc083f1c6` (its published commit) | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `block2` | 0.6.2 | MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@b4167b582b` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `bumpalo` | 3.20.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `bytemuck_derive` | 1.12.1 | Zlib OR Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `byteorder-lite` | 0.1.0 | Unlicense OR MIT | `LICENSE-MIT`, `UNLICENSE` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `bytes` | 1.12.1 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `calloop` | 0.13.0 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `calloop` | 0.14.5 | MIT | `LICENSE.txt` | yes | eframe; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `calloop-wayland-source` | 0.3.0 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `calloop-wayland-source` | 0.4.1 | MIT | `LICENSE.txt` | yes | eframe; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `cc` | 1.8.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | build time only |
| `cfg_aliases` | 0.2.2 | MIT | `LICENSE`, `NOTICES.md` | yes | winit; Linux/Windows/macOS | build time only |
| `cgl` | 0.3.2 | MIT OR Apache-2.0 | `COPYING`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | glutin; macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `clipboard-win` | 5.4.3 | BSL-1.0 | none in the crate; `LICENSE` at `DoumanAsh/clipboard-win@ed27008ae5` (its published commit) | no MIT option: BSL-1.0 (allowed; notice condition) | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `codespan-reporting` | 0.13.1 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `color` | 0.3.3 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `combine` | 4.6.8 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `concurrent-queue` | 2.5.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `core-foundation` | 0.9.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `core-foundation-sys` | 0.8.7 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `core-graphics` | 0.23.2 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `core-graphics-types` | 0.1.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `crunchy` | 0.2.4 | MIT | `LICENSE` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `cursor-icon` | 1.2.0 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `dispatch` | 0.2.0 | MIT | **none**: no licence file in the crate or its repository (`SSheldon/rust-dispatch`); only the `license = "MIT"` field | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `dispatch2` | 0.3.1 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@8852b42419` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `dlib` | 0.5.3 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `document-features` | 0.2.12 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `downcast-rs` | 1.2.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `dpi` | 0.1.2 | Apache-2.0 AND MIT | `LICENSE`, `LICENSE-LIBM-MIT` | **Apache-2.0 and MIT** (both apply) | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `ecolor` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `eframe` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@3c6eb8261c` (its published commit) | yes | app (window and event loop); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `egui` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | ui-egui, app (GUI toolkit); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `egui-wgpu` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | eframe; ui-egui (the 3D view's paint callback, feature `wgpu`); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `egui-winit` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `egui_glow` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | eframe (its `glow` feature, off); Linux/Windows/macOS/web | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `egui_kittest` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@9d317be94f` (its published commit) | yes | ui-egui (dev, `harness` feature: headless test harness); pathcraft (feature `snapshot`, with its `wgpu` feature: the offscreen snapshot example); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `emath` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `epaint` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@841a328ba2` (the `0.37.0` tag; its published commit 7c0b404022 is not on GitHub) | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `epaint_default_fonts` | 0.37.0 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | none for the code in the crate; `fonts/UFL.txt`, `fonts/OFL.txt`, `fonts/Hack-Regular.txt` (MIT and Bitstream Vera), `fonts/emoji-icon-font-mit-license.txt`, `fonts/egui-icons.txt` (a subset of emoji-icon-font, its MIT licence) | no (fonts: OFL-1.1, Ubuntu Font Licence; D45, this crate only) | epaint (`default_fonts` and `monochrome_emoji_fonts`, the bundled UI fonts); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `errno` | 0.3.14 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `error-code` | 3.4.0 | BSL-1.0 | `LICENSE` | no MIT option: BSL-1.0 (allowed; notice condition) | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `euclid` | 0.22.14 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `fax` | 0.2.7 | MIT | `LICENSE` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `fearless_simd` | 0.4.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `find-msvc-tools` | 0.1.14 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | build time only |
| `fixedbitset` | 0.5.7 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe (clipboard, through tree_magic_mini); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `foldhash` | 0.1.5 | Zlib | `LICENSE` | no MIT option: Zlib (allowed; notice condition) | eframe (clipboard, through tree_magic_mini); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `foldhash` | 0.2.0 | Zlib | `LICENSE` | no MIT option: Zlib (allowed; notice condition) | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `font-types` | 0.12.7 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `foreign-types` | 0.5.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `foreign-types-macros` | 0.2.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `foreign-types-shared` | 0.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `futures-core` | 0.3.34 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `futures-task` | 0.3.34 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `futures-util` | 0.3.34 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `gethostname` | 1.1.0 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `getrandom` | 0.3.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `getrandom` | 0.4.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `gl_generator` | 0.14.0 | Apache-2.0 | none in the crate; `LICENSE` at `brendanzab/gl-rs@ea503e8d5f` (its published commit) | **Apache-2.0 only** | eframe; Windows | build time only |
| `glifo` | 0.3.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | vello_cpu (its `text` feature, off); Linux/Windows/macOS/web | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `glow` | 0.17.0 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `glutin` | 0.32.3 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | eframe (its `glow` feature, off); Linux/Windows/macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `glutin-winit` | 0.5.0 | MIT | `LICENSE` | yes | eframe (its `glow` feature, off); Linux/Windows/macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `glutin_egl_sys` | 0.7.1 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | glutin; Linux/Windows | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `glutin_glx_sys` | 0.6.1 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | glutin; Linux | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `glutin_wgl_sys` | 0.6.1 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `gpu-allocator` | 0.28.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `guillotiere` | 0.7.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `half` | 2.7.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `harfrust` | 0.12.0 | MIT | `LICENSE` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `hashbrown` | 0.15.5 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe (clipboard, through tree_magic_mini); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `hashbrown` | 0.16.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `hashbrown` | 0.17.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `hermit-abi` | 0.5.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `image` | 0.25.10 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `indexmap` | 2.14.2 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `itertools` | 0.15.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `jni` | 0.22.4 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `jni-rs/jni-rs@5ae9458a4e` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `jni-macros` | 0.22.4 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `jni-rs/jni-rs@33045a1241` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `jni-sys` | 0.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `jni-sys` | 0.4.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `jni-sys-macros` | 0.4.1 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `jni-rs/jni-sys@64d77b7a5f` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `jobserver` | 0.1.35 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `js-sys` | 0.3.106 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `khronos-egl` | 6.0.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `khronos_api` | 3.1.0 | Apache-2.0 | none in the crate; `LICENSE` at `brendanzab/gl-rs@f150967b1c` (its published commit) | **Apache-2.0 only** | eframe; Windows | build time only |
| `kittest` | 0.5.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui_kittest (tests and the `harness` feature only); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `kurbo` | 0.13.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `libc` | 0.2.190 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; rfd; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `libloading` | 0.8.9 | ISC | `LICENSE` | no MIT option: ISC (allowed; notice condition) | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `libredox` | 0.1.25 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `linebender_resource_handle` | 0.1.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `linux-raw-sys` | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `linux-raw-sys` | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `litrs` | 1.0.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `lock_api` | 0.4.14 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `log` | 0.4.35 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; rfd; pathcraft (captures rfd's failures); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `memmap2` | 0.9.11 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `moxcms` | 0.8.1 | BSD-3-Clause OR Apache-2.0 | `LICENSE-APACHE.md`, `LICENSE.md` | no MIT option; BSD-3-Clause binds no one beyond a notice, like MIT | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `naga` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; ui-egui (through wgpu: the 3D view's shader validation test); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `naga-types` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `ndk` | 0.9.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `rust-mobile/ndk@49bbbba16c` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `ndk-context` | 0.1.1 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `rust-windowing/android-ndk-rs@10f2ba388f` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `ndk-sys` | 0.6.0+11769913 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `rust-mobile/ndk@49bbbba16c` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `nohash-hasher` | 0.2.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `nom` | 8.0.0 | MIT | `LICENSE` | yes | eframe (clipboard, through tree_magic_mini); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `num-traits` | 0.2.19 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `num_enum` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-BSD`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `num_enum_derive` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-BSD`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `objc-sys` | 0.3.5 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@4fc083f1c6` (its published commit) | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2` | 0.5.3 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@5237cbf081` (its published commit) | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2` | 0.6.5 | MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@d7d2fa23ce` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-app-kit` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-core-data` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | objc2-app-kit 0.2.2 (its `objc2-core-data` feature, off); macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `objc2-core-foundation` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-core-graphics` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-core-image` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | objc2-app-kit 0.2.2 (its `objc2-core-image` feature, off); macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `objc2-encode` | 4.1.0 | MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@8d214f5477` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-foundation` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-foundation` | 0.3.2 | MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-io-surface` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | objc2-core-graphics (its `objc2-io-surface` feature, off); macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `objc2-metal` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | objc2-core-image, objc2-quartz-core 0.2.2; macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `objc2-metal` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-quartz-core` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | objc2-app-kit 0.2.2 (its `objc2-quartz-core` feature, off); macOS | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `objc2-quartz-core` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-ui-kit` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-ui-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-uniform-type-identifiers` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | rfd (through objc2-app-kit's UTType feature, shared with eframe); macOS | UI only (L6/L7); does not reach G-code or any command output |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `orbclient` | 0.3.55 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `ordered-float` | 5.5.0 | MIT | `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `os_pipe` | 1.2.3 | MIT | `LICENSE` | yes | eframe (clipboard, through wl-clipboard-rs); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `parking_lot` | 0.12.5 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `parking_lot_core` | 0.9.12 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `peniko` | 0.6.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `percent-encoding` | 2.3.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; rfd; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `petgraph` | 0.8.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe (clipboard, through tree_magic_mini); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `pin-project` | 1.1.13 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `pin-project-internal` | 1.1.13 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `pin-project-lite` | 0.2.19 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | build time only |
| `plain` | 0.2.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `polling` | 3.11.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `pollster` | 1.0.3 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; rfd (waits for the portal's answer); pathcraft (feature `snapshot`: the offscreen snapshot example); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `polycool` | 0.4.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `portable-atomic` | 1.15.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `portable-atomic-util` | 0.2.8 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `presser` | 0.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `proc-macro-crate` | 3.5.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `profiling` | 1.0.18 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `aclysma/profiling@8271551172` (its published commit) | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `pxfm` | 0.1.30 | BSD-3-Clause OR Apache-2.0 | `LICENSE-APACHE.md`, `LICENSE.md` | no MIT option; BSD-3-Clause binds no one beyond a notice, like MIT | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `quick-error` | 2.0.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `quick-xml` | 0.41.0 | MIT | `LICENSE-MIT.md` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `r-efi` | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | none in the crate; `AUTHORS` (licence section with the MIT and Apache-2.0 texts), README | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `r-efi` | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | none in the crate; `AUTHORS` (licence section with the MIT and Apache-2.0 texts), README | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `range-alloc` | 0.1.5 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE.md`, `LICENSE-MIT.md`, `LICENSE-ZLIB.md` | yes | winit; rfd; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `raw-window-metal` | 1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `read-fonts` | 0.41.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `redox_syscall` | 0.4.1 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `redox_syscall` | 0.5.18 | MIT | `LICENSE` | yes | egui; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `redox_syscall` | 0.9.4 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `renderdoc-sys` | 1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `rfd` | 0.18.0 | MIT | `LICENSE`, and `src/backend/xdg_desktop_portal/window_identifier/LICENSE` (MIT) | yes | pathcraft (the native open and save dialogs, feature `xdg-portal` only, M2b.5); Linux/Windows/macOS | UI only (L7); picks paths, does not reach G-code or any command output |
| `rustc-hash` | 1.1.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `rustc-hash` | 2.1.3 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `rustix` | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `rustix` | 1.1.5 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `rustversion` | 1.0.23 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `same-file` | 1.0.6 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `scoped-tls` | 1.0.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `scopeguard` | 1.2.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `sctk-adwaita` | 0.10.1 | MIT | `LICENSE` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `self_cell` | 1.3.0 | Apache-2.0 OR GPL-2.0-only | `LICENSE-APACHE`, `LICENSE-GPLv2` | **Apache-2.0 only** | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `semver` | 1.0.28 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `send_wrapper` | 0.6.0 | MIT OR Apache-2.0 | `LICENSE-APACHE.txt`, `LICENSE-MIT.txt` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `serde_spanned` | 1.1.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui_kittest (tests and the `harness` feature only); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | build time only |
| `simd_cesu8` | 1.2.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `simdutf8` | 0.1.5 | MIT OR Apache-2.0 | `LICENSE-Apache`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `skrifa` | 0.44.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | ui-egui (font check), via egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `slab` | 0.4.12 | MIT | `LICENSE` | yes | egui; winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `slotmap` | 1.1.1 | Zlib | `LICENSE` | no MIT option: Zlib (allowed; notice condition) | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `smallvec` | 1.16.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `smithay-client-toolkit` | 0.19.2 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `smithay-client-toolkit` | 0.20.0 | MIT | `LICENSE.txt` | yes | eframe; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `smithay-clipboard` | 0.7.3 | MIT | `LICENSE` | yes | eframe; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `smol_str` | 0.2.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `spirv` | 0.4.0+sdk-1.4.341.0 | Apache-2.0 | none in the crate; `LICENSE` at `gfx-rs/rspirv@8afc3d0ac8` (its published commit) | **Apache-2.0 only** | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `static_assertions` | 1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `strict-num` | 0.1.1 | MIT | `LICENSE` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `termcolor` | 1.4.1 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes (MIT) | codespan-reporting (its `termcolor` feature, off); Linux/Windows/macOS/web | not compiled: an optional dependency whose feature is off, which `cargo metadata` still resolves (see the text above the notes) |
| `thiserror` | 1.0.69 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `thiserror-impl` | 1.0.69 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `thiserror-impl` | 2.0.21 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `tiff` | 0.11.3 | MIT | `LICENSE` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `tiny-skia` | 0.11.4 | BSD-3-Clause | `LICENSE` | no MIT option: BSD-3-Clause (allowed; notice condition) | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `tiny-skia-path` | 0.11.4 | BSD-3-Clause | `LICENSE` | no MIT option: BSD-3-Clause (allowed; notice condition) | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `tokio` | 1.53.3 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `toml` | 1.1.8+spec-1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui_kittest (tests and the `harness` feature only); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `toml_datetime` | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `toml_edit` | 0.25.17+spec-1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `toml_parser` | 1.1.5+spec-1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `tracing` | 0.1.44 | MIT | `LICENSE` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `tracing-core` | 0.1.36 | MIT | `LICENSE` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `tree_magic_mini` | 3.2.2 | MIT | `LICENSE` | yes | eframe (clipboard, through wl-clipboard-rs; MIME detection); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `type-map` | 0.5.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `unicode-general-category` | 1.1.0 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `unicode-properties` | 0.1.4 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `unicode-segmentation` | 1.13.3 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `unicode-width` | 0.2.2 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `uuid` | 1.28.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `vello_common` | 0.2.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `vello_cpu` | 0.2.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `version_check` | 0.9.5 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | build time only |
| `walkdir` | 2.5.0 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `wasip2` | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wasm-bindgen` | 0.2.129 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wasm-bindgen-futures` | 0.4.79 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wasm-bindgen-macro` | 0.2.129 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wasm-bindgen-macro-support` | 0.2.129 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wasm-bindgen-shared` | 0.2.129 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-backend` | 0.3.17 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-client` | 0.31.15 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-csd-frame` | 0.3.0 | MIT | `LICENSE` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-cursor` | 0.31.14 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-protocols` | 0.32.13 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-protocols-experimental` | 20250721.0.1 | MIT | `LICENSE.txt` | yes | eframe; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-protocols-misc` | 0.3.12 | MIT | `LICENSE.txt` | yes | eframe; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-protocols-plasma` | 0.3.12 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-protocols-wlr` | 0.3.12 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-scanner` | 0.31.11 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `wayland-sys` | 0.31.11 | MIT | `LICENSE.txt` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `web-sys` | 0.3.106 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `web-time` | 1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `weezl` | 0.1.12 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; ui-egui (through egui-wgpu: the 3D view); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-core` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-core-deps-apple` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-core-deps-emscripten` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-core-deps-wasm` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-core-deps-windows-linux-android` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-hal` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-naga-bridge` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wgpu-types` | 30.0.1 | MIT OR Apache-2.0 | `LICENSE.APACHE`, `LICENSE.MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `winapi-util` | 0.1.11 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | build time only |
| `windows` | 0.62.2 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-collections` | 0.3.2 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-future` | 0.3.2 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-implement` | 0.60.2 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-interface` | 0.59.3 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | egui; winit; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-numerics` | 0.3.1 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-result` | 0.4.1 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-strings` | 0.5.1 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-sys` | 0.52.0 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-sys` | 0.59.0 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; rfd; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-targets` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows-threading` | 0.2.1 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `windows_aarch64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_aarch64_msvc` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_i686_gnu` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_i686_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_i686_msvc` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_x86_64_gnu` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_x86_64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `windows_x86_64_msvc` | 0.52.6 | MIT OR Apache-2.0 | `license-apache-2.0`, `license-mit` | yes | winit; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `winit` | 0.30.13 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | app (window and event loop); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `winnow` | 1.0.4 | MIT | `LICENSE-MIT` | yes | winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `wit-bindgen` | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | egui; winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `wl-clipboard-rs` | 0.9.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe (clipboard, through arboard's Wayland data-control backend); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `x11-dl` | 2.21.0 | MIT | `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `x11rb` | 0.13.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `x11rb-protocol` | 0.13.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `xcursor` | 0.3.11 | MIT | `LICENSE` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `xkbcommon-dl` | 0.4.2 | MIT | `LICENSE` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `xkeysym` | 0.2.1 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `xml-rs` | 0.8.29 | MIT | `LICENSE` | yes | eframe; Windows | build time only |
| `zerocopy` | 0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-BSD`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `zerocopy-derive` | 0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-BSD`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `zune-core` | 0.5.3 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `zune-jpeg` | 0.5.15 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |

## Build tools

Tools that build the release packages (M5.29, `cargo xtask package`). They are not linked into
PathCraft, and their own dependency graphs have no rows above. What a tool puts into a package
is named in the last column; everything else in the packages is PathCraft's own (the
executables, the icons rendered from `apps/pathcraft/src/icon.rs`, the licence texts, the files of
`apps/pathcraft/packaging/`). Each licence was read from the files named: in the crate's source
from crates.io, in the installed package, or in the project's repository at the version used.

Notes:

* **cargo-packager is installed with native TLS** (`cargo xtask package` names the command):
  its default build uses rustls and so `webpki-roots` (CDLA-Permissive-2.0, not on the allow-list
  of AGENTS.md rule 5). With `--no-default-features --features cli,native-tls,native-tls/alpn`
  its graph on Linux (`cargo tree`, 230 crates) is MIT, Apache-2.0, BSD, ISC, Zlib and
  Unicode-3.0, plus `option-ext` 0.2.0 (MPL-2.0, unmodified from crates.io) and the system's
  OpenSSL 3 (Apache-2.0) on Linux; on Windows and macOS native TLS is the system's.
* **NSIS: zlib only.** The setup holds NSIS's stub (`zlib-amd64-unicode`: the exehead and zlib's
  inflate) and the Modern UI resources, all Zlib, which asks for no notice in a binary.
  PathCraft's template (`apps/pathcraft/packaging/installer.nsi`) sets the zlib compressor and
  calls no plugin, so NSIS's LZMA module (CPL-1.0, a copyleft licence) and bzip2 module, and the
  two plugin DLLs cargo-packager downloads for its own template (`ApplicationID.dll`,
  `nsis_tauri_utils.dll`, licences not read), stay out of the setup; an xtask test holds the
  template to that. On Windows cargo-packager downloads NSIS 3.09 from
  `tauri-apps/binary-releases` (checked by its SHA-1); its COPYING is to be read on the first
  Windows build (docs/roadmap.md, "Open").
* **The AppImage carries third-party code: its runtime and `AppRun`** (AppImageKit, commit
  `5735cc5`; the runtime is the 193,728 bytes in front of the squashfs image). `runtime.c` and
  `AppRun.c` are MIT. The runtime links squashfuse (BSD-2-Clause) statically, and, by its build
  script at that commit, liblzma of xz and libappimage's hash library, whose licences are not
  read; it loads libfuse 2 from the system at run time and links zlib dynamically. MIT and
  BSD-2-Clause ask for their notices in a binary distribution, which the AppImage does not carry
  yet, and which xz release (and so which liblzma licence) is linked is not known. The AppImage
  is built and checked, but released only once the owner has decided (docs/roadmap.md, "Open").

| Tool | Version read | Licence | Licence files read | What reaches a package |
|---|---|---|---|---|
| `cargo-packager` | 0.11.8 (crates.io) | Apache-2.0 OR MIT | `LICENSE_MIT`, `LICENSE_APACHE-2.0` | none of its code: it writes the `.deb`'s archives, `control`, `md5sums` and desktop entry, lays out the AppDir and renders PathCraft's NSIS template |
| NSIS | 3.09 (Ubuntu 24.04, `nsis` 3.09-4ubuntu1) | Zlib; its LZMA module CPL-1.0 with an exception, its bzip2 module the bzip2 licence; build and documentation files MIT, NTP, wxWindows | `/usr/share/doc/nsis/copyright` (the upstream terms per file) | the setup's stub and Modern UI resources (Zlib; see the note) |
| linuxdeploy | continuous, commit `659c9db` (from `tauri-apps/binary-releases`) | MIT | `LICENSE.txt` of `linuxdeploy/linuxdeploy` | nothing itself: it lays out the AppDir and would copy linked libraries (the executables link only glibc and libgcc_s, which it leaves to the system) |
| linuxdeploy-plugin-appimage | continuous (with its appimagetool) | MIT | `LICENSE.txt` of `linuxdeploy/linuxdeploy-plugin-appimage` | the AppImage's squashfs image, and the runtime in front of it (next row) |
| AppImage runtime and `AppRun` | AppImageKit `5735cc5` | MIT (`runtime.c`, `AppRun.c`); squashfuse BSD-2-Clause; liblzma and libappimage's hash library not read | `LICENSE` of `AppImage/AppImageKit` at `5735cc5`; `LICENSE` of `vasi/squashfuse` | **the AppImage's runtime and `AppRun`** (see the note) |

## Assets

Icons, images, part and CAD files, machine and tool data. Fonts are never committed (golden
rule 8), except the single-line fonts of D153 and D163, kept unmodified (`cargo xtask assets` checks
each by name and SHA-256). A path ending in `/` covers a directory.

| Path | Author | Source | Licence |
|---|---|---|---|
| `crates/engine/fonts/hershey/` | The nine Hershey fonts (HersheyGothEnglish, HersheySans1, HersheySansMed, HersheyScript1, HersheyScriptMed, HersheySerifBold, HersheySerifBoldItalic, HersheySerifMed, HersheySerifMedItalic): drawn by Dr. A. V. Hershey at the U.S. National Bureau of Standards, data format by James Hurt (Cognition, Inc.); SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), adapted from emergent.unpythonic.net/software/hershey by way of Marty McGuire's "Hershey Fonts in SVG" | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D153) | Hershey Fonts notice (in each file's metadata and `crates/engine/fonts/hershey/HERSHEY-NOTICE.txt`; shipped in every package): use for any purpose with the acknowledgements, never converted to the U.S. NTIS format |
| `crates/engine/fonts/ems/EMSAllure.svg` | EMSAllure: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Allura: Copyright 2010 The Allura Project Authors (https://github.com/googlefonts/allura); no Reserved Font Name | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/google/fonts at d50d12f162efc7bde4ce60f64b03949c56c9f317, `ofl/allura/OFL.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSFelix.svg` | EMSFelix: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Felipa: Copyright (c) 2011 Fontstage (info@fontstage.com), Reserved Font Name 'Felipa' (not the EMS name) | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/google/fonts at d50d12f162efc7bde4ce60f64b03949c56c9f317, `ofl/felipa/OFL.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSNixish.svg` | EMSNixish: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Nixie One: Copyright (c) 2011 by Jovanny Lemonad (http://www.jovanny.ru); no Reserved Font Name | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/google/fonts at d50d12f162efc7bde4ce60f64b03949c56c9f317, `ofl/nixieone/OFL.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSNixishItalic.svg` | EMSNixishItalic: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Nixie One: Copyright (c) 2011 by Jovanny Lemonad (http://www.jovanny.ru); no Reserved Font Name | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/google/fonts at d50d12f162efc7bde4ce60f64b03949c56c9f317, `ofl/nixieone/OFL.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSOsmotron.svg` | EMSOsmotron: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Orbitron: Copyright 2018 The Orbitron Project Authors (https://github.com/theleagueof/orbitron), Reserved Font Name "Orbitron" (not the EMS name) | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/google/fonts at d50d12f162efc7bde4ce60f64b03949c56c9f317, `ofl/orbitron/OFL.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSReadability.svg` | EMSReadability: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Source Sans Pro Light: Copyright 2010-2018 Adobe (http://www.adobe.com/), Reserved Font Name 'Source' (not in the EMS name); Source is a trademark of Adobe | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/adobe-fonts/source-sans, release 2.040R-ro/1.090R-it (commit a9b88e4e41859f7aaf7077cb365764249efe9885), `LICENSE.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSReadabilityItalic.svg` | EMSReadabilityItalic: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Source Sans Pro Light: Copyright 2010-2018 Adobe (http://www.adobe.com/), Reserved Font Name 'Source' (not in the EMS name); Source is a trademark of Adobe | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/adobe-fonts/source-sans, release 2.040R-ro/1.090R-it (commit a9b88e4e41859f7aaf7077cb365764249efe9885), `LICENSE.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `crates/engine/fonts/ems/EMSTech.svg` | EMSTech: a single-line derivative created by Sheldon B. Michaels, SVG conversion by Windell H. Oskay, Evil Mad Scientist Laboratories (publisher), of Architects Daughter: Copyright (c) 2010, Kimberly Geswein (kimberlygeswein.com); no Reserved Font Name | https://gitlab.com/inkscape/extensions, `svg_fonts/`, commit 8a8775c6aafaa5221369917949f9fe7c1b05b28c; unmodified (D163). Upstream licence read from github.com/google/fonts at d50d12f162efc7bde4ce60f64b03949c56c9f317, `ofl/architectsdaughter/OFL.txt` | OFL-1.1 (`crates/engine/fonts/ems/OFL.txt`, with the upstream copyright notices; shipped in every package) |
| `machines/generic-grbl-300x300.json` | The PathCraft contributors | original, generic values (architecture §5 example) | MIT OR Apache-2.0 |
| `machines/generic-linuxcnc-400x300.json` | The PathCraft contributors | original, generic values (a test machine for the LinuxCNC post) | MIT OR Apache-2.0 |
| `machines/generic-grbl-dc-300x180.json` | The PathCraft contributors | original, generic values (machine library: small router, DC spindle) | MIT OR Apache-2.0 |
| `machines/generic-grbl-dc-laser-400x400.json` | The PathCraft contributors | original, generic values (machine library: mid-size router, DC spindle and laser module) | MIT OR Apache-2.0 |
| `machines/generic-grbl-trim-600x600.json` | The PathCraft contributors | original, generic values (machine library: router, trim router) | MIT OR Apache-2.0 |
| `machines/generic-grbl-vfd-laser-800x800.json` | The PathCraft contributors | original, generic values (machine library: large router, 0.8 kW VFD spindle and laser module) | MIT OR Apache-2.0 |
| `machines/generic-grbl-vfd-1000x1000.json` | The PathCraft contributors | original, generic values (machine library: large router, 2.2 kW VFD spindle) | MIT OR Apache-2.0 |
| `machines/generic-linuxcnc-4axis-400x300.json` | The PathCraft contributors | original, generic values (machine library: mill with a rotary A axis, the 4-axis test machine) | MIT OR Apache-2.0 |
| `machines/generic-linuxcnc-mill-250x150.json` | The PathCraft contributors | original, generic values (machine library: small bench mill) | MIT OR Apache-2.0 |
| `machines/generic-linuxcnc-mill-400x200.json` | The PathCraft contributors | original, generic values (machine library: larger bench mill) | MIT OR Apache-2.0 |
| `machines/generic-linuxcnc-vfd-600x900.json` | The PathCraft contributors | original, generic values (machine library: router, 1.5 kW VFD spindle) | MIT OR Apache-2.0 |
| `corpus/01-block/part.stl` | The PathCraft contributors | generated by `lattice_box` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/02-wide-plate/part.stl` | The PathCraft contributors | generated by `lattice_box` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/03-inch-block/part.stl` | The PathCraft contributors | generated by `lattice_box` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/04-offset-wcs/part.stl` | The PathCraft contributors | generated by `lattice_box` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/05-two-tools/part.stl` | The PathCraft contributors | generated by `lattice_box` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/06-profile-plate/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/07-pocket-rect/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/08-pocket-island/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/09-drill-grid/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/10-svg-bracket/part.svg` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/11-inch-dxf/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/12-nested-pockets/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/13-slot-inside/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/14-star-pocket/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/15-plate-two-tools/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/15-plate-two-tools/part.stl` | The PathCraft contributors | generated by `tabbed_plate` (`ENTRIES_2D`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `apps/pathcraft/src/icon.rs` | The PathCraft contributors | original: the app icon, drawn in code: the window icon, and the packages' icons that `cargo xtask package` renders from it at every size (generated, not committed) | MIT OR Apache-2.0 |
| `crates/ui-egui/src/icons.rs` | The PathCraft contributors | original: the UI's icon set, drawn in code with egui shapes (no icon font, no image files) | MIT OR Apache-2.0 |
| `crates/ui-egui/src/theme.rs` | The PathCraft contributors | original: the UI's look (palette, spacing, text sizes, widgets) | MIT OR Apache-2.0 |
| `corpus/16-linuxcnc-plate/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/17-hemisphere-r25/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/18-stepped-bosses/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/19-thin-wall/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/20-freeform/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/21-nest-sheet/part.dxf` | The PathCraft contributors | generated by `ENTRIES_NEST` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/21-nest-sheet/part.svg` | The PathCraft contributors | generated by `ENTRIES_NEST` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/21-nest-sheet/part.stl` | The PathCraft contributors | generated by `ENTRIES_NEST` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/29-engrave-plate/part.dxf` | The PathCraft contributors | generated by `ENTRIES_ENGRAVE` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/29-engrave-plate/part.stl` | The PathCraft contributors | generated by `ENTRIES_ENGRAVE` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/33-engrave-barrel/part.dxf` | The PathCraft contributors | generated by `ENTRIES_PROJECTED` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/33-engrave-barrel/barrel.stl` | The PathCraft contributors | generated by `ENTRIES_PROJECTED` (`barrel`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/33-engrave-barrel/part.stl` | The PathCraft contributors | generated by `ENTRIES_PROJECTED` (`engraved_barrel`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/34-pcb-isolation/part.dxf` | The PathCraft contributors | generated by `ENTRIES_PCB` (`pcb_curves`: pads, traces and a board outline drawn in code) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/34-pcb-isolation/part.stl` | The PathCraft contributors | generated by `ENTRIES_PCB` (`isolated_board`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/22-vcarve-letters/part.dxf` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`carved_letters`: block letters and a star drawn in code, no font) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/22-vcarve-letters/part.stl` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`carved_plate`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/23-adaptive-open/part.dxf` | The PathCraft contributors | generated by `ENTRIES_M4` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/24-adaptive-slot/part.dxf` | The PathCraft contributors | generated by `ENTRIES_M4` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/25-adaptive-sharp/part.dxf` | The PathCraft contributors | generated by `ENTRIES_M4` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/26-adaptive-island/part.dxf` | The PathCraft contributors | generated by `ENTRIES_M4` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/27-rest-notch/part.dxf` | The PathCraft contributors | generated by `ENTRIES_M4` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/28-chamfered-block/part.dxf` | The PathCraft contributors | generated by `ENTRIES_CONE` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/28-chamfered-block/part.stl` | The PathCraft contributors | generated by `ENTRIES_CONE` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/42-chamfer-picked-slopes/part.stl` | The PathCraft contributors | generated by `ENTRIES_CONE` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/46-chamfer-below-stock-top/part.stl` | The PathCraft contributors | generated by `ENTRIES_CONE` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/30-vcarve-flat-letters/part.dxf` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`flat_letters`: block letters drawn in code, no font) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/30-vcarve-flat-letters/part.stl` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`carved_plate`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/31-vcarve-sharp-drawing/part.dxf` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`sharp_drawing`: a star and an arrow drawn in code) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/31-vcarve-sharp-drawing/part.stl` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`carved_plate`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/32-vcarve-flat-drawing/part.dxf` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`sharp_drawing`: a star and an arrow drawn in code) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/32-vcarve-flat-drawing/part.stl` | The PathCraft contributors | generated by `ENTRIES_CARVED` (`carved_plate`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/35-laser-tag/part.dxf` | The PathCraft contributors | generated by `ENTRIES_LASER` (`laser_tag_curves`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/36-engrave-text/part.stl` | The PathCraft contributors | original, generated by code: `ENTRIES_TEXT` (`engraved_text`: a plate with V-grooves along the strokes of the corpus font, placed by the generator's own arithmetic) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`); a mesh, not a font. The corpus font itself (`crates/engine/src/test_font.rs`) is generated at run time under `target/` and never committed (rule 8) | MIT OR Apache-2.0 |
| `corpus/37-laser-dome/dome.stl` | The PathCraft contributors | generated by `ENTRIES_LASER_PROJECTED` (`dome`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/37-laser-dome/part.dxf` | The PathCraft contributors | generated by `ENTRIES_LASER_PROJECTED` (`dome_curves`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/38-thread-block/part.dxf` | The PathCraft contributors | original, generated by code: `ENTRIES_THREAD` (the block's outline and the two circles at the threads' minor diameters) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/38-thread-block/part.stl` | The PathCraft contributors | original, generated by code: `ENTRIES_THREAD` (`bored_tiles`: the block with a bore drilled through and a blind bore) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/39-thread-stud/part.dxf` | The PathCraft contributors | original, generated by code: `ENTRIES_THREAD` (the base's outline and the stud's circle) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/39-thread-stud/part.stl` | The PathCraft contributors | original, generated by code: `ENTRIES_THREAD` (`stud_on_base`: the stud on its base) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/40-profile-walls/part.stl` | The PathCraft contributors | generated by `ENTRIES_FACES` (`profile_walls_plate`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/41-pocket-on-faces/part.stl` | The PathCraft contributors | generated by `ENTRIES_FACES` (`columns`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/43-thread-faces/part.dxf` | The PathCraft contributors | generated by `ENTRIES_THREAD` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/43-thread-faces/part.stl` | The PathCraft contributors | generated by `ENTRIES_THREAD` (`threaded_block`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/44-star-plate/part.step` | The PathCraft contributors | generated by `ENTRIES_FACES` (`STAR_PLATE`, written by `pathcraft_import::step::star_plate_file`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`); original, after the measured shape of the owner's tealight star | MIT OR Apache-2.0 |
| `corpus/45-chamfer-edges/part.dxf` | The PathCraft contributors | generated by `ENTRIES_EDGES` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/45-chamfer-edges/part.step` | The PathCraft contributors | generated by `ENTRIES_EDGES` (`edge_block`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/47-inlay-pocket/part.dxf` | The PathCraft contributors | generated by `ENTRIES_INLAY` (`inlay_design`: a block letter A and a four-pointed star drawn in code, no font) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`); also the part of `corpus/48-inlay-plug`, placed mirrored | MIT OR Apache-2.0 |
| `corpus/49-hex-bar/part.stl` | The PathCraft contributors | generated by `hex_bar` in `crates/engine/src/corpus_rotary.rs`, listed in `ENTRIES_ROTARY` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/51-stepped-bar/part.stl` | The PathCraft contributors | generated by `stepped_bar` in `crates/engine/src/corpus_rotary.rs`, listed in `ENTRIES_ROTARY` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/52-mounted-plate/part.dxf` | The PathCraft contributors | generated by `ENTRIES_ROTARY` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/53-profile-silhouette-tabs/part.stl` | The PathCraft contributors | generated by `ENTRIES_FACES` (`columns`, the 60 x 40 x 10 plate) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/54-profile-triangle-tabs/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/55-ruler/part.dxf` | The PathCraft contributors | generated by `ENTRIES_RULER` (`ruler_ticks`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/55-ruler/part.stl` | The PathCraft contributors | generated by `ENTRIES_RULER` (`ruler`) in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `crates/job/src/demo_tools.rs` | The PathCraft contributors | original: the demo tool library of a fresh installation (D58), every tool and preset marked demo data. The presets are worked out (module note, formulas there) from *TC 9-524 Fundamentals of Machine Tools*, Department of the Army, 1996 (Tables 8-1, 8-3, 4-4; "approved for public release; distribution is unlimited"), and *NAVEDTRA 12204-A Machinery Repairman*, Department of the Navy, 1993 (chapter 3, plastics; Table 7-4; distribution statement A), both works of the US government and in the public domain (17 U.S.C. § 105); no tool or CAM vendor's data. A test (`demo_presets_follow_their_sources`) works every preset out again from the sources' values | MIT OR Apache-2.0 |
| `fuzz/seeds/` | The PathCraft contributors | the seed corpus of the fuzz targets: copies of `corpus/*/part.*`, `corpus/*/job.json`, `tests/golden/*/expected*.nc` and `machines/*.json` (rows above), and files generated by the tests named `the_fuzz_seeds_are_current` in `crates/mesh/src/stl.rs`, `crates/import/tests/` and `crates/job/tests/tool_library.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `crates/import/src/step/part21/iso8859.rs` | Unicode, Inc. (the mapping data); the PathCraft contributors (the code) | the upper halves of ISO 8859-2 to 8859-9 as Unicode code points, the entries 0xA0 to 0xFF of the Unicode Consortium's mapping tables `8859-2.TXT` to `8859-9.TXT` (https://www.unicode.org/Public/MAPPINGS/ISO8859/, table version 2.0), unchanged; the Unicode copyright and permission notice is in the file's module documentation | Unicode-3.0 (the data); MIT OR Apache-2.0 (the code) |
