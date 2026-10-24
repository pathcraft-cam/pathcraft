# PathCraft roadmap

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-23 · **Change:** minor (M0.1–M0.5, M0.8 and M0.12 landed; D25, D26 answered)

Milestone detail. The one-page summary is [ROADMAP.md](../ROADMAP.md).

Exit criteria are measurable: corpus metrics, tests and gates, not impressions. "Gates green" means
the full "before you finish" checklist in [AGENTS.md](../AGENTS.md) passes in CI on every Tier 1
platform ([architecture §2](architecture.md#platforms-and-toolchain)), plus the wasm check.

CI is GitHub Actions; the repository is on GitHub, private for now. Every run includes
`cargo xtask ci`, `cargo deny`, a DCO sign-off check, and Dependabot keeps Cargo dependencies
current. While the repository is private, its Actions minutes are limited (macOS counts 10×),
so pull requests run Linux x86_64, Windows x86_64 and wasm, and every push to `main` plus a
nightly run covers the full Tier 1 and Tier 2 matrix. An exit criterion counts only once that
full run is green. The split ends when the repository goes public.

Estimates are **agent-hours** (one capable coding agent working with tool access, including test
writing and review fixes). They are planning numbers with roughly ±50 % uncertainty. Parallel
agents shorten calendar time but not total hours.

Work packages have IDs `Mn.k` (milestone n, package k). IDs are stable: a package that is
dropped keeps its number unused, and new packages get the next free k. Commits and branches
carry the ID (see [AGENTS.md](../AGENTS.md)). M1–M5 get their work package tables
and IDs when the milestone before them is under way.

**Blocked by** lists the open owner questions (`Dn`) that must be answered before the
milestone starts. An agent never starts a milestone whose line is not empty (AGENTS.md,
"Owner questions"); answering a question removes it here.

Coverage below means the share of target cells within tolerance of the target surface (part +
allowance, or the achievable surface). The oracle computes it ([oracle.md](oracle.md)).

---

## Stages

The stage moves only when every item of its gate passes. Moving the stage is an owner decision;
[ROADMAP.md](../ROADMAP.md) shows the current one.

| Stage | Gate | Expected at |
|---|---|---|
| plan | Design and roadmap under owner review; no code | now |
| pre-alpha | Every M0 exit criterion passes in CI | end of M0 |
| alpha | Every M1 exit criterion passes, and the owner has cut at least 3 corpus 2.5D parts from verified PathCraft output on one committed controller (the owner's Smoothieware machine) without a surprise (sign-off noted in the commit that moves the stage) | end of M1 |
| beta | Every M2–M4 exit criterion passes; every v1 operation is reachable from the UI, the CLI and MCP | end of M4 |
| 1.0 | Every M5 exit criterion passes, including the owner's hardware sign-off per dialect family | end of M5 |

---

v1.0 (M0–M5) machines in 3 axes. From M0 on, every format and interface has its multi-axis
shape ([architecture §12](architecture.md#12-multi-axis-design)). The 4th axis follows in M6 and
M7, then 5-axis.

## M0 — Walking skeleton + oracle (≈ 78 h)

Blocked by: —

Scope: cargo workspace, xtask (`ci`, `layers`, `wasm-check`, `golden`, `verify-corpus`, `floors`, `assets`), clippy and deny
config, CI; command registry and JSON job file; STL import; flat end mill; **facing** operation;
**GRBL 1.1 post**; G-code parser; heightmap simulator; verifier; CLI `pathcraft-cli` (`run`, `verify`, `render`);
minimal stdio MCP server exposing the same commands; first 5 reference parts; golden tests;
multi-axis-ready formats (pose IR, tool-axis policy, kinematic chains, joint-space G-code events).

| ID | Work package | h |
|---|---|---|
| M0.1 | Repo skeleton (GitHub repository, CI split as above): Cargo workspace (`rust-version` = the pinned toolchain), lints (`clippy.toml`, `rustfmt.toml`), `deny.toml` (licences, advisories, banned network crates), xtask (`ci`, `layers`, `assets`; the other commands land with the packages that need them), CI, `ATTRIBUTION.md` (seeded from `local/research/dependencies.md`), `CODEOWNERS`, `crates/` and `apps/` layout | 8 |
| M0.2 | geom/mesh/tool minimal (Vec3, STL binary and ASCII with `units_in_file` and the bounding-box diagnostic, flat cutter) | 6 |
| M0.3 | job + ir + machine JSON, schemas, including the multi-axis fields (§12) | 8 |
| M0.4 | facing strategy + simple linking (retract to safe Z) | 6 |
| M0.5 | GRBL post + fmt_fixed + preamble | 4 |
| M0.6 | gcode lexer, parser, modal interpreter | 8 |
| M0.7 | oracle, flat cutters only: static checks, strict dialect reading, closed-mesh check, heightmap with the closed-form sweep, rapid, shank and ramp-angle checks, exact part check, comparison against part + allowance, severities, report, metamorphic and mutation tests (achievable surface: M1; other cutters: M3, M5) | 16 |
| M0.8 | engine registry, commands, Host, diagnostics | 6 |
| M0.9 | `apps/pathcraft-cli` + PNG render (`png` crate, hillshade), last-resort panic guard | 4 |
| M0.10 | `crates/mcp`: stdio MCP server, run as `pathcraft-cli mcp` | 4 |
| M0.11 | corpus (5 parts) + goldens + injected-fault tests | 4 |
| M0.12 | kin: chain data types, `fk`, `ik` without rotary motion, `unwrap`; hand-computed 4/5-axis `fk` cases | 4 |

Exit criteria:
- [ ] `pathcraft-cli run corpus/01-block/job.json -o out.nc` and the same call via MCP `job_run` produce byte-identical output, and both include a passing verify report.
- [ ] Injected faults are caught at the correct source line: (a) a feed move 0.5 mm into a wall gives `gouge`, and so does a 0.02 mm sideways gouge into a grid-aligned wall (exact part check); (b) a G0 through stock gives `rapid_contact`; (c) a missing G21 gives `preamble`; (d) F above `max_cut` gives `feed_limit`. Each is a test.
- [ ] Analytic: facing flatness 0.000 mm; faced-volume error within the [oracle.md](oracle.md) §3 bound on 3 stock sizes.
- [ ] 5 corpus parts × facing: 0 errors; coverage of the faced region = 100 %.
- [ ] Determinism: goldens are identical on every Tier 1 platform and wasm32-wasip1, with 1 and 8 threads.
- [ ] `cargo xtask layers` rejects a deliberately bad dependency (test fixture).
- [ ] All L0–L5 + oracle crates build for wasm32-unknown-unknown.
- [ ] Multi-axis readiness: a job with `tool_axis: Indexed`, a setup with rotary workholding, and G-code with an `A` word on a machine without an A axis each return `unsupported_axis_mode` at the right location (JSON pointer or line). Each is a test.
- [ ] `kin::fk` and `oracle::fk` each match 10 hand-computed poses (4th axis along X; AC trunnion) within 1e-9 mm and 1e-9 rad.
- [ ] Oracle self-tests ([oracle.md](oracle.md) §4): the metamorphic tests pass, and the mutation detection rate is 100 % for `block` defects deeper than 2 × `tol.gouge` on the 5 corpus parts.

## M1 — 2.5D core (≈ 146 h)

Blocked by: —

Scope: profile (inside/outside, climb/conventional, tabs), offset pocketing with islands, zigzag
clearing, drilling (G81/G82/G83 + expansion where unsupported), ramp/helix/plunge entry, lead-in
and lead-out arcs, ordering (nearest-neighbour + 2-opt), DXF and SVG import, arcs in output,
LinuxCNC and Smoothieware posts, corner-rest warnings (unreachable regions), corpus grows to 15 parts.
Oracle (owner approval, lands before the generators it judges): arcs and helices in the simulator,
fixtures (`KeepOut`), the achievable surface and coverage against it.

Exit criteria:
- [ ] Corpus (15 parts) × applicable ops: 0 gouge, rapid, limit or envelope errors.
- [ ] Pocket and profile coverage ≥ 99.5 % against the achievable surface. Every remaining region > 0.1 mm² is reported as an `unreachable` warning with location.
- [ ] Analytic pocket volumes (rectangle, circle, 2 islands) within the bound; hole-centre error ≤ 0.25 cell on the 5-diameter hole grid.
- [ ] "Slot narrower than tool" yields an `unreachable` warning and no toolpath into it.
- [ ] Ordering: total rapid length on the hole-grid part ≤ 1.10 × the best known tour (computed offline by brute force or Concorde, stored in expect.json).
- [ ] Output passes the GRBL arc-radius check after rounding (0 arc errors in a parser run in grbl mode).
- [ ] Smoothieware verified on the owner's machine before its post lands (I/J mode, unlisted preamble words, firmware build and `grbl_mode`, arc-radius check; architecture §6), results recorded in gcode.md.

## M2 — Desktop UI v1 (≈ 120 h)

Blocked by: —

Scope: egui/wgpu app (`apps/pathcraft` over `crates/ui-egui`). Job tree (setups → ops), part and stock view, toolpath preview coloured by
move class, simulation playback from the oracle heightmap, verify report panel with click-to-locate,
tool library editor, machine picker. Every action goes through a registry command. A local JSON
control channel (`--control <port>`: run a command, read UI state, `ui.screenshot`) and an
offscreen snapshot example let agents drive and look at the app, documented in
`docs/control-protocol.md`.

Exit criteria:
- [ ] A scripted UI test (egui_kittest or headless harness) builds the M1 pocket job from scratch. Its G-code is byte-identical to the CLI result.
- [ ] Test: every UI action maps to a registry id; no command is UI-only.
- [ ] UI tests for the verification rules (architecture §9.1): export is disabled while verification fails; a warning stays visible until the job changes; units, bounding box, machine and dialect are shown.
- [ ] 1 M-segment toolpath preview at ≥ 30 fps on the CI reference GPU (software renderer: ≥ 10 fps).
- [ ] Undo/redo round-trips for all M1 ops (property test: random edit sequences, then undo all, returns the original job byte-for-byte).

## M3 — 3D finishing and roughing (≈ 166 h)

Blocked by: —

Scope: STEP import (pinned `truck-stepio` with the validation wrapper, architecture §3) and 3MF import, ball and bull-nose cutters, drop-cutter
raster/parallel finishing, waterline, Z-level roughing with allowance, hemisphere and freeform corpus
parts. Oracle (owner approval): golden-section sweep and exact part check for ball and bull-nose
cutters.

Exit criteria:
- [ ] Hemisphere R25, ball R3, stepover 1.0 mm: measured scallop within the [oracle.md](oracle.md) §3 analytic band; coverage ≥ 99 % within scallop_max + tol.
- [ ] Drop-cutter vs oracle opening: max |CL-z − opening-z| ≤ 0.005 mm over 10⁴ random points on 5 meshes (flat, ball, bull).
- [ ] Z-level roughing leaves allowance 0.3 ± 0.05 mm on all corpus 3D parts; 0 gouges.
- [ ] Waterline on hemisphere: loop radii match analytic values ±0.005 mm at 10 Z levels.
- [ ] STEP import succeeds on ≥ 18/20 corpus STEP files (AP203/AP214 from 3 different CAD exporters); every failure is an error, never a wrong part.
- [ ] A STEP file that makes truck drop an edge or a face produces an import error, not a part (regression test).

## M4 — Adaptive clearing and rest machining (≈ 150 h)

Blocked by: —

Scope: engagement-controlled clearing, **Stage A** only: offset pocketing with engagement limiting
(corner loops, local trochoids, feed modulation), implemented solely from the academic sources
Choy & Chan 2003, Bae et al. 2003, Pateloup et al. 2004 and Ibaraki et al. 2010, each named in the
module's `//! Source:` note. **Stage B** (true constant-engagement clearing) is not built until
the owner has commissioned a patent freedom-to-operate review: commercial constant-engagement
methods are patented (for example US 8,295,972, priority 2008), and neither licence protects
users (Apache-2.0's patent grant covers only contributors' own patents, MIT has none). Stage A
brings most of the tool-life benefit on desktop machines. 2.5D first, then on Z-level layers, 2D and 3D rest
machining from the simulated stock, cycle-time estimator with acceleration limits.

Exit criteria:
- [ ] Oracle-measured radial engagement never exceeds target + 5° on corpus pockets (the engagement metric is added to the oracle with owner approval).
- [ ] Adaptive vs offset pocketing on corpus: estimated cycle time ≤ 0.9× at equal max chip load, 0 gouges.
- [ ] Rest machining after a 6 mm rough with a 2 mm tool: coverage ≥ 99.5 % and removed volume = the analytic remaining volume ±2 %.
- [ ] Cycle-time estimate within ±10 % of the times measured on two real machines (owner-provided logs).

## M5 — v1.0 release (≈ 102 h)

Blocked by: —

Scope: the committed v1 controllers (GRBL 1.1, Smoothieware, LinuxCNC) with goldens, plus each
conditional one (grblHAL, Mach3/4, FluidNC) that the owner signs off; machine library (≥ 8 popular desktop
machines); engraving (single-line font from the `PATHCRAFT_FONTS_DIR` build input, V-carve basic); PCB stock workflow (PCB blank material, isolation and engraving from SVG or DXF; Gerber import follows in v1.x); docs site;
installers for Windows, macOS and Linux; MCP tool docs and an agent tutorial. Oracle (owner
approval): V-bit, chamfer and engraver sweep on the 0.01 mm tiles ([oracle.md](oracle.md) §3).

Exit criteria:
- [ ] Every corpus part × every applicable op × every v1 dialect: 0 errors; the floors in `corpus/` are all at or above M4 values.
- [ ] Each v1 dialect's output is accepted by the real controller or its official simulator, *in the owner's lab* (owner signs off; ≥ 3 test parts cut per dialect family).
- [ ] Fuzzing: 24 h `cargo fuzz` on the gcode parser and importers with no panics (corpus checked in).
- [ ] Clean `cargo deny`, complete ATTRIBUTION.md, reproducible release builds (two builders, same hash).

## M6 — Indexed 4th axis, 3+1 (≈ 130 h, ±100 %)

Blocked by: —

Scope: rotary workholding (chuck, tailstock as workpiece-frame fixtures),
cylindrical clearance, the `Indexed` tool-axis policy (the existing 2.5D and 3D strategies run in
the rotated workpiece frame), `kin::ik` for one part-side rotary joint, rotary post output for
the v1 dialects that drive a 4th axis, tri-dexel stock model and holder/shank collision in the
oracle (owner approval), rotary corpus parts. Needs multi-axis research first (open items in the
local research notes, `local/research/controller-dialects.md`).

Exit criteria:
- [ ] Hex bar from round stock (6 faces at 60° indices): 0 errors; coverage ≥ 99.5 % on every face.
- [ ] Tri-dexel and heightmap results agree within the [oracle.md](oracle.md) §3 bounds on every M0–M3 corpus case (the 3-axis corpus serves as known answers).
- [ ] Injected faults: an index rotation below the clearance cylinder gives an error at the right line; A outside its range gives `envelope`.
- [ ] Round trip: IR pose → post (`ik`) → parser → `oracle::fk` reproduces every pose within 1e-6 mm.
- [ ] Owner hardware sign-off on the owner's Smoothieware machine with its rotary A axis. Before its rotary post is written, Smoothieware's rotary behaviour is verified on that machine (axis word, wrap and rollover, feed units for rotary moves) and recorded in gcode.md. LinuxCNC's simulator serves as the second reference.

## M7 — Wrapped and simultaneous 4th axis (≈ 160 h, ±100 %)

Blocked by: —

Scope: wrapped 2.5D (geometry unrolled onto a cylinder: engraving, slots, pockets), rotary
roughing and finishing around the A axis, `Simultaneous` blocks, joint-space subdivision,
inverse-time feed output.

Exit criteria:
- [ ] Wrapped slot on cylinders of 3 diameters: depth error ≤ `tol.gouge`, width error ≤ 0.02 mm.
- [ ] Every emitted rotary move: the oracle-reconstructed path stays within `linearize_tol` of the IR path.
- [ ] Inverse-time feed: tool-tip speed reconstructed by the oracle within 1 % of the IR feed on every move.

## Open

Items that belong to no work package yet. Remove an item when a package takes it or it lands.

- Write the M0 exit criteria as tests (`#[ignore]` until they pass), so milestone status comes from
  test results.
- MCP structured tool output (`outputSchema` from the registry's output schemas,
  `structuredContent`), once a client needs it; today results are JSON text (architecture §9).
- PR template: the clean-room statement from CONTRIBUTING.md as a checkbox.
- G-code reader: G53 moves need `Machine::wcs_origin`, and G28/G30 motion is rejected
  (`E-REFPOS`). If D26 settles on `G53 G0 Z<safe>` for the final retract, the oracle must be
  given the WCS origin, or the reader must learn a "machine-frame Z" event (owner review of
  `crates/gcode`).
- GRBL 1.1 reader facts to verify against GR-CMD before the oracle relies on them: M6 (rejected
  for now), M1 (accepted), the arc radius tolerance (NIST 0.002 mm assumed), and the
  70-character `W-LONGLINE` limit [J].
- Arm runners (`ubuntu-24.04-arm`, `windows-11-arm`) in the main and nightly CI matrix may not be
  available to a private repository on the free plan; check the first run on `main` and adjust
  the matrix or the Tier 1/Tier 2 promise (owner decision).
- Making the repository public (owner decision; after the D1 trademark check): ends the CI split
  and makes the `CODEOWNERS` review and branch protection on `main` enforced (D15).
- GRBL 1.1 sign-off path: the owner has no GRBL hardware yet and GRBL has no official simulator.
  Decide before M5 (for example an Arduino Uno with a CNC shield running GRBL 1.1, ~€20–30, for
  acceptance; a real GRBL machine for the "parts cut" criterion).
- Release signing (Apple developer account, Windows code-signing certificate) costs money: owner
  decision before M5.
- Pull fuzzing forward: "every command survives empty or garbage params" in M0, gcode parser
  fuzzing in M0 or M1 (the 24 h run stays in M5).
- Real CAD corpus parts (M1 on): keep them in a separate corpus repository, fetched at pinned
  commits and sha256-verified, never committed here. The simple parts are generated in code
  (`crates/engine/src/corpus_tests.rs`, written by `cargo xtask golden --bless`).
- Corpus runtime floors: oracle.md §5 lists "max runtime ×" among the floors, but a runtime
  ratio needs a reference (a baseline machine or a reference run); `verify-corpus` records the
  runtimes in `target/corpus/report.json` without a floor until that is decided.
- The `golden-wasip1` CI job (`cargo xtask golden --wasi`) and the macOS and arm64 golden runs
  have run locally (Linux x86_64 and wasm32-wasip1 under wasmtime 49) but not yet on GitHub;
  check the first run on `main`.
- The corpus mutation test's dense reference measures gouge depth against a box part; parts
  that are not boxes (M1) need a sampled point-in-solid reference, as oracle.md §4 describes.
- Verify the citations marked "Not verified" in `local/research/` before an
  algorithm relies on them, and the controller facts in the dialect open items (FluidNC, GRBL M6,
  multi-axis support).
- Path blending: LinuxCNC and Mach blend corners by their configuration (G64), so the cut path
  can deviate from the programmed path the oracle checks. Decide whether the preamble sets
  exact-path mode (G61) where documented, or whether a stated blend tolerance enters the check
  tolerances. Until then the oracle treats G61/G64 as a `block` finding ([oracle.md](oracle.md) §2).
  Settle before the LinuxCNC post (M1).
- Patent freedom-to-operate review before adaptive Stage B (owner commissions it; spending).
- Owner review of [oracle.md](oracle.md), including the multi-axis changes.
- Oracle (M0.7) points for the owner, where oracle.md leaves the implementation a choice:
  the per-triangle depth of the exact check (how deep the part surface reaches into the cutter;
  it can under-read an inside-corner gouge by up to √2); the extra inputs `start` (tool position
  before the first move) and the per-file tool of a split job; which parser warnings besides
  those listed in §2 step 1 block (`W-LIMIT` does, the others warn); "rapids across the part"
  read as rapids whose footprint overlaps the stock or part box; `allowance_xy` as a dilation of
  the part's height field; ignore regions as XY rectangles; and the finding codes not named in
  oracle.md (`invalid_input`, `unsupported`, `gcode_warning`, `grid_coarsened`).

## Later (not scheduled)

- 3+2 indexed 5-axis (two-joint `ik`, holder collision); then simultaneous 5-axis (research
  first).
- Machine sender (post-1.0 at the earliest): a separate crate, not reachable from MCP, with its own
  safety review and owner decision (architecture §1).
- Browser build (wasm UI via eframe web).
