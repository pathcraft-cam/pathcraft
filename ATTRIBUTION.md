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
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | `LICENSE`, `LICENSE-MIT.md`, `LICENSE-ZLIB.md`, `LICENSE-APACHE.md` | yes | via png, flate2 (DEFLATE) | audited: no std transcendental calls in code |
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | `LICENSE-0BSD`, `LICENSE-MIT`, `LICENSE-APACHE` | yes | via miniz_oxide (checksum) | audited: no float code |
| `roxmltree` | 0.21.1 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | import (SVG: XML parsing; default features off, `std` and `positions` on) | audited: no float code, no hash maps, `#![forbid(unsafe_code)]`; DTDs refused (`allow_dtd: false`), node count capped. Its parser recurses per element level (about 300 levels overflow a 2 MiB debug stack), so `import::svg` rejects deeper nesting with a linear pre-scan before parsing. Held at 0.21.1: 0.21.2 was less than two weeks old |
| `simd-adler32` | 0.3.10 | MIT | `LICENSE.md` | yes | via fdeflate, miniz_oxide (checksum) | audited: no float code |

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
| `corpus/16-linuxcnc-plate/part.dxf` | The PathCraft contributors | generated by `ENTRIES_2D` in `crates/engine/src/corpus_tests.rs` (`PATHCRAFT_BLESS=1`) | MIT OR Apache-2.0 |
