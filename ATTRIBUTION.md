# Attribution

Every third-party dependency and every asset in PathCraft, with its licence (AGENTS.md rules 5
and 8). `cargo deny check licenses` and `cargo xtask assets` enforce parts of this file; the
licences below were verified from the licence files in each crate, not from its `license` field
alone.

## Dependencies

"MIT terms" says whether the crate can be used under MIT (or a licence that binds no one beyond
MIT); a crate that is Apache-2.0 only binds everyone who receives PathCraft under MIT and is
marked **Apache-2.0 only**. "Output" records the transcendental audit (architecture §10) for
crates that influence output; dev-only crates are not audited.

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | job (file read/write), oracle (tolerances file, report JSON), xtask | audited: no std transcendental calls in code (one in a doc comment) |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | tool, job, oracle | data model only |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde, serde_json | audited: no std transcendental calls in code |
| `serde_derive` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde (build time, proc-macro) | build time only |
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
| `memchr` | 2.8.3 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes (MIT) | via serde_json, roxmltree | audited: no std transcendental calls in code |
| `zmij` | 1.0.23 | MIT | `LICENSE-MIT` | yes | via serde_json (float formatting) | audited: no std transcendental calls in code |
| `png` | 0.18.1 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | engine (`sim.render_png`, PNG encoding; default features off) | PNG bytes, not G-code; audited: no std transcendental calls in code (f32 only in gAMA/cHRM value scaling, unused by the encoder here); fixed filter and compression, no ancillary chunks |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png | audited: no float code |
| `crc32fast` | 1.5.2 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png, flate2 (PNG chunk checksums) | audited: no float code; `build.rs` only runs `rustc --version` to enable stable SIMD intrinsics, no C. Held at 1.5.2: 1.5.3 was less than two weeks old |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via crc32fast | macro only |
| `fdeflate` | 0.3.7 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png (DEFLATE) | audited: no float code |
| `flate2` | 1.1.9 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via png (DEFLATE, pure-Rust `miniz_oxide` backend; no zlib, no C) | audited: no std transcendental calls in code. Held at 1.1.9: 1.1.10 moves to miniz_oxide 0.9 and would duplicate it |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | `LICENSE`, `LICENSE-MIT.md`, `LICENSE-ZLIB.md`, `LICENSE-APACHE.md` | yes | import (3MF: inflating the ZIP container's Deflate entries; default features off, `with-alloc` on), via png, flate2 (DEFLATE) | audited: no float code at all (re-read for M3.4), `#![forbid(unsafe_code)]`; the 3MF reader bounds its output with `decompress_to_vec_with_limit` |
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | `LICENSE-0BSD`, `LICENSE-MIT`, `LICENSE-APACHE` | yes | via miniz_oxide (checksum) | audited: no float code |
| `roxmltree` | 0.21.2 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | import (SVG and 3MF: XML parsing; default features off, `std` and `positions` on) | audited: no float code, no hash maps, `#![forbid(unsafe_code)]`; DTDs refused (`allow_dtd: false`), node count capped. Its parser recurses per element level (about 300 levels overflow a 2 MiB debug stack), so `import::svg` and `import::threemf` reject deeper nesting with a linear pre-scan before parsing. Held at 0.21.1: 0.21.2 was less than two weeks old |
| `simd-adler32` | 0.3.10 | MIT | `LICENSE.md` | yes | via fdeflate, miniz_oxide (checksum) | audited: no float code |
| `rayon` | 1.12.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | strategy (default `parallel` feature, native targets only; `strategy::par`), engine through it; also truck-assembly, truck-topology (STEP), whose parallel code the import does not call | audited: no float code outside its tests; only its order-preserving `par_iter().map().collect()` is used (architecture §10), no parallel reductions |
| `rayon-core` | 1.13.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon | the thread pool (native only); no float code outside its tests; `build.rs` only prints a rerun line (its `links` key keeps one copy), no C |
| `crossbeam-deque` | 0.8.8 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon-core | rayon's work queues; no float code |
| `crossbeam-epoch` | 0.9.21 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via crossbeam-deque | rayon's work queues; no float code |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon-core, crossbeam-deque, crossbeam-epoch | synchronisation primitives; no float code |
| `either` | 1.19.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | via rayon | a sum type; no float code |

### STEP import (the native-only `step` feature of `pathcraft-import`)

STEP files are read through truck (M3.5, architecture §3): `truck-stepio` from
`https://github.com/ricosjp/truck` at revision `88ed005249e5e3a6b07f62425399435905cd3ab6`
(2026-09-28), pinned in `crates/import/Cargo.toml` because truck's last release is from 2024.
truck parses the file and builds the solid's B-rep, which PathCraft checks against its own
reading; PathCraft evaluates the curves and surfaces and tessellates the faces itself (M3.13,
D52), so no float result of truck reaches the mesh. The feature is off by default and only the native
front ends (`apps/pathcraft`, `apps/pathcraft-cli`) turn it on through `pathcraft-engine/step`;
`cargo xtask wasm-check` builds without it and `cargo xtask layers` checks that it stays so.
Each row was read from the crate source in `~/.cargo/registry/src` or the git checkout; where a
crate ships no licence file, the files at the commit it was published from were read.

Notes:

* **truck is Apache-2.0 only** (the repository's root `LICENSE`, read at the pinned revision;
  the crate directories carry none), and so are `ruststep` (its STEP parser), `cgmath`,
  `matext4cgmath` and `approx`. Apache-2.0 binds everyone who receives PathCraft under MIT as well
  (AGENTS.md rule 5): a binary built with the `step` feature carries Apache-2.0's notice and
  attribution conditions for them. `truck-assembly` states no licence in its manifest;
  `deny.toml` clarifies it as Apache-2.0 from that root `LICENSE`.
* **Transcendental audit (architecture §10): truck calls `std` transcendental functions while
  it converts the file** (rows below); it was not fixed or forked, and the owner accepted it
  for v1 (D51), to be evaluated again later. Since M3.13 none of those results reaches the
  mesh: PathCraft compares truck's topology and vertex coordinates (copied from the file) with
  its own reading and computes every point of the mesh itself, through `geom::m`.
* **Unmaintained**: `cgmath` (RUSTSEC-2026-0196) and `proc-macro-error` (RUSTSEC-2024-0370,
  build time only) are ignored in `deny.toml` with reasons, accepted for v1 by the owner (D51).
* **No randomness, clock or network reaches the import**: `rand` (with `chacha20`, `getrandom`)
  is linked only through truck-geotrait's public random-test helpers, `chrono` only through
  truck-stepio's STEP export header; neither is called when reading.
* **Threads**: `rayon` (with `rayon-core`, `crossbeam-deque`, `crossbeam-epoch`; rows in the
  Dependencies table, where PathCraft's strategies use it) is also linked through
  `truck-assembly` and `truck-topology`; the import calls none of their parallel code (the
  conversion iterates sequentially, and PathCraft's tessellation is single-threaded).
* **Also reached through the feature**, with rows in the tables above (their licences unchanged;
  through STEP they reach the import, not only the UI): `allocator-api2`, `autocfg`, `bytemuck`,
  `bytemuck_derive`, `cfg-if`, `crossbeam-utils`, `either`, `equivalent`, `foldhash`,
  `getrandom` 0.4.3, `hashbrown` 0.17.1, `indexmap`, `itertools` 0.15.0, `libc`,
  `libm`, `lock_api`, `memchr`, `num-traits`, `once_cell`, `parking_lot`, `parking_lot_core`,
  `proc-macro2`, `quote`, `rustc-hash`, `rustc_version`, `scopeguard`, `semver`, `serde`,
  `serde_core`, `serde_derive`, `smallvec`, `syn` 2 and 3, `thiserror` and `thiserror-impl` 1 and 2,
  `unicode-ident`, `unicode-segmentation`, `version_check`. Of them, `num-traits` (float traits for
  cgmath; its `Float` methods forward to `std`) is used in truck's conversion, whose float
  results do not reach the mesh; the others hold no float code on this path.

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes | regex, regex-automata | through regex; no float code |
| `approx` | 0.4.0 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | cgmath | float comparison macros; no transcendentals |
| `array-macro` | 2.1.8 | MIT OR Apache-2.0 | none in the crate, and its repository (`codeberg.org/xfix/array-macro`) is gone; only the `license` field states MIT OR Apache-2.0 | yes | truck-polymesh | macro only |
| `branches` | 0.5.1 | MIT | `LICENSE` | yes | rclite | branch hints for rclite; no float code |
| `cgmath` | 0.18.0 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | matext4cgmath, truck-base | vector and matrix types of truck's B-rep; its angle functions call std transcendentals (used through truck-geometry); does not reach the mesh (M3.13). Unmaintained (RUSTSEC-2026-0196, `deny.toml` ignore, D51) |
| `chacha20` | 0.10.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | rand | rand's generator; never called by the import |
| `chrono` | 0.4.45 | MIT OR Apache-2.0 | `LICENSE.txt` | yes | truck-stepio | linked through truck-stepio (STEP export headers); never called by the import, no clock in output |
| `convert_case` | 0.10.0 | MIT | `LICENSE` | yes | derive_more-impl | build time only |
| `convert_case` | 0.4.0 | MIT | none in the crate or at its published commit (`rutrum/convert-case@300d9eef9e`); the repository's current `LICENSE` is MIT | yes | derive_more | build time only |
| `cpufeatures` | 0.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | chacha20 | through chacha20; no float code |
| `derive-new` | 0.5.9 | MIT | `LICENSE` | yes | ruststep | build time only (proc-macro) |
| `derive_more-impl` | 2.1.1 | MIT | `LICENSE` | yes | derive_more | build time only (proc-macro) |
| `derive_more` | 0.99.20 | MIT | `LICENSE` | yes | ruststep | build time only (proc-macro) |
| `derive_more` | 2.1.1 | MIT | `LICENSE` | yes | truck-modeling, truck-stepio | derives only |
| `iana-time-zone-haiku` | 0.1.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | iana-time-zone | through chrono (Haiku only); not built for the Tier 1/2 targets |
| `iana-time-zone` | 0.1.65 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | chrono | through chrono; never called by the import |
| `Inflector` | 0.11.4 | BSD-2-Clause | none in the crate; `LICENSE.md` (BSD-2-Clause) at `whatisinternet/inflector@a4a95eac75` (its published commit) | yes (BSD-2-Clause: notice, like MIT) | ruststep, ruststep-derive | name case conversion for ruststep; no float code |
| `itertools` | 0.10.5 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | ruststep | through ruststep; no float code |
| `katexit` | 0.1.5 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `termoshtt/katexit@763213e707` (its published commit) | yes | matext4cgmath | build time only (proc-macro, documentation) |
| `lazy_static` | 1.5.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | Inflector | through Inflector; no float code |
| `matext4cgmath` | 0.1.0 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | truck-base | matrix extensions for cgmath; no transcendental calls on the import path; does not reach the mesh (M3.13) |
| `minimal-lexical` | 0.2.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE.md` | yes | nom | correctly rounded float parsing (Clinger/Eisel-Lemire); no transcendentals |
| `nom` | 7.1.3 | MIT | `LICENSE` | yes | ruststep | parser combinators; correctly rounded float parsing via minimal-lexical |
| `num-complex` | 0.4.6 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | matext4cgmath | through matext4cgmath (complex eigenvalues), not called on the import path |
| `proc-macro-crate` | 1.3.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | ruststep-derive | build time only |
| `proc-macro-error-attr` | 1.0.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | proc-macro-error | build time only (proc-macro) |
| `proc-macro-error` | 1.0.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | ruststep-derive, truck-derivers | build time only. Unmaintained (RUSTSEC-2024-0370, `deny.toml` ignore, D51) |
| `rand` | 0.10.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | truck-geotrait | through truck-geotrait's public random-test helpers; never called by the import, so no randomness reaches the mesh |
| `rand_core` | 0.10.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | chacha20, getrandom, rand | through rand; never called by the import |
| `rclite` | 0.4.2 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | truck-topology | reference counting for truck-topology; no float code |
| `regex-automata` | 0.4.18 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | regex | through regex; no float code |
| `regex-syntax` | 0.8.11 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | regex, regex-automata | through regex; no float code |
| `regex` | 1.13.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | Inflector | through Inflector; no float code |
| `ruststep-derive` | 0.4.0 | Apache-2.0 | none in the crate; `LICENSE` (Apache-2.0) at `ricosjp/ruststep@07c3e374a8` (its published commit) | **Apache-2.0 only** | ruststep | build time only (proc-macro) |
| `ruststep` | 0.4.0 | Apache-2.0 | none in the crate; `LICENSE` (Apache-2.0) at `ricosjp/ruststep@697aacdcbb` (its published commit) | **Apache-2.0 only** | truck-stepio | the ISO 10303-21 parser (nom); reals read by nom's correctly rounded float parser; no transcendentals |
| `syn` | 1.0.109 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | derive-new, proc-macro-error | build time only |
| `toml_datetime` | 0.6.11 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | toml_edit | build time only |
| `toml_edit` | 0.19.15 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | proc-macro-crate | build time only (through proc-macro-crate) |
| `truck-assembly` | 0.1.0 | Apache-2.0 (clarified) | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-stepio | assembly graph types; no float code. States no licence in its manifest (`deny.toml` clarifies it from the repository `LICENSE`) |
| `truck-base` | 0.5.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-assembly, truck-geometry, truck-geotrait, truck-modeling, truck-polymesh, truck-topology | the conversion's tolerances, bounding boxes, the deterministic `HashGen`; std `sin`/`cos` in a hash-to-sphere helper (D51); does not reach the mesh (M3.13) |
| `truck-derivers` | 0.1.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-geotrait, truck-stepio | build time only (proc-macro) |
| `truck-geometry` | 0.5.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-modeling, truck-stepio | the B-rep's curves and surfaces; calls std transcendentals (`sin`, `cos`, `sin_cos`, `asin`, `acos`, `atan2`: circles, ellipses, spheres, tori, cones and their parameter search), not fixed (D51); does not reach the mesh (M3.13) |
| `truck-geotrait` | 0.4.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-geometry, truck-modeling, truck-polymesh, truck-stepio, truck-topology | curve and surface traits, Newton parameter search (no transcendentals); `rand` only in public test helpers; does not reach the mesh (M3.13) |
| `truck-modeling` | 0.6.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-stepio | shapes for STEP conversion; std `atan2`, `acos`, `sin`, `cos` in its sweep builders (D51); does not reach the mesh (M3.13) |
| `truck-polymesh` | 0.6.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-stepio | mesh and polyline types; std `sin`/`cos` in its point-in-polygon ray (D51); not called on the import path |
| `truck-stepio` | 0.3.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | pathcraft-import | the STEP parser (through `ruststep`) and the STEP-to-B-rep conversion; std `tan` for cone semi-angles, not fixed (D51), in the conversion, whose curves and surfaces PathCraft does not use (M3.13); its `HashMap`s are only looked up on the import path |
| `truck-topology` | 0.6.0 | Apache-2.0 | truck (`ricosjp/truck` at `88ed005249e5`): root `LICENSE` (Apache-2.0); the crate directory has none | **Apache-2.0 only** | truck-modeling, truck-stepio | B-rep topology, which PathCraft checks against its own reading; no float code beyond copies |
| `unicode-xid` | 0.2.6 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | derive_more-impl | build time only |
| `winnow` | 0.5.40 | MIT | `LICENSE-MIT` | yes | toml_edit | build time only |

### Desktop UI (L6 and L7 only)

The desktop app and its UI crate (M2.1): egui 0.37.0, eframe 0.37.0 on wgpu 30.0.1, winit
0.30.13, egui_kittest 0.37.0 for the headless test harness, skrifa 0.44.0 (egui's font
parser, used directly to check font files), and rfd 0.17.2 for the native file dialogs (M2b.5,
`apps/pathcraft` only). Every crate below is reached only from
`crates/ui-egui` and `apps/pathcraft`; `cargo xtask layers` keeps them out of L0–L5 and the
oracle, so none of them can influence G-code, verification or any command output, and none is
audited for transcendental calls. Each row was generated from the lock file and the licence
files read in the crate source (`~/.cargo/registry/src`); where a crate ships no licence file,
the files at the repository commit it was published from (`.cargo_vcs_info.json`) were read.
"Used by" names the dependency that pulls the crate in and the Tier 1 desktops it is built for.
Crates that appear in `Cargo.lock` but are built for no target with the features in use
(egui_glow, glutin, glow and their helpers; glifo, for vello_cpu's unused `text` feature) are
not listed.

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
  (docs/roadmap.md, "Open"). Fonts from `PATHCRAFT_FONTS_DIR` come before them (rule 8).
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
* **The file dialogs (rfd, M2b.5)** are built with only its `xdg-portal` feature (no
  default features, so neither `wayland` nor `gtk3`): on Linux it adds rfd itself and
  pollster 0.4.0 (beside eframe's 1.0.1; rfd asks for 0.4) and no C build dependency. It asks
  the XDG desktop portal over D-Bus through **libdbus**, which it loads at run time with
  `dlopen` (`libdbus-1.so.3`), like libwayland: a system library of every Linux desktop,
  under AFL-2.1 OR GPL-2.0-or-later, neither linked nor shipped. When no portal answers it runs
  the **zenity** program (GPL) if it is installed, as a separate process; nothing of it is
  linked or shipped either. rfd's GTK3 backend was not chosen: GTK is LGPL and `gtk-sys` links
  it at build time through pkg-config. rfd's `window_identifier` module carries its own MIT
  `LICENSE` (Bilal Elmoussaoui, from ashpd), read with rfd's. On Windows and macOS rfd uses
  the system dialogs through `windows-sys` and the objc2 crates already listed, and dispatch2
  (macOS).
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
| `clipboard-win` | 5.4.3 | BSL-1.0 | none in the crate; `LICENSE` at `DoumanAsh/clipboard-win@ed27008ae5` (its published commit) | no MIT option: BSL-1.0 (allowed; notice condition) | eframe; Windows | UI only (L6/L7); does not reach G-code or any command output |
| `codespan-reporting` | 0.13.1 | Apache-2.0 | `LICENSE` | **Apache-2.0 only** | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `color` | 0.3.3 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `combine` | 4.6.8 | MIT | `LICENSE` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `concurrent-queue` | 2.5.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `core-foundation` | 0.9.4 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `core-foundation-sys` | 0.8.7 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `core-graphics` | 0.23.2 | MIT OR Apache-2.0 | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `core-graphics-types` | 0.1.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7) through it; also linked through rayon (Dependencies table), no float code |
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
| `egui_kittest` | 0.37.0 | MIT OR Apache-2.0 | none in the crate; `LICENSE-MIT`, `LICENSE-APACHE` at `emilk/egui@9d317be94f` (its published commit) | yes | ui-egui (dev, `harness` feature: headless test harness); pathcraft (feature `snapshot`, with its `wgpu` feature: the offscreen snapshot example); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `either` | 1.19.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7) through it; also linked through rayon (Dependencies table), no float code |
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
| `glow` | 0.17.0 | MIT OR Apache-2.0 OR Zlib | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-ZLIB` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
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
| `linux-raw-sys` | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `linux-raw-sys` | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `litrs` | 1.0.1 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `lock_api` | 0.4.14 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `log` | 0.4.34 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; rfd; pathcraft (captures rfd's failures); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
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
| `objc2-core-foundation` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-core-graphics` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-encode` | 4.1.0 | MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@8d214f5477` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-foundation` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | winit; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-foundation` | 0.3.2 | MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; rfd; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-metal` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-quartz-core` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; macOS | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-ui-kit` | 0.2.2 | MIT | none in the crate; `LICENSE.txt` at `madsmtm/objc2@e282618be4` (its published commit) | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `objc2-ui-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | none in the crate; `LICENSE.md` at `madsmtm/objc2@7b1abfd750` (its published commit); it notes that the crates derive from Apple SDK headers (Xcode licence), see the note below the table | yes | eframe; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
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
| `pin-project-lite` | 0.2.17 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | egui; winit; Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | build time only |
| `plain` | 0.2.3 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; other targets only (Android, iOS, web, Redox), not built for the Tier 1/2 desktops | UI only (L6/L7); does not reach G-code or any command output |
| `polling` | 3.11.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | winit; Linux | UI only (L6/L7); does not reach G-code or any command output |
| `pollster` | 0.4.0 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | rfd (waits for the portal's answer); Linux | UI only (L6/L7); does not reach G-code or any command output |
| `pollster` | 1.0.1 | Apache-2.0 OR MIT | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; pathcraft (feature `snapshot`: the offscreen snapshot example); Linux/Windows/macOS | UI only (L6/L7); does not reach G-code or any command output |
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
| `rfd` | 0.17.2 | MIT | `LICENSE`, and `src/backend/xdg_desktop_portal/window_identifier/LICENSE` (MIT) | yes | pathcraft (the native open and save dialogs, feature `xdg-portal` only, M2b.5); Linux/Windows/macOS | UI only (L7); picks paths, does not reach G-code or any command output |
| `renderdoc-sys` | 1.1.0 | MIT OR Apache-2.0 | `LICENSE-APACHE`, `LICENSE-MIT` | yes | eframe; Linux/Windows | UI only (L6/L7); does not reach G-code or any command output |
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

## Assets

Icons, images, part and CAD files, machine and tool data. Fonts are never committed (golden
rule 8). A path ending in `/` covers a directory.

| Path | Author | Source | Licence |
|---|---|---|---|
| `machines/generic-grbl-300x300.json` | The PathCraft contributors | original, generic values (architecture §5 example) | MIT OR Apache-2.0 |
| `machines/generic-linuxcnc-400x300.json` | The PathCraft contributors | original, generic values (a test machine for the LinuxCNC post) | MIT OR Apache-2.0 |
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
| `apps/pathcraft/src/icon.rs` | The PathCraft contributors | original: the window icon, drawn in code | MIT OR Apache-2.0 |
| `crates/ui-egui/src/icons.rs` | The PathCraft contributors | original: the UI's icon set, drawn in code with egui shapes (no icon font, no image files) | MIT OR Apache-2.0 |
| `crates/ui-egui/src/theme.rs` | The PathCraft contributors | original: the UI's look (palette, spacing, text sizes, widgets) | MIT OR Apache-2.0 |
| `corpus/16-linuxcnc-plate/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/17-hemisphere-r25/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/18-stepped-bosses/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/19-thin-wall/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `corpus/20-freeform/part.stl` | The PathCraft contributors | generated by `ENTRIES_3D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
| `crates/job/src/demo_tools.rs` | The PathCraft contributors | original: the demo tool library of a fresh installation (D58), every tool and preset marked demo data. The presets are worked out (module note, formulas there) from *TC 9-524 Fundamentals of Machine Tools*, Department of the Army, 1996 (Tables 8-1, 8-3, 4-4; "approved for public release; distribution is unlimited"), and *NAVEDTRA 12204-A Machinery Repairman*, Department of the Navy, 1993 (chapter 3, plastics; Table 7-4; distribution statement A), both works of the US government and in the public domain (17 U.S.C. § 105); no tool or CAM vendor's data. A test (`demo_presets_follow_their_sources`) works every preset out again from the sources' values | MIT OR Apache-2.0 |
