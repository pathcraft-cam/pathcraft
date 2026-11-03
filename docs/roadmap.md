# PathCraft roadmap

> **Last reviewed:** 2026-10-28 (M2 close)

Milestone detail. The one-page summary is [ROADMAP.md](../ROADMAP.md).

Exit criteria are measurable: corpus metrics, tests and gates, not impressions. "Gates green" means
the full "before you finish" checklist in [AGENTS.md](../AGENTS.md) passes in CI on every Tier 1
platform ([architecture §2](architecture.md#platforms-and-toolchain)), plus the wasm check.

CI is GitHub Actions; the repository is on GitHub, private for now. CI has two tiers (owner
decision, 2026-11-02): a pull request runs the **quick check**, `cargo xtask ci --quick`, which is
every gate except the full `cargo test` (the golden and corpus gates still run every corpus job,
so they catch two pull requests that pass apart and break together), and every push to `main`
runs the **full** `cargo xtask ci` as the fail-safe. The full local `cargo xtask ci` before a
pull request is ready is the gate for tests (AGENTS.md, "Picking work"); a red `main` is fixed
before any other work. Pull requests also run `owner-paths`, which lists changes to
the oracle's paths and refuses pull requests that mix them with other files (D35). Dependabot keeps Cargo dependencies
current. While the repository is private, its Actions minutes are limited (macOS counts 10×),
so pull requests run Linux x86_64, Windows x86_64 and wasm, and every push to `main` plus a
nightly run covers the full Tier 1 and Tier 2 matrix. An exit criterion counts only once that
full run is green. The split ends when the repository goes public.

**Reduced CI (D46, temporary).** The Actions minutes are short, so until they are reinstated
CI runs only the `gates` job on Linux x86_64: the quick check for pull requests, the full
`cargo xtask ci --no-deny` (which includes the wasm check) for pushes to `main` and manual runs,
plus `owner-paths`. Windows, macOS, arm, Tier 2, the wasip1 goldens, `cargo deny` and the
nightly run are switched off, not deleted: setting the repository variable `FULL_CI` to `true` brings them all
back. Meanwhile every pull request runs the full `cargo xtask ci` (with `cargo deny`) locally and
says so in its description, and no exit criterion is ticked until the full CI has run green
again. To save minutes further, draft pull requests run no CI (it starts when the pull request
is marked ready for review), a new push cancels the run of the commit it replaces (on a pull
request, and on `main`, where the newest run covers the commits before it), and a pull
request or push to `main` that changes only Markdown files runs just the `assets` and `docs`
gates (a corpus part's `README.md` counts only when edited, not added, deleted or renamed: a
test checks that every part has one).

Estimates are **agent-hours** (one capable coding agent working with tool access, including test
writing and review fixes). Measured so far, they run high by a factor of about 5 to 8: M0
(78 h estimated) landed between 2026-10-23 17:00 and 2026-10-24 08:00 by its commit times, and
the 16 finished M1 packages (158 h estimated) between 2026-10-26 19:00 and 2026-10-27 16:30. Read
them as relative sizes until they are recalibrated at the end of M1 against the elapsed times
recorded in the Done column (D39): every package's pull request states its elapsed time (from
starting the package to the pull request being ready), and the Done cell carries it as
`✓ #n (N h)`. Commit times do not measure work (commits are often made in batches), so the
packages before D39 have no recorded time. Parallel agents shorten calendar time but not total
hours.

The limit on progress is the owner's time, not agent time: oracle packages, reviews, decisions
and hardware checks gate every stage. [ROADMAP.md](../ROADMAP.md) lists what waits on the owner.

Work packages have IDs `Mn.k` (milestone n, package k). The **Done** column holds ✓ and the
pull request that finished the package, set in that same pull request (AGENTS.md, checklist); an
empty cell is open work. An exit criterion is ticked, with the tests or gate that prove it, once
the full CI run on `main` passes it. IDs are stable: a package that is
dropped keeps its number unused, and new packages get the next free k. A milestone inserted
between two others takes the earlier one's number and a letter (M2b, between M2 and M3), and
its packages are `M2b.k`. Commits and branches
carry the ID (see [AGENTS.md](../AGENTS.md)). M1–M5 get their work package tables
and IDs when the milestone before them is under way. When every open package of a milestone
waits on the owner, agents may start the next one (D41, AGENTS.md "Picking work").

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
| plan | Design and roadmap under owner review; no code | before M0 |
| pre-alpha | Every M0 exit criterion passes in CI | end of M0 (reached 2026-10-27, D37) |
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

| ID | Work package | h | Done |
|---|---|---|---|
| M0.1 | Repo skeleton (GitHub repository, CI split as above): Cargo workspace (`rust-version` = the pinned toolchain), lints (`clippy.toml`, `rustfmt.toml`), `deny.toml` (licences, advisories, banned network crates), xtask (`ci`, `layers`, `assets`; the other commands land with the packages that need them), CI, `ATTRIBUTION.md` (seeded from `local/research/dependencies.md`), `CODEOWNERS`, `crates/` and `apps/` layout | 8 | ✓ #5 |
| M0.2 | geom/mesh/tool minimal (Vec3, STL binary and ASCII with `units_in_file` and the bounding-box diagnostic, flat cutter) | 6 | ✓ #5 |
| M0.3 | job + ir + machine JSON, schemas, including the multi-axis fields (§12) | 8 | ✓ #5 |
| M0.4 | facing strategy + simple linking (retract to safe Z) | 6 | ✓ #5 |
| M0.5 | GRBL post + fmt_fixed + preamble | 4 | ✓ #5 |
| M0.6 | gcode lexer, parser, modal interpreter | 8 | ✓ #5 |
| M0.7 | oracle, flat cutters only: static checks, strict dialect reading, closed-mesh check, heightmap with the closed-form sweep, rapid, shank and ramp-angle checks, exact part check, comparison against part + allowance, severities, report, metamorphic and mutation tests (achievable surface: M1; other cutters: M3, M5) | 16 | ✓ #5 |
| M0.8 | engine registry, commands, Host, diagnostics | 6 | ✓ #5 |
| M0.9 | `apps/pathcraft-cli` + PNG render (`png` crate, hillshade), last-resort panic guard | 4 | ✓ #5 |
| M0.10 | `crates/mcp`: stdio MCP server, run as `pathcraft-cli mcp` | 4 | ✓ #5 |
| M0.11 | corpus (5 parts) + goldens + injected-fault tests | 4 | ✓ #5 |
| M0.12 | kin: chain data types, `fk`, `ik` without rotary motion, `unwrap`; hand-computed 4/5-axis `fk` cases | 4 | ✓ #5 |

Exit criteria (met 2026-10-27: the full CI run on `main` is green on every platform; stage pre-alpha, D37):
- [x] `pathcraft-cli run corpus/01-block/job.json -o out.nc` and the same call via MCP `job_run` produce byte-identical output, and both include a passing verify report. *(tests: `cli_run_and_mcp_job_run_write_identical_bytes`, `corpus_01_block_cli_and_mcp_write_the_golden_bytes` (apps/pathcraft-cli/tests/cli.rs))*
- [x] Injected faults are caught at the correct source line: (a) a feed move 0.5 mm into a wall gives `gouge`, and so does a 0.02 mm sideways gouge into a grid-aligned wall (exact part check); (b) a G0 through stock gives `rapid_contact`; (c) a missing G21 gives `preamble`; (d) F above `max_cut` gives `feed_limit`. Each is a test. *(tests: `injected_faults_are_caught_at_their_line` per corpus part (engine corpus tests), oracle/tests/faults.rs)*
- [x] Analytic: facing flatness 0.000 mm; faced-volume error within the [oracle.md](oracle.md) §3 bound on 3 stock sizes. *(tests: `facing_is_flat_and_the_faced_volume_is_within_the_bound` (engine corpus tests), oracle/tests/analytic.rs)*
- [x] 5 corpus parts × facing: 0 errors; coverage of the faced region = 100 %. *(`cargo xtask verify-corpus`: 01–05 at 100 % coverage, 0 errors)*
- [x] Determinism: goldens are identical on every Tier 1 platform and wasm32-wasip1, with 1 and 8 threads. *(`cargo xtask golden` with 1 and 8 threads on every Tier 1 platform; CI job `goldens (wasm32-wasip1)`)*
- [x] `cargo xtask layers` rejects a deliberately bad dependency (test fixture). *(tests: `rejects_a_dependency_on_a_higher_layer` and the other rejection tests in xtask/src/layers.rs)*
- [x] All L0–L5 + oracle crates build for wasm32-unknown-unknown. *(`cargo xtask wasm-check`, CI job `wasm`)*
- [x] Multi-axis readiness: a job with `tool_axis: Indexed`, a setup with rotary workholding, and G-code with an `A` word on a machine without an A axis each return `unsupported_axis_mode` at the right location (JSON pointer or line). Each is a test. *(tests: `multi_axis_readiness_tool_axis_indexed`, `multi_axis_readiness_rotary_workholding` (crates/job/tests/job.rs), `an_a_word_on_a_machine_without_a_is_unsupported_axis_mode_at_its_line` (oracle/tests/faults.rs))*
- [x] `kin::fk` and `oracle::fk` each match 10 hand-computed poses (4th axis along X; AC trunnion) within 1e-9 mm and 1e-9 rad. *(tests: crates/kin/src/tests.rs, oracle/tests/fk.rs)*
- [x] Oracle self-tests ([oracle.md](oracle.md) §4): the metamorphic tests pass, and the mutation detection rate is 100 % for `block` defects deeper than 2 × `tol.gouge` on the 5 corpus parts. *(tests: `mutants_deeper_than_twice_tol_gouge_are_all_caught` per corpus part (engine corpus tests), oracle/tests/metamorphic.rs, oracle/tests/mutation.rs)*

## M1 — 2.5D core (≈ 168 h)

Blocked by: —

Scope: profile (inside/outside, climb/conventional, tabs), offset pocketing with islands, zigzag
clearing, drilling (G81/G82/G83 + expansion where unsupported), ramp/helix/plunge entry, lead-in
and lead-out arcs, ordering (nearest-neighbour + 2-opt), DXF and SVG import, arcs in output,
LinuxCNC and Smoothieware posts, corner-rest warnings (unreachable regions), corpus grows to 15 parts.
Oracle (written by the owner, D28, or by an oracle-only agent session the owner assigns, D33;
lands before the generators it judges): arcs and helices in
the simulator, fixtures (`KeepOut`), the achievable surface and coverage against it, and G61
accepted where documented (D29). A 2D job is verified against the 3D part named by the setup's `verify_part` when given, else
against a part derived from the drawing and the operations (D30), built by `pathcraft-reference`
(D36). Agents write the generators. The M1 oracle has landed (M1.15): the posts may emit arcs,
the LinuxCNC post can pass with G61, and coverage is measured against the achievable surface.

| ID | Work package | h | Done |
|---|---|---|---|
| M1.1 | geom 2D: `Vec2`, polylines with arcs (bulge), closed regions with holes, orientation, containment, deterministic arc linearisation within a tolerance | 10 | ✓ #6 |
| M1.2 | geom offsets of regions with holes (arcs kept), regions from loops (crossing check, even-odd nesting); own implementation after the dependency audit (architecture §2) | 12 | ✓ #6 |
| M1.3 | import: DXF (ASCII; `LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`, `POLYLINE`; `$INSUNITS` or an error), chaining into closed regions and open curves, bounding-box diagnostic | 12 | ✓ #6 |
| M1.4 | import: SVG (`path`, basic shapes, `transform`, `viewBox` and physical units or an error), same output as DXF | 10 | ✓ #6 |
| M1.5 | job: `profile`, `pocket` and `drill` operation kinds, 2D part sources and geometry selection (extends `job/1`, D27) | 6 | ✓ #6 |
| M1.6 | engine, CLI and MCP: DXF/SVG `part.import`, 2D parts in `job.run`, the setup's `verify_part` (D30) | 4 | ✓ #14 |
| M1.7 | drilling strategy: hole detection from circles, simple, dwell and peck cycles as plain moves (canned-cycle output, the IR's `Cycle`, stays opt-in for later) | 8 | ✓ #6 |
| M1.8 | linking: ordering (nearest-neighbour, then 2-opt) for holes and regions | 6 | ✓ #6 |
| M1.9 | profile strategy: inside/outside, climb/conventional, step-downs, tabs | 14 | ✓ #6 |
| M1.10 | pocket strategy: offset pocketing with islands, zigzag clearing | 16 | ✓ #6 |
| M1.11 | entries and leads: plunge, ramp, helix; lead-in and lead-out arcs on the waste side and straight leads along the end moves, within the room the strategy measures | 10 | ✓ #6, #14 |
| M1.12 | unreachable regions: corner-rest and narrow-slot warnings with locations | 6 | ✓ #6 |
| M1.13 | posts: arc output (GRBL, LinuxCNC), LinuxCNC (after M1.15 accepts G61); lead arcs and helices as IR arcs; corpus part 16 on a LinuxCNC machine. The Smoothieware part is M1.18 | 8 | ✓ #27 (0.8 h) |
| M1.14 | corpus to 15 parts, goldens, injected-fault tests | 8 | ✓ #14 |
| M1.16 | derived verification part (D30): the stock minus what each 2D operation removes, as a closed mesh (polygon booleans on regions with arcs, conforming edges, walls between depths) | 12 | ✓ #14 |
| M1.17 | verification reference (D36): `pathcraft-reference` (`crates/reference/`, L4½, may depend on geom, mesh and job, and tool for the job's data types; an owner path) takes the derived part (`engine/src/derive.rs`) and the removal areas built in `engine/src/pipeline.rs` out of the engine, with its own reading of the selection rules (even-odd nesting, circle detection) instead of `strategy::planar`, and a test that both readings agree on every corpus part; goldens and reports unchanged. Updates `cargo xtask layers`, CODEOWNERS, `owner-paths`, AGENTS.md (workspace map, the oracle's paths) and oracle.md (trust boundary). Owner, or an oracle-only agent session (D33); its own pull request | 8 | ✓ #20 (0.4 h) |
| M1.18 | Smoothieware post (split off M1.13): dialect, arcs on or off as the hardware check decides, goldens (after the owner's hardware check, architecture §6) | 2 | |
| M1.15 | oracle, **owner** (D28; or an oracle-only agent session the owner assigns, D33): arcs and helices in the simulator, `KeepOut` fixtures, achievable surface and coverage against it, G61 accepted where documented (D29) | 16 | ✓ #20 (0.7 h) |

Exit criteria:
- [ ] Corpus (15 parts) × applicable ops: 0 gouge, rapid, limit or envelope errors.
- [ ] Pocket and profile coverage ≥ 99.5 % against the achievable surface. Every remaining region > 0.1 mm² is reported as an `unreachable` warning with location.
  Holding tabs are intended leftover: each tab is a declared ignore region, not a miss (owner
  decision; the oracle accepts such regions). The reference rebuilds the
  tab regions from the job (D47, architecture §3); a drilled hole larger than its tool is a
  warning, and the corpus drills each hole with a tool that matches it (D48). With both,
  15-plate-two-tools rises from 99.254 % to 100 %.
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

| ID | Work package | h | Done |
|---|---|---|---|
| M2.1 | App shell: `apps/pathcraft` window (eframe on wgpu) over `crates/ui-egui`, the desktop `Host`, the panic guard, a headless test harness (egui_kittest or equivalent); egui, eframe and wgpu audited and recorded in `ATTRIBUTION.md`. The other M2 packages build on it | 14 | ✓ #26 (1.0 h) |
| M2.2 | engine: job editing as commands in the session, undo and redo; the property test (random edit sequences, then undo all, returns the job byte for byte) | 14 | ✓ #25 (0.6 h) |
| M2.3 | The layout of architecture §9.1 (D42): ribbon tabs and the always-visible strip (setup selector, Calculate all, job status); left panel Setup tab (machine and axes, workholding, stock, coordinate origin, clearance) and Geometry & operations tab; operation editors for facing, profile, pocket and drill; tool library editor; manual Calculate with out-of-date marking; every action a registry command, shown as that command (after M2.1; edits through M2.2) | 22 | ✓ #39 (0.8 h) |
| M2.4 | 3D view: part, stock and toolpath preview coloured by move class; 1 M segments at ≥ 30 fps on the reference GPU (software renderer ≥ 10 fps at fit-to-part) (after M2.1) | 20 | ✓ #41 (1.0 h) |
| M2.5 | Bottom panel and status bar (architecture §9.1): Verify tab (the report with click-to-locate, warnings visible until the job changes, acknowledged, never hidden), G-code tab (in step with playback), Commands tab (every action as its command, copyable); export disabled while a `block` finding stands or an operation is out of date; units, bounding box, machine, dialect and axes always shown (after M2.1) | 14 | ✓ #46 (0.8 h) |
| M2.6 | Simulation playback from the oracle's stock model, not from the preview (after M2.4) | 14 | ✓ #48 (1.2 h) |
| M2.7 | Control channel `--control <port>` (run a command, read UI state, `ui.screenshot`), an offscreen snapshot example, `docs/control-protocol.md` (after M2.1) | 14 | ✓ #40 (0.7 h) |
| M2.8 | The scripted UI test that builds the M1 pocket job from scratch, byte-identical to the CLI result, and the test that every UI action maps to a registry id (after M2.3, M2.5) | 8 | ✓ #52 (0.9 h) |

Exit criteria:
- [ ] A scripted UI test (egui_kittest or headless harness) builds the M1 pocket job from scratch. Its G-code is byte-identical to the CLI result.
- [ ] Test: every UI action maps to a registry id; no command is UI-only.
- [ ] UI tests for the verification rules (architecture §9.1): export is disabled while verification fails; a warning stays visible until the job changes; units, bounding box, machine and dialect are shown.
- [ ] 1 M-segment toolpath preview at ≥ 30 fps on the reference GPU (software renderer: ≥ 10 fps at
  fit-to-part). The reference GPU is the owner's development machine, measured by hand with
  `view3d_bench` (CI has no GPU); the software figure is measured at fit-to-part, where the levels
  of detail apply by design (owner decision).
- [ ] Undo/redo round-trips for all M1 ops (property test: random edit sequences, then undo all, returns the original job byte-for-byte).

## M2b — UI usability (≈ 238 h)

Blocked by: —

Scope: make the desktop app usable for people who run CNC machines, after the owner's first
hands-on test (2026-10-31) found M2's UI complete in function but hard to use: the workflow is
not obvious, editors are long lists of unexplained fields with the important ones not
highlighted, buttons look like input fields, errors appear as unexplained text under the
ribbon, the layout does not show what belongs together, the ribbon is a plain row of buttons,
paths are typed (no file dialog, no drag-and-drop), and nothing can be selected in the 3D view.
M2b inserts between M2 and M3 (owner decision, 2026-10-31): agents take its packages before the
open M3 packages. Every action stays a registry command (architecture §9.1); the visual design,
icons and naming stay PathCraft's own (AGENTS.md rule 8): no other program's look, layout or
icons, only the general pattern of a grouped ribbon.

Order: M2b.1 first (the others use its widgets and styles); M2b.3 and M2b.5 need only the
current shell and may run beside it.

A workflow-guidance strip (seven step chips under the ribbon with statuses and a hint, the
former M2b.7) was built as a prototype and rejected by the owner (#100, 2026-11-01). M2b.8 to
M2b.24 are the UI/UX review's packages UX-1 to UX-17 (2026-11-02; its report is linked from the
owner's decisions D55–D61, #107–#113), with the owner's decisions written into them; M2b.25 is
the tool library of D58. Order: M2b.8 first (its canvas-size test guards the others); the
shared change of M2b.10 before the rest of it; M2b.17 before M2b.18; the others in their order
where they touch the same panel. After M2b.16, the M2b exit walkthrough is timed and counted
again against the review's 47 actions for the corpus 07 pocket.

| ID | Work package | h | Done |
|---|---|---|---|
| M2b.1 | Visual style: one theme module for spacing, framed and titled groups, a text hierarchy (headings, labels, hints); buttons clearly distinct from input fields (filled, raised, accent for the primary action; fields inset with their label and unit); an icon set drawn in code or from a permissive set with its `ATTRIBUTION.md` row; the left panel, inspector and dialogs regrouped with it | 14 | ✓ #89 (1.2 h) |
| M2b.2 | Ribbon: each tab in labelled groups (for example Job: File, History, Libraries), large icon buttons for the main actions and small ones for the rest, one obvious entry point per tab, tooltips naming the action and its command; the strip (setup selector, Calculate all, job status) restyled to match (after M2b.1) | 10 | ✓ #97 (1.0 h) |
| M2b.3 | Messages: a Messages tab in the bottom panel beside Verify, G-code and Commands, replacing the error and warning lines under the ribbon. Each message has its severity, a plain-language explanation of its code (one table of explanations for every engine error code, tested to cover them all), its location (click to locate: a field, a part, a G-code line) and what to do about it; a count badge on the tab and a short toast for a new error; messages stay until the next action that clears them, never silently dropped | 12 | ✓ #91 (1.1 h) |
| M2b.4 | Editors: each editor (facing, profile, pocket, drill, part, tool, setup) shows its essential fields first and the rest under a collapsed "Advanced" group; every field has its unit, a one-line hint and a tooltip; defaults from the tool, stock and material where the format allows, never made up; invalid values marked beside the field before anything is sent (after M2b.1) | 16 | ✓ #98 (1.1 h) |
| M2b.5 | Files: native open and save dialogs (`rfd` or an equivalent, licence read and recorded, Linux backend chosen so it adds no copyleft or C build dependency outside the app), drag-and-drop of STL, 3MF, STEP, DXF, SVG and job files onto the window, recent files, and a start screen (New, Open, Recent, the corpus examples); typed absolute paths stay possible | 10 | ✓ #94 (0.9 h) |
| M2b.6 | 3D selection: hover highlight and click to select a part, a contour of a drawing or a toolpath segment (ray picking against the part's BVH and the preview's segments); the selection shows in the inspector and in the left panel; picked contours become an operation's geometry selection; a picked segment shows its G-code line (after M2b.1) | 18 | ✓ #99 (1.2 h) |
| M2b.8 | Layout guard rails (UX-1): a one-line status bar with fixed slots (no text wraps it taller; a long reason is cut with the whole text in its tooltip), a fixed ribbon height with icon-only buttons below 1100 px, and a snapshot-harness test at 800×600, 1280×800 and 1920×1080 that the 3D canvas keeps a minimum size after every scripted state (the status bar that covered the window on a STEP part, review C28, as its regression test) | 8 | ✓ #115 (1.8 h) |
| M2b.9 | Collapsible panels (UX-2, D55): the bottom panel collapses to its tab row and opens again (on a click, and by itself on a blocking finding or a new error), the side panels collapse and remember their widths in the settings store; the 3D view takes the room | 8 | ✓ #134 (0.8 h) |
| M2b.10 | Show what exists (UX-3): `view.scene` returns the parts without a setup, and the stock with its coordinate origin for a setup without operations, in its own `Shared change:` pull request first; the 3D view draws them, and canvas empty states (what to do next, with the button for it) replace the info lines | 8 | ✓ #118 (1.5 h) |
| M2b.11 | Plain-language messages (UX-4): each message as a headline, its cause, one action button and folded details (code, command, pointer); the root cause first, not under a summary; numbers rounded for display (0.01 mm); written copy for the 25 most frequent codes; the `.stp` case and a params error as tests; a failed import leaves no empty new job; the "every code explained" test stays | 8 | ✓ #117 (1.4 h) |
| M2b.12 | Readable verification (UX-5, D57): the verdict in words and colour ("Passed with N warnings" in the warning colour, never a clean pass while warnings stand), lengths and areas at 0.01, findings grouped by operation and kind with one sentence per kind; presentation only: no finding hidden, counts kept, no oracle path | 8 | ✓ #121 (4.0 h) |
| M2b.13 | Failed verification in the view (UX-6): the failing program drawn dimmed with markers at its findings, *Locate* opens playback paused at the finding's step with the tool shown, and a path made stale by an edit drawn dimmed; the points come from what `sim.stock` already reads, the oracle stays independent | 12 | ✓ #130 (2.5 h) |
| M2b.14 | The basics (UX-7): keyboard shortcuts (Ctrl+N/O/S/Shift+S/Z/Y, Delete, Enter, F, 1–4 for the views, Space for play), a Save / Don't save / Cancel prompt in place of the "Discard unsaved edits" checkbox, undo and redo that name what they undid in a toast, and the job's name and file in the window title; each runs the existing commands | 8 | ✓ #125 (2.7 h) |
| M2b.15 | Choices in words (UX-8): a label table for every enum the editors show (`stock_corner`, `part_point`, min/max, the operation kinds such as `dropcutter` as "Raster finishing"), an origin corner picker, the tool axis in words, contours numbered from 1, the file name in place of the path; display only, the values written stay the format's | 8 | ✓ #122 (3.0 h) |
| M2b.16 | Placement (UX-9, D59): place-part presets (centre on the stock, on a stock corner, on the stock top) as one `job.edit` each in the setup's frame (rule 7), an origin triad in the 3D view, and notices for a part outside the stock and a stock larger than the machine's travel | 8 | ✓ #129 (1.2 h) |
| M2b.17 | Job tree, step 1 (UX-10, D56): one tree in the left panel in shop order (Machine, Tools, Parts, the setups with stock, origin, operations and program) in place of the Setup and Geometry & operations tabs, the tool library window and the setup selector; the inspector edits any node; row icons PathCraft's own | 16 | ✓ #131 (2.6 h) |
| M2b.18 | Job tree, step 2 (UX-11, D56): placeholder rows for what is missing, the next one marked, each node's status, failures shown on their operation; a placeholder only navigates (`actions::LOCAL`) | 8 | ✓ #140 (1.3 h) |
| M2b.19 | Ribbon slimming (UX-12): dialog buttons in the ribbon and the typed paths in a File menu field, one name per action, one primary button per state, tooltips in plain words first and the command after (D60: it stays), "Verify a file" hidden until the app has it | 8 | ✓ #143 (1.2 h) |
| M2b.20 | Editor ergonomics (UX-13): Apply and Revert that stay in view, a mark on a changed editor, Enter applies, values checked on leaving a field (`job.validate`), the stepover shown in both units, no truncated labels or units | 8 | ✓ #132 (1.0 h) |
| M2b.21 | Preview readability (UX-14): labelled view buttons, isolate or dim by operation, dashed rapids that can be hidden, fit to the part after the first calculation, *Reload* removed; mask-based like the legend, no buffers rebuilt | 8 | ✓ #144 (0.8 h) |
| M2b.22 | Simulation bar (UX-15): a timeline at the bottom of the canvas split by operation, a speed control, start at step 0, plain wording; the playback state machine stays | 8 | ✓ #142 (1.5 h) |
| M2b.23 | Export feedback (UX-16, D61): a success toast with the files written and *Show folder* (a host action in `actions::LOCAL`), *Calculate* beside every lock reason, and the "Program out of date – recalculate?" dialog on Export | 6 | ✓ #141 (0.8 h) |
| M2b.24 | Accessibility (UX-17): text on the accent and the hints to WCAG AA (4.5 : 1; the theme's contrast test raised to it), Regular weight for body text, a visible keyboard focus, keyboard traversal of the tree and the ribbon | 8 | ✓ #133 (1.0 h) |
| M2b.25 | Tool library (D58): a persistent tool library in the user's configuration directory (its own small format, additive under D27), tools copied into a job from it and a job tool's values saved back as its preset, and demo tools on a fresh installation whose presets come from cited public sources recorded in `ATTRIBUTION.md` (never a vendor library, rule 8), each marked as demo data | 12 | ✓ #119 (2.5 h) |

Exit criteria:
- [ ] The owner's walkthrough, signed off in the pull request that closes M2b: open the DXF of
  `corpus/07-pocket-rect`, set up machine, stock and a tool, add a pocket, calculate, verify
  and export, typing nothing but numbers and names; every error met on the way says what is
  wrong and what to do.
- [ ] Pixel snapshot tests of the main screens (empty start, a calculated job, a failing job
  with its messages, each editor) run in CI on a software adapter.
- [ ] Test: every engine error code has an explanation in the Messages table.
- [ ] The M2 UI tests still pass: the scripted pocket job is byte-identical to the CLI result,
  and every UI action maps to a registry id.

## M3 — 3D finishing and roughing (≈ 184 h)

Blocked by: —

Scope: STEP import (pinned `truck-stepio` with the validation wrapper, architecture §3) and 3MF import, ball and bull-nose cutters, drop-cutter
raster/parallel finishing, waterline, Z-level roughing with allowance, hemisphere and freeform corpus
parts. Oracle (owner approval): golden-section sweep and exact part check for ball and bull-nose
cutters.


Order: the shared change M3.1 and the cutters M3.2 first; the oracle M3.3 lands before the
generators it judges (M3.7–M3.9 pass the corpus only against it); the drop-cutter core M3.6
before the finishing strategies; the oracle M3.14 (D54) before M3.11 measures the hemisphere
criterion.

| ID | Work package | h | Done |
|---|---|---|---|
| M3.1 | Shared change (strategy output): arcs through `Chain` (an arc or bulge per segment), profile tabs and ramps along arcs, profiles and pockets emit the drawing's arcs instead of chords; goldens re-blessed with the shorter programs (owner decision: early in M3, before the M3 strategies build on `Chain`) | 6 | ✓ #64 (1 h) |
| M3.2 | tool: ball and bull-nose cutters (`Cutter::Ball`, `Cutter::Bull` with corner radius), their profile functions, the job and tool schema (additive, D27), the UI's tool editor fields; every consumer that matches on `Cutter` handles them or returns `unsupported` | 6 | ✓ #69 (0.6 h) |
| M3.3 | oracle, by the oracle-only agent session the owner assigned (D49, under D33; it writes no M3 generator package): golden-section sweep and exact part check for ball and bull-nose cutters, the measured-scallop metric, the hemisphere analytic band (oracle.md §3), injected-fault and mutation tests for the new shapes (after M3.2) | 20 | ✓ #65 (2 h) |
| M3.4 | import: 3MF (zip container, the core model's mesh objects and build transforms, units; the browser build reads it too); a zip reader on the existing `miniz_oxide` or an audited permissive crate | 10 | ✓ #66 (1 h) |
| M3.5 | import: STEP through `truck-stepio` pinned to a git revision, behind the native-only `step` feature, with the validation wrapper of architecture §3 (every declared face meshed, closed mesh, bounding boxes agree, a truck panic caught at the boundary) and the regression test for a file that makes truck drop a face; licences audited (truck is Apache-2.0 only, marked in `ATTRIBUTION.md`) | 18 | ✓ #68 (2 h) |
| M3.6 | mesh: a spatial index (BVH) for part meshes; drop-cutter core for flat, ball and bull-nose cutters (vertex, edge and facet contact), cutter-location height at any XY; the exit-criterion test against the oracle's opening on 5 meshes (after M3.2) | 16 | ✓ #75 (0.7 h) |
| M3.7 | `dropcutter` strategy: raster/parallel finishing (stepover, angle, boundary, allowance, the contact-surface rule that keeps the cutter on the part), linked by M1's linking (after M3.6) | 14 | ✓ #81 (2.5 h) |
| M3.8 | `waterline` strategy: constant-Z contours of the cutter-location surface at each level (push-cutter or slice-and-offset), closed loops with direction and ordering (after M3.6) | 16 | ✓ #82 (1.6 h) |
| M3.9 | `zlevel` roughing: the part sliced at step-down levels, each level pocketed with allowance (the M1 pocket on slices), unreachable material reported (after M3.2) | 16 | ✓ #76 (1.2 h) |
| M3.10 | job, engine, CLI, MCP and UI: the `dropcutter`, `waterline` and `zlevel` operation kinds (additive, D27), mesh parts in `job.run`, a slope-region boundary for `dropcutter` and `waterline` (the part's surface shallower or steeper than an angle, D53), the UI's editors for them and the action table entry for each | 12 | ✓ #93 (1.9 h) |
| M3.11 | corpus: hemisphere (R25), stepped bosses, thin wall and a freeform part, generated in code as STL, with goldens, floors and injected faults; the exit-criterion tests on them (after M3.3, M3.7–M3.9, M3.14) | 10 | |
| M3.12 | STEP corpus: the 33 NIST CTC, FTC and STC files (AP203 and AP242) in `p3rd1x/pathcraft-corpus` (D50), fetched at a pinned commit and checked against its `SHA256SUMS` by `xtask`, never committed here; the import test (≥ 30/33, every failure an error) (after M3.13; 31 of the 33 import with PathCraft's tessellation, 9 with truck's) | 8 | |
| M3.13 | import: PathCraft's own face tessellation on truck's B-rep (D52): truck reads the file and builds the solid; PathCraft samples each face's surface within 0.01 mm, meshes the trimmed face with the vertices of its edges shared with the neighbouring faces so every shell closes, in `geom::m` arithmetic; the validation wrapper unchanged; a limit on the import's work (truck works on `nist_ftc_08_asme1_rc.stp` for more than five minutes: a step budget, or a cancellation flag from the `Host`, since §11 forbids wall-clock time below L6); the corpus results before and after (after M3.5) | 24 | ✓ #74 (2 h) |
| M3.14 | oracle, by the oracle-only agent session the owner assigns (under D33; it writes no M3 generator package): the leftover of finishing measured normal to the part's surface (D54) for the coverage within scallop_max + tol and for `scallop_mm`, the heightmap unchanged for gouges and every safety check; known-answer tests (the analytic cusp of a ball on a plane at several slopes, a defect just past the limit still reported), oracle.md §3 updated; verify goldens re-blessed only where finishing programs report scallop | 8 || ✓ #104 (0.4 h) |

Exit criteria:
- [ ] Hemisphere R25, ball R3, stepover 1.0 mm: measured scallop within the [oracle.md](oracle.md) §3 analytic band; coverage ≥ 99 % within scallop_max + tol. It is measured on a steep-and-shallow job (D53): raster finishing (M3.7) where the surface is shallower than 45° and waterline (M3.8) where it is steeper, each bounded by the slope region from the part's normals (M3.10); a raster alone covers 81.4 % of the whole hemisphere, its passes too far apart on the steep flanks. Coverage and scallop are measured normal to the surface (D54; the oracle's measure is M3.14): on the D53 job the axial measure gave 89.7 %, a cusp on a slope θ counting h / cos θ.
- [ ] Drop-cutter vs oracle opening: max |CL-z − opening-z| ≤ 0.005 mm over 10⁴ random points on 5 meshes (flat, ball, bull). Test: `the_drop_cutter_matches_the_oracle_opening_on_ten_thousand_points` (`crates/engine`), against the oracle's `ExactPart::opening`.
- [ ] Z-level roughing leaves allowance 0.3 ± 0.05 mm on all corpus 3D parts; 0 gouges.
- [ ] Waterline on hemisphere: loop radii match analytic values ±0.005 mm at 10 Z levels.
- [ ] STEP import succeeds on ≥ 90 % (30 of 33) of the corpus STEP files: the NIST CTC, FTC and STC files, AP203 and AP242, exported by several CAD programs (D50); every failure is an error, never a wrong part.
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

## M5 — v1.0 release (≈ 218 h)

Blocked by: —

Scope: the committed v1 controllers (GRBL 1.1, Smoothieware, LinuxCNC) with goldens, plus each
conditional one (grblHAL, Mach3/4, FluidNC) that the owner signs off; machine library (≥ 8 popular desktop
machines); engraving (single-line font from the `PATHCRAFT_FONTS_DIR` build input, V-carve basic); PCB stock workflow (PCB blank material, isolation and engraving from SVG or DXF; Gerber import follows in v1.x); docs site;
installers for Windows, macOS and Linux (the release packaging below); MCP tool docs and an agent tutorial. Oracle (owner
approval): V-bit, chamfer and engraver sweep on the 0.01 mm tiles ([oracle.md](oracle.md) §3).

Added by the owner (2026-11-03), part of v1.0: **release packaging** (≈ 26 h). Today the two
executables (`pathcraft`, and `pathcraft-cli`, which is also the MCP server) find the machine
library and the start screen's examples only in the directory they are started from
(`./machines`, `./corpus`), so they work from a checkout but not from a shortcut.

1. **Start anywhere** (≈ 8 h; may be done before M5 as a `chore:` pull request): the built-in
   machine library and the examples are compiled into the binaries, the user's own machines
   and tools live in the configuration directory (beside the settings and the tool library),
   and `--machines` and the `PATHCRAFT_*` variables stay for development. On Windows the
   C runtime is linked statically (`+crt-static`) or shipped, checked on a clean Windows. A
   portable zip is usable from here on.
2. **Installers** (≈ 12 h) with `cargo-packager` (a build tool, not shipped; its licence read
   before use), one configuration for all platforms: Windows, a per-user NSIS setup (no
   administrator rights) with Start menu entry, uninstall entry and `pathcraft-cli` on the
   PATH as an option, plus a portable zip; Linux, an AppImage and a `.deb` with `.desktop`
   file, icon and file type; macOS, an `.app` in a `.dmg` for Intel and Apple Silicon. The
   icon in every size a platform needs, from the one drawn in code. Every package carries the
   licence texts (`ATTRIBUTION.md`, the egui font licences, the MPL-2.0 note naming where
   jagua-rs's source is).
3. **Release workflow** (≈ 6 h), on version tags only: builds every platform, attaches the
   packages and their SHA-256 checksums to a GitHub release, and checks the reproducible
   build. A new installer installs over the old version; a notify-only update check, and
   winget, Homebrew and Flathub, may follow in v1.x.

**Unsigned** (owner decision, 2026-11-03): v1.0 ships without code signing. Integrity comes
from the published checksums and the reproducible build; the docs show the first start per
platform (Windows: "More info" → "Run anyway"; macOS: allowing the app once under Privacy &
Security, or building from source). Signing is taken up only if users ask for it or someone
sponsors it (roadmap, "Open").

Added by the owner (2026-11-02), part of v1.0:

* **V-carving** (≈ 24 h, replaces "V-carve basic"; after M4's rest machining): V-bit walls from
  the medial axis of the region (the depth set by the bit angle and the local width, limited
  by the bit's maximum depth), and a **flat-bottom mode**: an end mill clears the area the
  flat bottom allows, the V-bit cuts the walls down to it. Every case handled: corners and
  narrow places that neither the flat bit nor the V-bit reaches at full depth get the corner
  cleanup (the V-bit at the depth it fits, else a smaller tool through rest machining), and
  whatever still remains is an unreachable-material warning with its location, never left
  silently. Sources: the published description of the calculations
  ([Scorchworks, "F-Engrave calculations"](https://www.scorchworks.com/Fengrave/f-engrave_calculations.htm);
  F-Engrave itself is GPL and its code is never read) and the medial-axis V-carving
  literature. A preset in the operation editor (text or drawing, bit, depth, flat bottom) sets
  it up in one step.
* **Nesting** (≈ 24 h): the outlines of the job's parts (the regions of a DXF or SVG; for a mesh
  or STEP part its silhouette, the projection onto XY, so a part with undercuts nests by its
  widest outline) packed onto the stock with
  [sparrow](https://github.com/JeroenGar/sparrow) (MIT) on
  [jagua-rs](https://github.com/JeroenGar/jagua-rs) (MPL-2.0, unmodified; AGENTS.md rule 5):
  `min_item_separation` from the tool diameter plus a gap, the allowed rotations per part
  (discrete, stepped or free, for example to keep the grain), clamps, keep-outs and stock
  flaws as holes in the container. Parts inside other parts' holes are not supported by
  jagua-rs 1.0 (it rejects items with holes) and are left out or done by PathCraft later.
  Sparrow searches at random for a set time, so nesting is a command whose result, the
  placement of each part instance, is stored in the job (an additive format change, D27); the
  G-code is generated from the stored placements and stays deterministic (architecture §10).
  The command runs natively and in the browser build (sparrow's web demo,
  [sparrowstudio.app](https://sparrowstudio.app/), shows how); where threads are missing it
  runs on one worker. One sheet per nesting run (strip packing with the sheet's width).
* **Laser engraving, flat** (≈ 30 h): a laser tool kind (no cutter shape; spot size, power
  range), a GRBL laser-mode dialect (`$32=1`, M4 dynamic power, S as power), engraving and
  cutting of 2D drawings at a fixed focus height. Oracle (owner approval, owner paths): the
  laser checks: the beam is off on every rapid, the power is within the machine's range, the
  program ends with the beam off, no plunge semantics; a laser corpus part with goldens.
* **Engraving projected onto a surface** (≈ 12 h, after the flat laser): a 2D drawing projected
  onto a mesh or STEP part along Z, for a cutter (the drop-cutter along a path of M3.6, at the
  engraving depth below the surface) and for the laser (the focus height following the surface).

Exit criteria:
- [ ] Every corpus part × every applicable op × every v1 dialect: 0 errors; the floors in `corpus/` are all at or above M4 values.
- [ ] Each v1 dialect's output is accepted by the real controller or its official simulator, *in the owner's lab* (owner signs off; ≥ 3 test parts cut per dialect family).
- [ ] Fuzzing: 24 h `cargo fuzz` on the gcode parser and importers with no panics (corpus checked in).
- [ ] Clean `cargo deny`, complete ATTRIBUTION.md, reproducible release builds (two builders, same hash).
- [ ] Release packaging: a test starts the app and the CLI in an empty directory with no `PATHCRAFT_*` variables, and both find the built-in machine library and examples; on a clean Windows, Linux and macOS machine the package installs, starts from the menu, runs the corpus pocket job to a verified program, and uninstalls without leftovers outside the configuration directory; every release asset has its published checksum.
- [ ] V-carving on corpus text and a drawing with sharp inside corners, with and without flat bottom: 0 gouges; wall depth within `tol.gouge` of the analytic V depth; every place neither tool reaches is a warning with its location (a test removes the corner cleanup and checks the warnings appear).
- [ ] Nesting a corpus sheet of mixed DXF, SVG and mesh parts: the oracle finds 0 gouges in any neighbouring part, every gap is at least the set separation, and the same stored job gives byte-identical G-code on every platform.
- [ ] Laser: injected faults (beam on during a rapid, power above the machine's range, a program ending with the beam on) are each caught at their line; the laser corpus part passes the oracle.

## M6 — Indexed 4th axis, 3+1 (≈ 130 h, ±100 %)

Blocked by: —

Scope: rotary workholding (chuck, tailstock as workpiece-frame fixtures), removable rotary
units (D44: `removable` and `body` on the machine's rotary axis, `rotary_mounted` on the setup,
the mounted unit a keep-out in 3-axis setups),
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

## M7 — Wrapped and simultaneous 4th axis (≈ 168 h, ±100 %)

Blocked by: —

Scope: wrapped 2.5D (geometry unrolled onto a cylinder: engraving, slots, pockets), rotary
roughing and finishing around the A axis, `Simultaneous` blocks, joint-space subdivision,
inverse-time feed output. Laser engraving wrapped onto a cylinder (≈ 8 h, after M5's laser and
the wrapped engraving; owner, 2026-11-02).

Exit criteria:
- [ ] Wrapped slot on cylinders of 3 diameters: depth error ≤ `tol.gouge`, width error ≤ 0.02 mm.
- [ ] Every emitted rotary move: the oracle-reconstructed path stays within `linearize_tol` of the IR path.
- [ ] Inverse-time feed: tool-tip speed reconstructed by the oracle within 1 % of the IR feed on every move.

## Open

Items that belong to no work package yet. Remove an item when a package takes it or it lands.

- Dependency updates held back (owner, 2026-11-03): the egui family (egui, eframe, egui-wgpu,
  egui-winit, egui_kittest, with skrifa and wgpu) moves to 0.37 in one `chore:` pull request
  after the open M2b pull requests land: the paint callback's types changed, and the new
  transitive crates (`vello_cpu` 0.2, `glifo`, `unicode-properties`) need their licences read
  and rows in `ATTRIBUTION.md`; Dependabot groups the family (`.github/dependabot.yml`).
  `miniz_oxide` 0.9 waits until `png` and `flate2` use it (one version in the graph).
- truck on the STEP path (D51, accepted for v1): its `std` transcendentals (since M3.13 only in
  its conversion of the file, whose float results do not reach the mesh) and the unmaintained
  `cgmath` and `proc-macro-error` are to be evaluated again later (the owner's words), at the
  latest before v1.0 (M5): a maintained fork, an upstream fix, or replacing what PathCraft uses.
- STEP: truck cannot convert circles whose placement axis is not a unit vector and that have no
  reference direction (`nist_ftc_08_asme1_rc.stp`: it drops 34 edges, although PathCraft's own
  reading meshes the file in 0.2 s). The owner decided that a B-rep truck converts incompletely
  stays an error, as the M3 criterion requires, and that the bug is reported to truck upstream;
  the import improves when truck fixes it.
- STEP meshes are dense where the triangle bound of M3.13 is loose: its cross term on cones and
  the sampled bounds of B-spline surfaces (`nist_ctc_02`: 1.3 M triangles, 4 s). A bound for
  developable surfaces by their rulings would cut the count without giving up the tolerance.
- A `linuxcnc` reader profile with LC-G's own arc tolerance (owner path, `crates/gcode/`): the
  engine reads LinuxCNC output with the RS274NGC profile, which is stricter (0.002 mm). The
  owner deferred it: PathCraft's own output does not need it; it matters only for verifying
  hand-written LinuxCNC files.
- MCP structured tool output (`outputSchema` from the registry's output schemas,
  `structuredContent`), once a client needs it; today results are JSON text (architecture §9).
- Editing (architecture §9): the session holds one open job; several open jobs by handle, and
  editing from the CLI (each `pathcraft-cli` call is a fresh session, so the edit commands are
  useful over MCP and in the desktop app only), wait until a front end needs them.
- PR template: the clean-room statement from CONTRIBUTING.md as a checkbox.
- Editors (M2b.4): the validator's verdict comes on *Apply* (one `job.validate`); marking
  values while they are typed would need a check per change.
- Contour numbers (M2b.15): the UI numbers contours and regions from 1, the job and the
  engine's own messages from 0 (a strategy error such as "curves 0 and 1 cross"); the messages'
  plain-language copy (M2b.11) could renumber them for display.
- Placement notices (M2b.16): the stock's travel notice skips a machine with a rotary axis (its
  stock's extent along the linear axes depends on the joints, M6), and the notices cover the
  selected setup only (the one the 3D view's scene is for; D59 runs no command for a notice).
- The D53 steep-and-shallow job on the hemisphere R25 (M3.11 takes it over; test
  `the_d53_job_on_the_hemisphere_r25`, ignored, 19 minutes): ball R3, raster at stepover 1.0 mm up
  to 45° (85 chains), waterline at step-down 1.0 mm from 45° (22 chains), together 0 gouges,
  coverage 89.7 % within scallop_max (0.042 mm) + tol, `scallop_mm` 0.062. Over the dome by
  slope: 100 % up to 30°, 98.9–99.8 % to 45°, 89–96 % from 45° to 70°, 76–79 % to 80°, 53 % to
  85° (and 0 % in the last 5°, against the part rather than the achievable surface, where the
  ball cannot reach the dome's foot). The leftover is measured along the tool axis, so a cusp of
  height h on a flank of slope θ counts h / cos θ: within 0.062 mm at 80° the waterline's cusp
  would have to stay below 0.011 mm (a step-down of about 0.5 mm), and near 90° no step-down
  suffices. D54: the criterion is measured normal to the surface (M3.14, the oracle); M3.11
  measures it again once M3.14 is in. Constant-scallop waterline levels (a step-down per band
  from the slope, fewer passes on steep walls) are a generator option D54 left open.
- The `dropcutter` operation's boundary is the stock's (the strategy also takes regions in the
  workpiece XY, architecture §3); a boundary from a drawing's regions in the job waits until a
  user needs it. The slope region (D53) needs no boundary.
- Drop-cutter finishing: the refinement certifies a move exactly where the widened cutter's
  bound holds and by the mid-point and quarter points elsewhere (architecture §3). M3.8's
  `DropCutter::above_along` (#82) certifies level moves exactly; the same per-triangle concavity
  holds against a sloped move (`CL_T` minus a linear function stays concave), so extending it to
  a linear limit would certify every move of a pass.
- Drop-cutter finishing checks neither the shank nor the holder against the part (the oracle's
  shank check covers the stock; the holder is not modelled): a shank wider than the cutter or a
  short stickout in a deep pocket is found only by verification.
- The oracle's `deny_calls` (`oracle/Cargo.toml`, an oracle path) names the BVH's range
  queries and the drop-cutter but not `Bvh::ray_hit`, the ray query the 3D view picks parts
  with (M2b.6); the oracle has its own ray test (`oracle/src/solid.rs`) and does not call it.
  Adding it is the owner's change.
- 3MF objects kept in other model parts (the production extension's `path`, as some slicer
  project files store them) are an import error (M3.4); reading them, with the extension's rule
  that only the root model part may point elsewhere, waits until a user needs it.
- G-code reader: G53 moves need `Machine::wcs_origin`, and G28/G30 motion is rejected
  (`E-REFPOS`). PathCraft emits neither (D26: the final retract is `G0 Z<safe_z>` in the WCS),
  so this only affects verifying hand-edited or foreign files.
- GRBL 1.1 reader facts: GR-CMD lists M1 in the program-mode group and has no M6, matching the
  reader (M1 accepted, M6 rejected). GR-CMD documents neither the arc radius tolerance (NIST
  0.002 mm assumed) nor a line limit (70 characters, `W-LONGLINE`, is judgment [J]); find a
  documented source or confirm on hardware before M5.
- Arm runners (`ubuntu-24.04-arm`, `windows-11-arm`) in the main and nightly CI matrix may not be
  available to a private repository on the free plan; check the first run on `main` and adjust
  the matrix or the Tier 1/Tier 2 promise (owner decision).
- Binary releases (installers, M5) ship the licence texts of egui's bundled fonts (D45): the
  Ubuntu Font Licence, SIL OFL 1.1, and Hack's MIT and Bitstream Vera notices (ATTRIBUTION.md).
- Reinstate the full CI (D46): set the repository variable `FULL_CI` to `true` once Actions
  minutes are available again, check the first full run on `main`, then remove the D46 switch
  from `.github/workflows/ci.yml` and the "Reduced CI" paragraph above.
- Making the repository public (owner decision; after the D1 trademark check): ends the CI split
  and makes the `CODEOWNERS` review and branch protection on `main` enforced (D15). Before it
  goes public, decide whether outside contributions need a DCO sign-off (none is required while
  it is private, D31).
- Research repository (D34): `p3rd1x/pathcraft-research` exists and cloud sessions can attach
  it, but beyond the scaffold its README describes it holds only the LinuxCNC dialect facts
  (M1.13); the owner pushes the current
  `local/research/` notes to it. Until then, cloud agents put new facts in commit messages.
- GRBL 1.1 sign-off path: the owner has no GRBL hardware yet and GRBL has no official simulator.
  Decide before M5 (for example an Arduino Uno with a CNC shield running GRBL 1.1, ~€20–30, for
  acceptance; a real GRBL machine for the "parts cut" criterion).
- Release signing: v1.0 ships unsigned (owner, 2026-11-03; M5, "release packaging"). If users
  ask for it or a sponsor pays: macOS needs the Apple Developer Program (99 USD a year,
  notarisation included); Windows options are SignPath Foundation (free, needs a public
  repository, a verifiable reputation, an OSI licence for all components, which may question
  the Ubuntu Font Licence of egui's bundled font, and names "SignPath Foundation" as the
  publisher), a Certum open-source certificate (about €30–70 a year plus a smart card, signed
  by hand, not in CI) or a commercial OV certificate (about €100–400 a year). Azure Artifact
  Signing is not open to individuals outside the USA and Canada.
- Files (M2b.5): winit 0.30 passes dropped files on from X11, Windows and macOS but not from
  its Wayland backend, so drag-and-drop does nothing in a native Wayland session (the start
  screen says so); it comes with a winit that supports it, or the app could offer X11 there.
  The file dialogs are not tied to the window (no parent handle: the shell does not see the
  window, and rfd's `wayland` feature would pull wayland-protocols for it) and the UI thread
  waits while one is open. An example opened from the start screen is the corpus's own file,
  so *Save* writes into `corpus/`; *Save as…* keeps changes elsewhere (opening examples as
  untitled copies needs their part paths made absolute, a UI-side change of the job).
- Desktop UI: screen-reader support (eframe's `accesskit` feature, which pulls zbus and an async
  runtime on Linux) is off since M2.1; decide before beta. Pixel snapshot tests (egui_kittest's
  `wgpu` feature with a software adapter) are not in CI yet; M2b's exit criteria take them on.
  Until then
  `examples/view3d_bench.rs` in `crates/ui-egui` draws the 3D view through egui_wgpu, reads
  the frame back and fails when the toolpath colours are missing; it needs a wgpu adapter
  (Mesa's lavapipe serves), so it is run by hand, not by `cargo xtask ci`.
- M2 frame-rate criterion: the GPU half is measured by the owner on the development machine
  (`cargo run --release -p pathcraft-ui-egui --features wgpu --example view3d_bench`). On
  lavapipe (4 CPU cores, 1 M segments) the view draws at 31–33 fps (1280 × 800) and 17–20 fps
  (1920 × 1080) at fit-to-part, and 5–9 fps at full detail.
- Code explanations outside the desktop UI (M2b.3): `engine::explain` holds them for every
  front end, but no command returns them yet, so the CLI and MCP print codes without their
  explanation; adding them (a registry command, or a field of `CommandError`) is a format
  decision.
- Control channel (M2.7): it has no method to switch tabs or click widgets yet; agents drive the
  app through registry commands.
- Simulation bar (M2b.22): in the least window (800 × 600) the canvas is 304 × 160 points and
  the playback bar, its controls wrapped in two rows, covers most of it while playback is open;
  a bar that folds to its timeline in a short canvas is open.
- Simulation playback (M2.6): `sim.stock` takes its stocks from the oracle's
  `stock_snapshots`, a batch of steps in one pass (`at_many`), and the view prefetches and keeps
  them (architecture §9.1). A pass still sweeps the program from its start up to the furthest
  step asked, so a batch late in a long program takes about 2 s (08-pocket-island, release
  build) and holds the frame, after which the view asks only on *Refresh stock*. Commands run
  on the UI thread, so a slow one holds the window; a worker for long commands (Calculate,
  playback) is open.
- Desktop UI on macOS: the objc2 framework crates winit uses say they are generated from Apple
  SDK headers, whose Xcode licence may bear on redistribution (ATTRIBUTION.md, "Desktop UI");
  `dispatch` 0.2.0 ships no licence file at all. The owner deferred both to before the first
  macOS release (M5); until then nothing is distributed for macOS.
- Desktop UI follow-ups of M2.3: inch as a display setting (lengths are shown and typed in mm
  only); an editor for
  fixtures (kept, edited with `job.edit`); move, rotate, scale and mirror helpers that write
  the part transform (today the matrix is typed); a user tool library file outside the job.
- Desktop UI follow-ups of M2.5: verifying a foreign G-code file from the UI (`gcode.verify`
  works from the CLI and MCP; the Export tab names it). After `verification_failed`, Calculate
  runs the pipeline a second time (`sim.render_png`) to get the oracle's report with the
  findings' points, which doubles the time of a failing calculation; a report in the
  `verification_failed` error could replace that run (`sim.stock`, M2.6, keeps the verdict
  of a failing program, not its findings). The
  G-code line of a finding in a failing program cannot be shown, because no command hands out
  unverified text, and the posted text carries no operation markers, so a finding that has
  only a line selects no operation.
- Desktop UI (D42): whether automatic recalculation is fast enough for large jobs (it is manual
  until then), and how much simulation and verification productive use needs; the owner decides
  once there is experience with M2.
- Waterline (M3.8): free space narrower than the CL-net's spacing (a cavity the tool fits with
  less play than a quarter of its radius) can get no loop and no diagnostic; the oracle's
  leftover check sees the material left there. A check against the flat cutter's exact region
  (the Z-level material, `zlevel::material`) or a finer net where the cutter location dips
  would find it. Every loop ends with a feed up to the stock top, because the strategy does not
  know the material an earlier operation left above it; a stock model handed to the strategy
  (M4's rest machining) would let it stop lower, and give the lead-out a room. On a 33 000
  triangle hemisphere a level takes about 0.6 s with a ball, most of it in drop-cutter queries
  of the grown (bull-nose) cutters.
- Oracle run time for rounded cutters (oracle path): verifying one waterline loop of about 200
  short moves with a bull-nose takes about 90 s in the test build, a ball about a third of that
  per loop; the engine's waterline tests are the slowest of the suite.
- `cargo fuzz` targets for the gcode parser and the importers in M1, ahead of the 24 h run in
  M5. M0 has seeded random-input tests (every command, STL, the parser).
- The simple corpus parts are generated in code (`crates/engine/src/corpus_tests.rs`, rewritten
  by `cargo xtask golden --bless`); real CAD files are M3.12.
- Verify the citations marked "Not verified" in `local/research/` before an
  algorithm relies on them, and the controller facts in the dialect open items (FluidNC, GRBL M6,
  multi-axis support).
- Patent freedom-to-operate review before adaptive Stage B (owner commissions it; spending).
- Owner review of [oracle.md](oracle.md), including the multi-axis changes.
- Oracle (M0.7) points for the owner, where oracle.md leaves the implementation a choice:
  the per-triangle depth of the exact check (how deep the part surface reaches into the cutter;
  it can under-read an inside-corner gouge by up to √2); the extra inputs `start` (tool position
  before the first move) and the per-file tool of a split job; which parser warnings besides
  those listed in §2 step 1 block (`W-LIMIT` does, the others warn); "rapids across the part"
  read as rapids whose footprint overlaps the stock or part box; `allowance_xy` as a dilation of
  the part's height field; ignore regions as XY rectangles.

## Later (not scheduled)

- 3+2 indexed 5-axis (two-joint `ik`, holder collision); then simultaneous 5-axis (research
  first).
- Machine sender (post-1.0 at the earliest): a separate crate, not reachable from MCP, with its own
  safety review and owner decision (architecture §1).
- Browser build (wasm UI via eframe web).
