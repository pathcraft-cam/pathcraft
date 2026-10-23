# Candidate Rust crates (licenses verified from files)

License, maintenance and wasm32 research for candidate dependencies, checked on 2026-10-22.
Versions and maintenance figures are as of that date. Work package M0.1 moves the licenses of the
crates pathcraft actually uses into `ATTRIBUTION.md` and the allowlist into `deny.toml`; this file
is then deleted, and a new dependency is recorded in `ATTRIBUTION.md` only (AGENTS.md rule 5).
Section numbers (§n) refer to this file.

## 1. Method

- **Declared license and version.** Taken from the crates.io API (`/api/v1/crates/<name>`, field `versions[].license` for the max stable version). The `license` field in the `Cargo.toml` inside the published `.crate` tarball (from `static.crates.io`) was read as well. The two agreed for every crate.
- **License files.** The LICENSE*/COPYING* files were read inside the published `.crate` tarball, and the repo-root file at `https://raw.githubusercontent.com/<owner>/<repo>/HEAD/<file>`. A script classified each text (Apache-2.0 / MIT / BSD / BSL / MPL / GPL / LGPL markers). Anything unusual was read by hand.
- **Maintenance.** From the GitHub API: open issues and PRs counted together, last push, stars, archived flag.
- **wasm32 and C/C++ code.** A scratch crate with every core (L0–L5) candidate was checked with `cargo check --target wasm32-unknown-unknown` (rustc/cargo 1.99), followed by `cargo tree -i cc/cmake/bindgen/cxx/pkg-config` on both the core graph and a separate UI/infra graph. Every transitive license was aggregated with `cargo metadata`.
- **Not read.** No source code of copyleft CAM or firmware projects. The step-conformance README mentions a project called "camcraft"; it was not opened.

Legend:
- **OK**: license file read, and it matches the declaration.
- **OK (repo)**: no license file in the crate tarball; repo-root file read and it matches.
- **UNVERIFIED**: no license file could be fetched.

## 2. Summary table

| crate | purpose | version (date) | license verified | license file URL(s) read | wasm32 | risk |
|---|---|---|---|---|---|---|
| cavalier_contours | 2D polyline (with arcs) offset / boolean | 0.9.0 (2026-08-20) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/jbuckmccready/cavalier_contours/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles (checked) | low; single maintainer, 9 open |
| i_overlay | 2D polygon boolean, buffering, outline (offset) | 9.1.0 (2026-10-14) | MIT OR Apache-2.0, OK (repo); deps i_float/i_shape MIT, OK (tarball) | https://raw.githubusercontent.com/iShape-Rust/iOverlay/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles (rayon optional) | low; 1 open, very active; 132 releases (API churn) |
| geo | geometry algorithms | 0.33.1 (2026-04-20) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/georust/geo/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles with `default-features=false` | med: pins `i_overlay >=4.5.1,<4.6` (duplicate i_overlay if you also use 9.x); optional `proj` feature is C |
| geo-types | geometry primitives | 0.7.20 (2026-08-02) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE-MIT/APACHE; repo same as geo | compiles | low |
| geo-clipper / clipper-sys | Clipper1 wrapper | 0.9.0 / 0.8.0 (2025-02-08) | ISC, OK (tarball + repo); bundled clipper.cpp header says BSL-1.0 | https://raw.githubusercontent.com/lelongg/geo-clipper/HEAD/LICENSE.txt , https://raw.githubusercontent.com/lelongg/clipper-sys/HEAD/LICENSE.txt | NO: C++ via cc + bindgen | high: not pure Rust, stale since 2025-02 |
| geo-offset | offset on geo-clipper | 0.4.0 (2025-02-08) | ISC declared; no license file in tarball or repo: **UNVERIFIED** | none found | NO (via clipper-sys) | high, reject |
| clipper2-rust | pure-Rust Clipper2 port (boolean, offset, rect clip, Minkowski) | 1.2.0 (2026-09-18) | BSL-1.0, OK (tarball + repo) | https://raw.githubusercontent.com/larsbrubaker/clipper2-rust/HEAD/LICENSE | compiles (only dep num-traits) | med: crate created 2026-02, AI-assisted port, 1 maintainer (MatterHackers), 28 stars; claims 463 tests matching C++ |
| clipper2 (+ clipper2c-sys) | Clipper2 C++ wrapper | 0.6.0 (2026-05-06) | MIT OR Apache-2.0, OK (repo); clipper2c-sys same, ships clipper2c/LICENSE | https://raw.githubusercontent.com/tirithen/clipper2/HEAD/LICENSE-MIT.md , .../LICENSE-APACHE.md ; https://raw.githubusercontent.com/tirithen/clipper2c-sys/HEAD/LICENSE-MIT.md | NO: C++ (cc) | high for core: not pure Rust |
| clipper2-sys | another C++ binding | 1.0.0 (2026-03-29) | MIT, OK (tarball) | tarball LICENSE | NO: cxx | reject (51 recent downloads) |
| kurbo | Bezier, arcs, offset, flattening | 0.13.1 (2026-05-13) | Apache-2.0 OR MIT, OK (tarball + repo) | https://raw.githubusercontent.com/linebender/kurbo/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low (Linebender org) |
| lyon_path / lyon_geom / lyon_tessellation | path model, curve math, tessellation | 1.0.19 / 1.0.20 / 1.0.23 (2026-03 to 2026-10) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/nical/lyon/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low; effectively single maintainer (nical) |
| robust | exact geometric predicates | 1.2.0 (2025-05-10) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE-MIT/APACHE | compiles | low; stable, finished |
| spade | Delaunay / CDT | 2.15.1 (2026-03-24) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/Stoeoef/spade/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low; single maintainer |
| earcutr | ear-clipping triangulation | 0.5.0 (2025-05-29) | ISC, OK (tarball) | tarball LICENSE (Mapbox ISC) | pure Rust | low; superseded by `earcut` |
| earcut (georust) | ear-clipping triangulation | 0.4.11 (2026-07-26) | MIT OR Apache-2.0, OK (tarball; also ships LICENSE-ISC for the Mapbox origin) | tarball LICENSE-MIT/APACHE/ISC | compiles | low; older 0.4.5 declared "ISC" |
| rstar | R*-tree | 0.13.0 (2026-05-24) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/georust/rstar/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low |
| glam | f32/f64 vector math | 0.34.1 (2026-10-06) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/bitshifter/glam-rs/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low; single main maintainer, frequent 0.x breaks |
| nalgebra | linear algebra | 0.35.0 (2026-05-24) | Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/dimforge/nalgebra/HEAD/LICENSE | compiles | low/med: heavy, 435 open, slow compiles |
| approx | float comparison | 0.5.1 (2022-01-23) | Apache-2.0, OK (tarball) | tarball LICENSE | compiles | low; finished/stale |
| ordered-float | total-order floats | 5.5.0 (2026-08-21) | MIT, OK (tarball) | tarball LICENSE-MIT | compiles | low |
| parry3d / parry3d-f64 | collision, distance, BVH, mesh queries | 0.31.1 (2026-09-18) | Apache-2.0, OK (repo) | https://raw.githubusercontent.com/dimforge/parry/HEAD/LICENSE | compiles (f64 checked) | med: big dep tree, frequent breaking releases, 58 open |
| stl_io | STL read/write | 0.11.0 (2026-03-15) | MIT, OK (tarball + repo) | https://raw.githubusercontent.com/hmeyer/stl_io/HEAD/LICENSE | compiles (zero deps) | low; single maintainer |
| tobj | OBJ loader | 4.0.5 (2026-08-02) | MIT, OK (tarball) | tarball LICENSE.md | pure Rust | low (likely not needed) |
| bvh | BVH | 0.13.0 (2026-10-12) | MIT, OK (tarball + repo) | https://raw.githubusercontent.com/svenstaro/bvh/HEAD/LICENSE | compiles with `default-features=false, features=["std"]` | low |
| obvhs | fast BVH (CWBVH) | 0.4.0 (2026-10-05) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/DGriffin91/obvhs/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | med: f32/glam only, single maintainer |
| meshopt | meshoptimizer bindings | 0.7.0 (2026-10-17) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/gwihlidal/meshopt-rs/HEAD/LICENSE-MIT , .../LICENSE-APACHE | NO for pure Rust: C++ via cc + bindgen | reject for core |
| truck-stepio / -meshalgo / -modeling (+ geometry, topology, polymesh) | STEP to B-rep to mesh | 0.3.0 / 0.4.0 / 0.6.0 (all 2024-09-20) | Apache-2.0, OK (repo) | https://raw.githubusercontent.com/ricosjp/truck/HEAD/LICENSE | compiles (topology needs rayon; vtk is non-wasm only) | **high**: no release in 2 years while master moves (#135); real-file failures (below); meshalgo default `vtk` feature pulls C liblzma on native |
| ruststep | STEP Part 21 parser and EXPRESS codegen | 0.4.0 (2024-09-20) | Apache-2.0, OK (repo) | https://raw.githubusercontent.com/ricosjp/ruststep/HEAD/LICENSE | compiles | med: repo last push 2025-03 |
| step-io | new STEP Part 21 reader | 0.3.0 (2026-10-21) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/elgar328/step-io/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | high maturity risk: created 2026-04, 4 stars |
| iso-10303 | EXPRESS codegen and STEP parser | 0.5.0 (2021-05-28) | MIT declared; no license file in tarball; no LICENSE found at repo root: **UNVERIFIED** | none | n/a | reject: abandoned, unverified |
| foxtrot (crates.io name) | **not** the Formlabs STEP viewer: the crate is a Bevy game template | 0.1.0 (2025-05-28) | MIT OR Apache-2.0 OR CC0-1.0 (no file in tarball) | n/a | n/a | wrong crate |
| Formlabs/foxtrot (repo, unpublished) | STEP to mesh viewer | git only | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/Formlabs/foxtrot/HEAD/LICENSE-MIT , .../LICENSE-APACHE | (has a web demo) | high: last push 2022-09, 18 open, unmaintained |
| opencascade / opencascade-sys | OCCT bindings | 0.3.0 (2026-08-24) | **LGPL-2.1**, OK (repo file is LGPL-2.1) | https://raw.githubusercontent.com/bschwind/opencascade-rs/HEAD/LICENSE | NO: C++ (cmake, cxx, occt-sys) | **REJECT**: the Rust binding itself is LGPL-2.1, not only OCCT |
| ogeom (found while checking STEP readers) | pure-Rust B-rep kernel and STEP reader | 0.11.5 (2026-10-19) | crates.io and tarball say MIT OR Apache-2.0 (tarball has LICENSE-MIT/APACHE), but **repo HEAD is LGPL-2.1-only** (COPYING; README: "derivative work of Open CASCADE") | https://raw.githubusercontent.com/gilbertorconde/ogeom-rs/HEAD/COPYING ; README | n/a | **REJECT**: license conflict |
| brepkit (found) | B-rep kernel | n/a | AGPL-3.0 (GitHub API) | not fetched | n/a | **REJECT** |
| dxf | DXF read/write | 0.6.2 (2026-10-03) | MIT, OK (tarball + repo) | https://raw.githubusercontent.com/ixmilia/dxf-rs/HEAD/LICENSE.txt | compiles **only if the app enables `uuid` feature `js`** on wasm | low/med; pulls chrono, image(bmp), uuid |
| usvg | SVG parse and simplify | 0.48.1 (2026-08-02) | Apache-2.0 OR MIT, OK (tarball + repo) | https://raw.githubusercontent.com/linebender/resvg/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles with `default-features=false` | low; use no-default to avoid system fonts and memmap |
| svgtypes | SVG path/attribute parsing | 0.16.1 (2026-01-09) | Apache-2.0 OR MIT, OK (tarball) | tarball LICENSE-MIT/APACHE | compiles | low |
| ttf-parser | font outlines | 0.25.1 (2024-11-29) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE-MIT/APACHE | compiles | low; Harfbuzz org moving to skrifa |
| rustybuzz | text shaping | 0.20.1 (2024-11-12) | MIT, OK (tarball) | tarball LICENSE | pure Rust | **repo ARCHIVED**; use `harfrust` 0.15.0 (MIT, 2026-10-22; compiles on wasm) |
| hershey (codeberg kicad-rs) | Hershey .jhf parser (no font data) | 0.1.2 (2025-03-26) | Apache-2.0 OR LGPL-3.0, OK (tarball has both texts; choose Apache) | tarball LICENSE-Apache-2.0, LICENSE-LGPL-3.0 | pure Rust | low; tiny, easy to replace |
| Hershey font data | single-line engraving fonts | kamalmostafa/hershey-fonts | .jhf data: custom permissive notice (any use, keep attribution, do not ship NTIS format). Repo tools are **GPL-2** | https://raw.githubusercontent.com/kamalmostafa/hershey-fonts/HEAD/COPYING | data only | take only the .jhf files and notice, never the repo's code |
| egui / eframe / egui-wgpu | GUI | 0.37.0 (2026-10-15) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/emilk/egui/HEAD/LICENSE-MIT , .../LICENSE-APACHE | web supported (not compile-checked) | low; note `epaint_default_fonts` is OFL-1.1 + Ubuntu-font-1.0 |
| egui_plot | plots | 0.38.0 (2026-10-19) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/emilk/egui_plot/HEAD/LICENSE-MIT , .../LICENSE-APACHE | yes | low |
| wgpu | GPU | 30.0.1 (2026-08-22) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE.MIT/.APACHE | yes (WebGPU/WebGL) | low; 1305 open (large project) |
| rfd | file dialogs | 0.17.2 (2026-01-12) | MIT, OK (tarball) | tarball LICENSE | yes (web picker) | low; Linux default xdg-portal + wayland (wayland-backend builds a C shim via cc; app shell only) |
| three-d | 3D renderer | 0.19.0 (2026-04-17) | MIT, OK (tarball) | tarball LICENSE | yes | not needed if egui+wgpu |
| clap | CLI | 4.6.7 (2026-09-14) | MIT OR Apache-2.0, OK | tarball | n/a | low |
| serde / serde_json | serialization | 1.0.229 / 1.0.154 | MIT OR Apache-2.0, OK | tarball | compiles | low |
| schemars | JSON Schema | 1.2.3 (2026-10-12) | MIT, OK (tarball) | tarball LICENSE | compiles | low; 122 open |
| thiserror / anyhow | errors | 2.0.21 / 1.0.104 | MIT OR Apache-2.0, OK | tarball | compiles | low |
| tracing | logging | 0.1.44 (2025-12-18) | MIT, OK (tarball) | tarball LICENSE | compiles | low |
| rayon | parallelism | 1.12.0 (2026-04-14) | MIT OR Apache-2.0, OK | tarball | compiles; sequential on wasm unless wasm-bindgen-rayon (Apache-2.0) | low |
| indexmap | ordered map | 2.14.2 (2026-09-05) | Apache-2.0 OR MIT, OK | tarball | compiles | low |
| rmcp | official MCP Rust SDK | 3.7.0 (2026-10-22) | Cargo: Apache-2.0. LICENSE file says MIT-to-Apache **transition**: unrelicensed contributions stay MIT. Both permissive | https://raw.githubusercontent.com/modelcontextprotocol/rust-sdk/HEAD/LICENSE | not needed (host only) | low/med: fast-moving (69 versions); auth features pull jsonwebtoken+aws_lc_rs (C), so avoid them |
| rust-mcp-sdk | alternative MCP SDK | 2.0.0 (2026-08-27) | MIT (crates.io only): **UNVERIFIED file** | not fetched | n/a | fallback only |
| tokio | async runtime | 1.54.1 (2026-10-21) | MIT, OK (tarball) | tarball LICENSE | host only | low |
| png | PNG | 0.18.1 (2026-02-14) | MIT OR Apache-2.0, OK | tarball | compiles | low |
| image | images | 0.25.10 (2026-03-10) | MIT OR Apache-2.0, OK | tarball | yes with `default-features=false` | med with defaults (optional dav1d is C; use features=["png"]) |
| tiny-skia | 2D raster (previews, height maps) | 0.12.0 (2026-02-02) | BSD-3-Clause, OK (tarball + repo) | https://raw.githubusercontent.com/linebender/tiny-skia/HEAD/LICENSE | compiles | low |
| insta / proptest / criterion | tests and benches | 1.49.0 / 1.12.0 / 0.8.2 | Apache-2.0 / MIT OR Apache-2.0 / Apache-2.0 OR MIT, OK (tarball) | tarball | dev only | low |
| cargo-deny / cargo-about | license and advisory tooling | 0.20.2 / 0.9.2 | MIT OR Apache-2.0, OK (tarball) | tarball | tool | low |
| serialport | serial sender | 4.10.1 (2026-09-08) | **MPL-2.0**, OK (tarball + repo) | https://raw.githubusercontent.com/serialport/serialport-rs/HEAD/LICENSE.txt | no | med: MPL file-level copyleft (fine unmodified, keep in a separate optional crate); default `libudev` links system libudev (LGPL, dynamic) via pkg-config, so disable it; pulls `unescaper` (MIT OR GPL-3.0, choose MIT) |

## 3. Transitive license audit (`cargo metadata` over scratch graphs)

- **Core graph (281 crates on wasm32; all core candidates above).** All permissive: MIT and/or Apache-2.0, plus Zlib, BSD-2/3, BSL-1.0, ISC, Unicode-3.0, Unlicense OR MIT, and `r-efi` (MIT OR Apache-2.0 OR LGPL-2.1+, so choose MIT).
  - **Native C code:** only `lzma-sys` (via `truck-meshalgo` default `vtk` → vtkio → xz2). Use `default-features = false, features = ["tessellation", "analyzers", "filters"]`.
  - `rdst` (via obvhs) lists jemalloc and criterion only under custom cfgs (`tuning`/`bench`). They are inactive.
- **UI/infra graph (egui, eframe, wgpu, rfd, clap, rmcp, tokio, image, serialport).** Non-trivial entries:
  - `epaint_default_fonts`: OFL-1.1 AND Ubuntu-font-1.0.
  - `self_cell`: Apache-2.0 OR GPL-2.0.
  - `unescaper`: MIT OR GPL-3.0.
  - `serialport`: MPL-2.0.
  - `clipboard-win`: BSL-1.0.
  - `libloading`: ISC.
  - Unicode-3.0 (icu_*).

  The cargo-deny allowlist must include OFL-1.1, Ubuntu-font-1.0 (or disable eframe `default_fonts`), and MPL-2.0 if serialport ships. The OR-GPL crates resolve to their permissive option automatically.

## 4. Per-crate notes

**2D offsetting / boolean (the core CAM choice)**
- **cavalier_contours.** The only mature pure-Rust library that offsets polylines *with arc segments* (bulge) natively. That matters for G2/G3 output and for pocketing without polygonising. Pure Rust; deps are ahash (no-rng), smallvec, static_aabb2d_index, num-traits. Active (push 2026-10-21). One maintainer.
- **i_overlay.** Robust integer-snapped booleans plus outline/buffer. Very active with a fast major-version cadence (9.x), so pin it. `geo` 0.33 internally pins i_overlay 4.5.x, so using both means two copies.
- **clipper2-rust.** BSL-1.0 is permissive. The port claims full parity with Clipper2 C++, ported with Claude by MatterHackers. It is young (Feb 2026) and has one main maintainer. A good candidate as a second offset engine or for differential testing against cavalier_contours.
- **geo-clipper / clipper2 / clipper2-sys.** All compile C++ (cc / cxx). They break the pure-Rust rule and wasm32-unknown-unknown without emscripten. Reject for L0–L5.

**STEP import (truck)**
- **Released vs master.** Released truck crates are from 2024-09-20. The repo is active (push 2026-10-19), but issue #135 asks for a release because boolean panics and hangs are fixed only on master.
- **Real-world file problems** (issue titles/bodies read via GitHub API):
  - #136: Fusion 360 STEP products fail to load, because `description` is treated as required when ISO 10303-41 makes it OPTIONAL.
  - #133: an edge that fails conversion is dropped with only `eprintln`, and later edges get misnumbered. Faces silently get the wrong edges and the result is still `Ok`.
  - #123/#128: panic "tolerance must be no less than 1e-6" (NaN) when axis ∥ ref_direction.
  - #91: shapeops not implemented for stepio types.
- **Independent benchmark.** The step-conformance project (github.com/dan335/step-conformance, README read, 2026-10-12) scores shop parts as:

  | reader | shop parts passed |
  |---|---|
  | OpenCascade | 28/28 |
  | truck master | 23/28 |
  | truck released | 21/28 |

  Released truck also "ignores assembly placements". **Conclusion:** truck is usable for a best-effort import of simple AP203/AP214 parts. It is not reliable for production files. Plan for a git pin or fork, `catch_unwind` around import, and validation (face count, bounding box) before trusting results. STL import is the safe M0 path.
- **ogeom.** Licensing trap: the published 0.11.5 tarball says MIT/Apache, but the repo now declares LGPL-2.1-only as an OCCT derivative. Do not use.
- **brepkit.** AGPL. Do not use.
- **opencascade-rs.** The bindings themselves are LGPL-2.1 and need C++ OCCT. Rejected on both counts.

**Text / engraving**
- **Shaping.** rustybuzz is archived; use `harfrust` (MIT) plus `ttf-parser` (or skrifa, MIT OR Apache-2.0) for outline fonts.
- **Single-line fonts.** Use the original Hershey .jhf data under its permissive notice (keep the attribution text). Do not copy code from the kamalmostafa repo (GPL-2). The `hershey` parser crate is dual Apache/LGPL (pick Apache), and a .jhf parser is roughly 100 lines to write in-house.

**UI**
- egui, eframe, egui-wgpu, egui_plot and wgpu are mature, permissive and web-capable.
- rfd works natively and on web. On Linux it uses xdg-portal by default, with no GTK.
- Disable eframe `default_fonts` only if OFL/Ubuntu-font licenses are unwanted (both are permissive font licenses).

**MCP**
- rmcp is the official SDK, very active, with a tokio dependency. Use features `server` and `transport-io` only. Avoid `auth`, which pulls aws-lc-rs (C).

**Serial**
- serialport is MPL-2.0 (borderline per policy). Keep it in a separate optional sender crate, unmodified, with default features off (`libudev` off).

## 5. wasm32 compile check result

`cargo check --target wasm32-unknown-unknown` **succeeded**. The dependency set:

```
cavalier_contours, i_overlay, geo (no-default + earcut, spade), geo-types, kurbo, lyon_geom, lyon_path,
robust, spade, earcut, rstar, clipper2-rust, glam, nalgebra, approx, ordered-float, parry3d-f64,
stl_io, bvh (no-default + std), obvhs, truck-stepio, truck-meshalgo, truck-modeling, step-io, dxf,
usvg (no-default), svgtypes, ttf-parser, harfrust, serde, serde_json, schemars, thiserror, tracing,
indexmap, png, tiny-skia, rayon
```

The only fix needed was `uuid = { version = "1", features = ["js"] }` under `[target.wasm32-unknown-unknown.dependencies]`, required by dxf. Compiling is not the same as being correct at runtime: rayon runs sequentially on wasm.

## 6. Recommended shortlist for M0 (minimal)

- **Core (L0–L5, all wasm-clean):**
  - `glam` (DVec2/DVec3), or nalgebra if you need matrix solvers. Prefer glam for M0.
  - `cavalier_contours` for offsets and pocketing with arcs.
  - `i_overlay` for booleans and region ops.
  - `kurbo` for curve flattening and arc fitting.
  - `robust` for predicates.
  - `rstar` for spatial index.
  - `stl_io` for mesh input.
  - `serde`, `serde_json`, `schemars`, `thiserror`, `tracing`.
  - Optionally `clipper2-rust` as a cross-check engine in tests.
- **Shell:** `clap`, `anyhow`. Defer the egui stack until the UI milestone.
- **Dev:** `insta`, `proptest`, plus cargo-deny with an allowlist of MIT, Apache-2.0, BSD-2/3, ISC, Zlib, BSL-1.0, Unicode-3.0, Unlicense, and later OFL-1.1/Ubuntu-font-1.0. Deny GPL/LGPL/AGPL. Treat MPL-2.0 as an exception for serialport only.
- **Defer (M1+):**
  - dxf and usvg for 2D input.
  - truck-* for STEP, behind a feature flag, with a git pin and validation.
  - parry3d-f64 or obvhs for 3D queries.
  - rmcp and tokio, kept in a host-only crate.
  - harfrust, ttf-parser and Hershey data for engraving.
  - serialport in a separate optional crate.
- **Avoid:** geo-clipper, geo-offset, clipper2 (C++), clipper2-sys, meshopt, opencascade*, ogeom, brepkit, iso-10303, the `foxtrot` crates.io name, rustybuzz (archived), image with default features.
